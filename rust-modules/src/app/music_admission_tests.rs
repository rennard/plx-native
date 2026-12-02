//! What the Music store admits through the tape, observed from the `Bridge` that pumps it: the
//! artist's and the album's page requests, in the order and the bytes a recording holds and a
//! replay compares (`stores::tape::admit`). The sibling of `store_admission_tests` for the Music
//! store, written the same way: each test makes ONE pump, so it does not depend on when any worker
//! completes.

use plx_data::collection::{CollectionTarget, PAGE_SIZE};
use plx_data::stores::collection::CollectionCmd;
use plx_data::stores::music::{MusicCmd, MusicRef, MusicSlot, MusicStatus};
use plx_data::stores::tape;
use plx_plex::plex::collections::CollectionRef;
use plx_plex::plex::ServerId;

use super::Bridge;

/// Puts the tape and the registry back to their inactive state when a test ends, however it ends,
/// after any worker the pump started has finished. Declare it AFTER the serial guard, so it drops
/// first.
struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        plx_base::task::drain_workers_for_test();
        tape::reset_for_test();
        plx_plex::plex::reset_servers_for_test();
    }
}

/// A recording armed (the tape in record mode: the launch runs and its answer is written down) and
/// a server registered at a port nothing listens on, so a fetch that does start fails at once.
fn recording() -> ServerId {
    plx_plex::plex::reset_servers_for_test();
    tape::init(None, false);
    plx_plex::plex::register_for_test("music-admission", "127.0.0.1", 9, "t", "cid")
}

fn open(bridge: &mut Bridge, slot: MusicSlot, sid: ServerId, rk: &str) {
    assert!(bridge.music_run(MusicCmd::Open { slot, id: MusicRef::new(sid, rk, "Link") }));
}

fn admitted(request: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"content_resource": true, "admitted": true, "request": request})
}

/// An artist's page and an album's page are open at once, and one frame's pump asks for both
/// records: the artist's from mailbox 0 and then the album's from mailbox 1, each under the
/// request epoch its page was opened with.
#[test]
fn an_artist_and_an_album_opened_together_admit_their_records_in_slot_order() {
    let _serial = plx_base::testlock::serial();
    let _reset = Reset;
    let sid = recording();
    let client = plx_plex::plex::client_for(sid).expect("registered").instance_gen();
    let mut harness = crate::app::runtime_owners::Harness::new(|| 0);
    let mut bridge = harness.bridge();

    // Opened album first: the order of admission is the slots', not the order of opening.
    open(&mut bridge, MusicSlot::Album, sid, "931101");
    open(&mut bridge, MusicSlot::Artist, sid, "930001");
    {
        let _frame = plx_base::task::FrameScope::enter();
        bridge.music_pump();
    }

    let requests = vec![
        admitted(serde_json::json!({"store":"music","slot":0,"gen":2,"sid":sid.raw(),"client":client,
            "job":{"Artist":{"rk":"930001"}}})),
        admitted(serde_json::json!({"store":"music","slot":1,"gen":1,"sid":sid.raw(),"client":client,
            "job":{"Album":{"rk":"931101"}}})),
    ];
    for request in &requests {
        assert_eq!(tape::validate_admission(request, client), Ok(()), "a shape the tape's reader accepts");
    }
    assert_eq!(tape::finish(), (requests, None), "both records, admitted, in the recorded shape");
    bridge.assert_no_store_jobs_left_for_test();
}

/// A music page whose server is not registered has nothing to ask: no admission is written, the
/// page reads Failed at once and the next attempt is held off.
#[test]
fn a_music_page_for_an_unregistered_server_admits_nothing_and_reads_failed() {
    let _serial = plx_base::testlock::serial();
    let _reset = Reset;
    let _ = recording();
    let mut harness = crate::app::runtime_owners::Harness::new(|| 0);
    let mut bridge = harness.bridge();

    open(&mut bridge, MusicSlot::Artist, ServerId::UNSET, "930001");
    {
        let _frame = plx_base::task::FrameScope::enter();
        bridge.music_pump();
    }

    assert_eq!(tape::finish(), (vec![], None), "no request was admitted");
    assert_eq!(bridge.stores.music_view().artist().expect("open").status(), MusicStatus::Failed);
    bridge.assert_no_store_jobs_left_for_test();
}

/// The order across stores inside one frame is part of what a replay compares (the admission list
/// is positional): a frame with a collection and a music page to ask for records the collection's
/// request and then the music page's, because `run.rs` pumps Collection and then Music and each
/// drains in its own pump.
#[test]
fn a_frame_with_a_collection_and_a_music_page_admits_the_collection_first() {
    let _serial = plx_base::testlock::serial();
    let _reset = Reset;
    let sid = recording();
    let client = plx_plex::plex::client_for(sid).expect("registered").instance_gen();
    let mut harness = crate::app::runtime_owners::Harness::new(|| 0);
    let mut bridge = harness.bridge();

    open(&mut bridge, MusicSlot::Artist, sid, "930001");
    assert!(bridge.collection_run(CollectionCmd::Open { target: CollectionTarget {
        id: CollectionRef { sid, rk: "50001".into(), sec: 1, tag: 7, name: "Set".into() }, want: PAGE_SIZE } }));
    {
        let _frame = plx_base::task::FrameScope::enter();
        bridge.collection_pump();
        bridge.music_pump();
    }

    assert_eq!(tape::finish(), (vec![
        admitted(serde_json::json!({"store":"collection","slot":0,"gen":1,"sid":sid.raw(),"client":client,
            "job":{"Header":{"rk":"50001"}}})),
        admitted(serde_json::json!({"store":"music","slot":0,"gen":1,"sid":sid.raw(),"client":client,
            "job":{"Artist":{"rk":"930001"}}})),
    ], None), "the collection's request, then the music page's");
    bridge.assert_no_store_jobs_left_for_test();
}

/// A change of server or identity resets every store that is keyed to the server it was filled
/// from (`boot::activate_server_owned`): both music pages go with it.
#[test]
fn activating_a_server_drops_both_music_pages() {
    let _serial = plx_base::testlock::serial();
    let _reset = Reset;
    let sid = recording();
    let mut harness = crate::app::runtime_owners::Harness::new(|| 0);
    let mut bridge = harness.bridge();
    open(&mut bridge, MusicSlot::Artist, sid, "930001");
    open(&mut bridge, MusicSlot::Album, sid, "931101");

    let _ = crate::app::boot::activate_server_owned(&mut bridge);

    let view = bridge.stores.music_view();
    assert!(view.artist().is_none() && view.album().is_none());
}
