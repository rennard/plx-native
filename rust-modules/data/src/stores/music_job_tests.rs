//! A music request's IO body without a server, and what the tape holds of the request and its
//! answer: `run_job` is handed the one call that reaches the server, so a test answers it from a
//! table and reads the landing the body made of it.

use super::*;
use crate::music::AlbumKind;
use plx_plex::plex::Envelope;
use std::cell::RefCell;

const KEY: ClientKey = ClientKey { instance: 7, token: 3, grant: 3 };

fn sid() -> ServerId { ServerId::from_raw(3) }

fn page(container: &str) -> MusicOutcome {
    let json = format!(r#"{{"MediaContainer":{container}}}"#);
    MusicOutcome::Ok(serde_json::from_str::<Envelope>(&json).expect("parses").media_container)
}

/// Run `work` against a server that answers every call with `answer`, and say which calls it got.
fn run(work: Work, answer: impl Fn() -> MusicOutcome) -> (Landing, Vec<String>) {
    let asked = RefCell::new(Vec::new());
    let landing = run_job(work, |ask| {
        asked.borrow_mut().push(match ask {
            Ask::Item(rk) => format!("item {rk}"),
            Ask::Children(rk, start) => format!("children {rk} from {start}"),
            Ask::Playlist(rk) => format!("playlist {rk}"),
            Ask::Items(rk, start) => format!("items {rk} from {start}"),
        });
        answer()
    });
    (landing, asked.into_inner())
}

#[test]
fn an_artists_record_is_read_as_its_pages_header() {
    let (landing, asked) = run(Work::Artist { rk: "930001".into() }, || page(r#"{"size":1,"Metadata":[
        {"type":"artist","ratingKey":"930001","title":"s00000002","summary":"Formed in 1994.",
         "thumb":"/library/metadata/930001/thumb/1","art":"/library/metadata/930001/art/1",
         "Genre":[{"tag":"Jazz"},{"tag":""},{"tag":"Ambient"}],"Country":[{"tag":"Norway"}]}]}"#));
    assert_eq!(asked, ["item 930001"]);
    assert_eq!(landing, Landing::Artist(ArtistHead { title: "s00000002".into(), summary: "Formed in 1994.".into(),
        thumb: "/library/metadata/930001/thumb/1".into(), art: "/library/metadata/930001/art/1".into(),
        genres: vec!["Jazz".into(), "Ambient".into()], countries: vec!["Norway".into()] }));
}

#[test]
fn an_albums_record_is_read_as_its_row_and_what_a_listing_row_lacks() {
    let (landing, asked) = run(Work::Album { rk: "931101".into() }, || page(r#"{"size":1,"Metadata":[
        {"type":"album","ratingKey":"931101","title":"s00000001","parentRatingKey":"930001","parentTitle":"s00000002",
         "thumb":"/library/metadata/931101/thumb/1","art":"/library/metadata/930001/art/1","year":2004,
         "leafCount":14,"viewedLeafCount":3,"studio":"s00000009","summary":"Recorded live.",
         "Format":[{"tag":"Album"}],"Subformat":[{"tag":"Live"}],"Genre":[{"tag":"Jazz"}]}]}"#));
    assert_eq!(asked, ["item 931101"]);
    let Landing::Album(head) = landing else { panic!("an album's record lands as its header") };
    assert_eq!((head.album.rk.as_str(), head.album.title.as_str(), head.album.year, head.album.kind),
        ("931101", "s00000001", 2004, AlbumKind::Live));
    assert_eq!((head.album.artist_rk.as_str(), head.album.artist.as_str(), head.album.tracks, head.album.played),
        ("930001", "s00000002", 14, 3));
    assert_eq!((head.summary.as_str(), head.studio.as_str(), head.art.as_str(), head.genres.as_slice()),
        ("Recorded live.", "s00000009", "/library/metadata/930001/art/1", &["Jazz".to_string()][..]));
}

/// A key that names something else than the page is for has nothing the page could show: an
/// album's key opened as an artist, a track's as an album, an answer with no row at all.
#[test]
fn a_record_of_another_kind_or_no_record_is_missing() {
    let album = || page(r#"{"size":1,"Metadata":[{"type":"album","ratingKey":"931101"}]}"#);
    let track = || page(r#"{"size":1,"Metadata":[{"type":"track","ratingKey":"935123"}]}"#);
    let nothing = || page(r#"{"size":0}"#);
    assert_eq!(run(Work::Artist { rk: "931101".into() }, album).0, Landing::Missing);
    assert_eq!(run(Work::Album { rk: "935123".into() }, track).0, Landing::Missing);
    assert_eq!(run(Work::Artist { rk: "1".into() }, nothing).0, Landing::Missing);
    assert_eq!(run(Work::Album { rk: "1".into() }, nothing).0, Landing::Missing);
}

/// A window says where it was asked from, how many rows the server sent, which of them are the
/// page's kind, and the listing's size: `got` counts every server row, so the next window starts
/// past a row the parser skipped.
#[test]
fn a_window_of_albums_counts_the_servers_rows_and_keeps_the_albums() {
    let (landing, asked) = run(Work::Albums { rk: "930001".into(), start: 60 }, || page(r#"{"size":3,"totalSize":63,
        "offset":60,"Metadata":[
        {"type":"album","ratingKey":"931101","title":"s00000001","year":2004,"Format":[{"tag":"EP"}]},
        {"type":"collection","ratingKey":"7"},
        {"type":"album","ratingKey":"931102","title":"s00000003","originallyAvailableAt":"1999-01-01"}]}"#));
    assert_eq!(asked, ["children 930001 from 60"]);
    let Landing::Albums { start, got, rows, total } = landing else { panic!("a window of albums") };
    assert_eq!((start, got, total), (60, 3, 63));
    assert_eq!(rows.iter().map(|a| (a.rk.as_str(), a.year, a.kind)).collect::<Vec<_>>(),
        [("931101", 2004, AlbumKind::SingleEp), ("931102", 1999, AlbumKind::Album)]);
}

/// An answer with no `totalSize` (a server that did not page the call) states its own length, so
/// the store reads it as the whole listing.
#[test]
fn a_window_of_tracks_without_a_total_states_its_own_length() {
    let (landing, asked) = run(Work::Tracks { rk: "931101".into(), start: 0 }, || page(r#"{"size":2,"Metadata":[
        {"type":"track","ratingKey":"935001","title":"s00000004","index":1,"parentIndex":1,"duration":1000},
        {"type":"track","ratingKey":"935002","title":"s00000005","index":2,"parentIndex":1,"duration":2000}]}"#));
    assert_eq!(asked, ["children 931101 from 0"]);
    let Landing::Tracks { start, got, rows, total } = landing else { panic!("a window of tracks") };
    assert_eq!((start, got, total), (0, 2, 2));
    assert_eq!(rows.iter().map(|t| (t.rk.as_str(), t.index, t.dur_ms)).collect::<Vec<_>>(),
        [("935001", 1, 1000), ("935002", 2, 2000)]);
}

/// A playlist's record and its items are read through the playlist's own paths; a row that is not a track (a video
/// playlist's) is counted and not kept.
#[test]
fn a_playlist_is_read_by_its_own_paths() {
    let (landing, asked) = run(Work::Playlist { rk: "938001".into() }, || page(r#"{"size":1,"Metadata":[
        {"type":"playlist","ratingKey":"938001","title":"s00000006","summary":"Notes.","playlistType":"audio",
         "composite":"/playlists/938001/composite/1","leafCount":2}]}"#));
    assert_eq!(asked, ["playlist 938001"]);
    assert_eq!(landing, Landing::Playlist(PlaylistHead { title: "s00000006".into(), summary: "Notes.".into(),
        thumb: "/playlists/938001/composite/1".into() }));
    let (landing, asked) = run(Work::Items { rk: "938001".into(), start: 60 }, || page(r#"{"size":2,"totalSize":62,"Metadata":[
        {"type":"track","ratingKey":"935002","title":"s00000005"},{"type":"movie","ratingKey":"4"}]}"#));
    assert_eq!(asked, ["items 938001 from 60"]);
    let Landing::Items { start, got, rows, total } = landing else { panic!("a window of items") };
    assert_eq!((start, got, total, rows.len()), (60, 2, 62, 1));
    assert_eq!(run(Work::Playlist { rk: "4".into() }, || page(r#"{"size":1,"Metadata":[{"type":"movie","ratingKey":"4"}]}"#)).0,
        Landing::Missing);
}

/// The three answers that are not a page keep their meanings, for every kind of request.
#[test]
fn a_refusal_an_absence_and_a_failed_read_keep_their_meanings() {
    let works = || [Work::Artist { rk: "1".into() }, Work::Albums { rk: "1".into(), start: 0 },
        Work::Album { rk: "2".into() }, Work::Tracks { rk: "2".into(), start: 60 },
        Work::Playlist { rk: "3".into() }, Work::Items { rk: "3".into(), start: 60 }];
    for work in works() {
        assert_eq!(run(work, || MusicOutcome::Denied).0, Landing::Denied);
    }
    for work in works() {
        assert_eq!(run(work, || MusicOutcome::Missing).0, Landing::Missing);
    }
    for work in works() {
        assert_eq!(run(work, || MusicOutcome::Transport).0, Landing::Transport);
    }
}

#[test]
fn each_kind_of_work_belongs_to_one_page() {
    assert_eq!(Work::Artist { rk: "1".into() }.slot(), MusicSlot::Artist);
    assert_eq!(Work::Albums { rk: "1".into(), start: 0 }.slot(), MusicSlot::Artist);
    assert_eq!(Work::Album { rk: "1".into() }.slot(), MusicSlot::Album);
    assert_eq!(Work::Tracks { rk: "1".into(), start: 0 }.slot(), MusicSlot::Album);
    assert_eq!(Work::Playlist { rk: "1".into() }.slot(), MusicSlot::Playlist);
    assert_eq!(Work::Items { rk: "1".into(), start: 0 }.slot(), MusicSlot::Playlist);
    assert_eq!((MusicSlot::from_ord(0), MusicSlot::from_ord(1), MusicSlot::from_ord(2), MusicSlot::from_ord(3)),
        (Some(MusicSlot::Artist), Some(MusicSlot::Album), Some(MusicSlot::Playlist), None));
}

/// The admission record is a pure function of the job: the bytes a replay compares are the
/// request's store, mailbox, epoch, server, client instance and work, by name. The shape is pinned
/// here as literals; the application's Bridge test pins the same bytes from outside.
#[test]
fn the_admission_record_names_the_request_in_the_recorded_shape() {
    let req = |work| MusicReq { sid: sid(), key: KEY, work };
    let addr = music_addr(4);
    let sid = sid().raw();
    assert_eq!(req(Work::Artist { rk: "930001".into() }).admission(addr), serde_json::json!({
        "store":"music","slot":0,"gen":4,"sid":sid,"client":7,"job":{"Artist":{"rk":"930001"}}}));
    assert_eq!(req(Work::Albums { rk: "930001".into(), start: 60 }).admission(addr), serde_json::json!({
        "store":"music","slot":0,"gen":4,"sid":sid,"client":7,"job":{"Albums":{"rk":"930001","start":60}}}));
    assert_eq!(req(Work::Album { rk: "931101".into() }).admission(addr), serde_json::json!({
        "store":"music","slot":1,"gen":4,"sid":sid,"client":7,"job":{"Album":{"rk":"931101"}}}));
    assert_eq!(req(Work::Tracks { rk: "931101".into(), start: 0 }).admission(addr), serde_json::json!({
        "store":"music","slot":1,"gen":4,"sid":sid,"client":7,"job":{"Tracks":{"rk":"931101","start":0}}}));
}

/// What a recording may hold for the store: an admission whose work is the mailbox's own kind, in
/// the spelling this build writes.
#[test]
fn a_recorded_admission_is_valid_only_for_its_own_mailbox_and_spelling() {
    use crate::stores::tape::validate_admission;
    let record = |slot: u32, job: serde_json::Value| serde_json::json!({"content_resource":true,"admitted":true,
        "request":{"store":"music","slot":slot,"gen":4,"sid":3,"client":7,"job":job}});
    let artist = serde_json::json!({"Artist":{"rk":"930001"}});
    let tracks = serde_json::json!({"Tracks":{"rk":"931101","start":60}});
    assert_eq!(validate_admission(&record(0, artist.clone()), 7), Ok(()));
    assert_eq!(validate_admission(&record(1, tracks.clone()), 7), Ok(()));
    for bad in [
        record(1, artist.clone()),                                  // an artist's work in the album's mailbox
        record(0, tracks),                                          // and the reverse
        record(2, artist.clone()),                                  // in the playlist's
        record(3, artist.clone()),                                  // no such mailbox
        record(0, serde_json::json!({"Resolve":{"rk":"930001"}})),  // no such work
        record(0, serde_json::json!({"Artist":{"rk":"930001","extra":1}})), // not this build's spelling
        record(0, serde_json::json!("Artist")),
    ] {
        assert_eq!(validate_admission(&bad, 7), Err("unsupported content admission"), "{bad}");
    }
    let mut unstamped = record(0, artist);
    unstamped["request"]["gen"] = serde_json::json!(0);
    assert_eq!(validate_admission(&unstamped, 7), Err("invalid content generation"));
}

/// What a recording may hold of an answer: a landing of the mailbox's own kind (a failure belongs
/// to either), stamped with a real epoch, in the one spelling this build writes.
#[test]
fn a_recorded_landing_is_valid_only_for_its_own_mailbox_epoch_and_spelling() {
    let mail = |gen: u32, what: Landing| serde_json::to_value(Mail { gen, what }).unwrap();
    let albums = || Landing::Albums { start: 0, got: 0, rows: vec![], total: 0 };
    let tracks = || Landing::Tracks { start: 0, got: 0, rows: vec![], total: 0 };
    assert_eq!(validate_record(0, &mail(1, Landing::Artist(ArtistHead::default()))), Ok(()));
    assert_eq!(validate_record(0, &mail(1, albums())), Ok(()));
    assert_eq!(validate_record(1, &mail(1, tracks())), Ok(()));
    for what in [Landing::Denied, Landing::Missing, Landing::Transport] {
        assert_eq!(validate_record(0, &mail(9, what.clone())), Ok(()));
        assert_eq!(validate_record(1, &mail(9, what)), Ok(()));
    }
    assert_eq!(validate_record(1, &mail(1, albums())), Err("music reply of another page's kind"));
    assert_eq!(validate_record(0, &mail(1, tracks())), Err("music reply of another page's kind"));
    assert_eq!(validate_record(2, &mail(1, albums())), Err("music reply of another page's kind"));
    assert_eq!(validate_record(3, &mail(1, albums())), Err("invalid music slot"));
    assert_eq!(validate_record(0, &mail(0, albums())), Err("invalid music reply generation"));
    assert_eq!(validate_record(0, &serde_json::json!({"gen":1,"what":"Gone"})), Err("invalid music reply"));
    let mut padded = mail(1, Landing::Missing);
    padded["note"] = serde_json::json!(1);
    assert_eq!(validate_record(0, &padded), Err("noncanonical music reply"));

    // The tape's own reader grades a whole result line through the same check.
    let line = |slot: u32, data: serde_json::Value| serde_json::json!({"kind":"content","store":"music","slot":slot,"data":data});
    assert_eq!(crate::stores::tape::validate_result(&line(1, mail(1, tracks()))), Ok((crate::stores::StoreId::Music, 1)));
    assert_eq!(crate::stores::tape::validate_result(&line(0, mail(1, tracks()))), Err("music reply of another page's kind"));
}

/// The port lands an answer in its own page's mailbox, stamped with the request's epoch, and a
/// newer answer waiting there is never replaced by an older one arriving late.
#[test]
fn a_port_lands_in_its_own_mailbox_and_an_older_answer_never_replaces_a_newer_one() {
    let adapter = Arc::new(MusicAdapter::default());
    let (artist, album) = (MusicPort::of(&adapter, MusicSlot::Artist), MusicPort::of(&adapter, MusicSlot::Album));
    assert_ne!(artist, album);
    assert_eq!(artist, MusicPort::of(&adapter, MusicSlot::Artist));
    assert_ne!(artist, MusicPort::of(&Arc::new(MusicAdapter::default()), MusicSlot::Artist));

    artist.done(music_addr(5), MusicAnswer(Landing::Missing));
    assert!(adapter.has_mail_for_test(MusicSlot::Artist) && !adapter.has_mail_for_test(MusicSlot::Album));
    artist.done(music_addr(4), MusicAnswer(Landing::Denied));
    assert_eq!(adapter.fetch(MusicSlot::Artist).take(), Some(Mail { gen: 5, what: Landing::Missing }));

    album.done(music_addr(6), MusicAnswer(Landing::Transport));
    assert_eq!(adapter.fetch(MusicSlot::Album).take(), Some(Mail { gen: 6, what: Landing::Transport }));
}
