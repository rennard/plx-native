//! Adding a track to the playing queue (`route::queue_add`): where the row goes, what a server's answer does, and
//! what an answer that is no longer about the queue playing does.
use super::*;
use crate::route::{mark_track_for_test, with_queue, TrackQueue};

const ALBUM: &str = "931101";

fn row(sid: ServerId, rk: &str, item_id: i64) -> QueueRow {
    QueueRow {
        sid, rk: rk.into(), item_id, kind: "track".into(), title: format!("T{rk}"), dur_ms: 200_000,
        part: format!("/library/parts/{rk}/1/file.flac"), acodec: "flac".into(), ..Default::default()
    }
}

/// An album of three tracks from a server queue (ids 501..503), the second playing.
fn playing(ps: &mut PlaybackSession) -> ServerId {
    let sid = ServerId::from_raw(4);
    let rows = vec![row(sid, "936041", 501), row(sid, "936042", 502), row(sid, "936043", 503)];
    mark_track_for_test(ps, TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), rows), sid, "936042");
    (ps.pq_id, ps.pq_item_id, ps.pq_version) = (String::new(), "502".into(), 1);
    sid
}

fn rks(ps: &PlaybackSession) -> Vec<String> {
    with_queue(ps, |rows| rows.iter().map(|r| r.rk.clone()).collect())
}

/// **Play next goes straight after the playing row, Add to queue after the last**, both at once, in the session's
/// rows and in the playing track's queue (what the end of the track and the HUD read).
#[test]
fn play_next_goes_after_the_playing_row_and_add_to_queue_after_the_last() {
    let _g = plx_base::testlock::serial();
    let mut ps = PlaybackSession::IDLE;
    let sid = playing(&mut ps);
    assert_eq!(add_to_queue(&mut ps, row(sid, "940001", 0), QueueAddAt::Next), QueueAddOutcome::AddedHere);
    assert_eq!(rks(&ps), ["936041", "936042", "940001", "936043"]);
    assert_eq!(add_to_queue(&mut ps, row(sid, "940002", 0), QueueAddAt::Last), QueueAddOutcome::AddedHere);
    assert_eq!(rks(&ps), ["936041", "936042", "940001", "936043", "940002"]);
    let queue = ps.request.as_ref().and_then(|r| r.track.clone()).expect("a track plays");
    assert_eq!(queue.rows().iter().map(|r| r.rk.as_str()).collect::<Vec<_>>(),
        ["936041", "936042", "940001", "936043", "940002"]);
    assert!(matches!(crate::route::music_successor(&ps), Some(crate::route::Successor::Row(r)) if r.rk == "940001"),
        "the end of the playing track starts the track played next");
}

/// With nothing playing, or a row that cannot be played, nothing changes: the caller starts a play instead.
#[test]
fn an_add_with_no_track_playing_or_no_file_changes_nothing() {
    let _g = plx_base::testlock::serial();
    let mut ps = PlaybackSession::IDLE;
    let sid = ServerId::from_raw(4);
    assert_eq!(add_to_queue(&mut ps, row(sid, "940001", 0), QueueAddAt::Next), QueueAddOutcome::NotPlaying);
    playing(&mut ps);
    let no_file = QueueRow { part: String::new(), ..row(sid, "940001", 0) };
    assert_eq!(add_to_queue(&mut ps, no_file, QueueAddAt::Next), QueueAddOutcome::NotPlaying);
    assert_eq!(rks(&ps), ["936041", "936042", "936043"]);
}

/// **The server's answer replaces the rows** while the same queue plays the same row and the answer is newer; an
/// answer about another queue, another row, or an older version is dropped, and a refusal keeps the row added here.
#[test]
fn the_servers_answer_replaces_the_rows_only_while_it_is_about_the_queue_playing() {
    let _g = plx_base::testlock::serial();
    let mut ps = PlaybackSession::IDLE;
    let sid = playing(&mut ps);
    ps.pq_id = "77".into();
    assert_eq!(add_to_queue(&mut ps, row(sid, "940001", 0), QueueAddAt::Next), QueueAddOutcome::AddedHere,
        "no client is registered for the server, so nothing is asked of it");
    let answered = vec![row(sid, "936041", 501), row(sid, "936042", 502), row(sid, "940001", 504), row(sid, "936043", 503)];
    let landing = |pq: &str, item: &str, answer| AddLanding { sid, pq_id: pq.into(), item_id: item.into(), answer };
    ADD_SLOT.lock().unwrap().extend([
        landing("78", "502", Some((2, answered.clone()))),
        landing("77", "501", Some((2, answered.clone()))),
        landing("77", "502", Some((1, answered.clone()))),
        landing("77", "502", None),
    ]);
    assert!(!pump_queue_add(&mut ps), "another queue, another row, an older version and a refusal change nothing");
    assert_eq!(rks(&ps), ["936041", "936042", "940001", "936043"]);
    assert_eq!(with_queue(&ps, |rows| rows[2].item_id), 0, "the row added here, not yet numbered");
    ADD_SLOT.lock().unwrap().push(landing("77", "502", Some((2, answered))));
    assert!(pump_queue_add(&mut ps));
    assert_eq!((with_queue(&ps, |rows| rows[2].item_id), ps.pq_version), (504, 2), "the server's numbered row");
}
