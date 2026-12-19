//! The Music store as a machine: what a pump emits and when, what an answer does to a page, and
//! what a refusal, a failed read, a server with no client and a different client each do. No
//! thread runs and no server is read: a test takes the jobs the step emitted and answers them
//! through their ports, as the runner's worker would (`docs/sans-io.md`).

use super::super::music_job::MusicAnswer;
use super::super::{tape, StoreJob};
use super::*;
use plx_machine::job::Port;
use plx_machine::landgate::fixture_gate;

const KEY: ClientKey = ClientKey { instance: 7, token: 3, grant: 3 };
const ARTIST: MusicSlot = MusicSlot::Artist;
const ALBUM: MusicSlot = MusicSlot::Album;
const PLAYLIST: MusicSlot = MusicSlot::Playlist;

fn sid() -> ServerId { ServerId::from_raw(3) }

/// The registry's answer when the server holds the client `KEY` names.
fn holding() -> ClientKeys { ClientKeys::from_keys([(sid(), KEY)]) }

fn item(rk: &str) -> MusicRef { MusicRef::new(sid(), rk, "Link") }

fn open(store: &mut MusicStore, slot: MusicSlot, rk: &str, keys: &ClientKeys) -> bool {
    store.run(MusicCmd::Open { slot, id: item(rk) }, keys)
}

/// The job the store emits for `work` at request epoch `generation`, as the step builds it.
fn job_of(store: &MusicStore, generation: u32, work: Work) -> StoreJob {
    let port = store.music_port(work.slot());
    StoreJob::Music(Job { addr: music_addr(generation), req: MusicReq { sid: sid(), key: KEY, work } }, port)
}

fn artist_work(rk: &str) -> Work { Work::Artist { rk: rk.into() } }
fn albums_work(rk: &str, start: usize) -> Work { Work::Albums { rk: rk.into(), start } }
fn album_work(rk: &str) -> Work { Work::Album { rk: rk.into() } }
fn tracks_work(rk: &str, start: usize) -> Work { Work::Tracks { rk: rk.into(), start } }

/// One pump with the server holding its client, and the jobs it emitted.
fn pump(store: &mut MusicStore) -> Vec<StoreJob> {
    store.pump(fixture_gate(), &holding());
    store.take_jobs()
}

/// The one request the store has emitted, taken apart.
fn one(jobs: Vec<StoreJob>) -> (Job<MusicReq>, MusicPort) {
    assert_eq!(jobs.len(), 1, "one request was emitted");
    let Some(StoreJob::Music(job, port)) = jobs.into_iter().next() else { panic!("not a music job") };
    (job, port)
}

/// Answer a job the way its worker would.
fn answer(job: StoreJob, what: Landing) {
    let StoreJob::Music(job, port) = job else { panic!("not a music job") };
    port.done(job.addr, MusicAnswer(what));
}

/// Pump, expect exactly `work` at `generation`, and answer it with `what`. The answer is in the
/// page's mailbox when this returns and is applied by the NEXT pump, as a worker's would be.
fn expect_and_answer(store: &mut MusicStore, generation: u32, work: Work, what: Landing) {
    let mut jobs = pump(store);
    assert_eq!(jobs, [job_of(store, generation, work)]);
    answer(jobs.remove(0), what);
}

fn artist_head(title: &str) -> Landing {
    Landing::Artist(ArtistHead { title: title.into(), summary: "A summary.".into(), thumb: "/thumb".into(),
        art: "/art".into(), genres: vec!["Jazz".into()], countries: vec!["Norway".into()] })
}

fn album(rk: &str, title: &str, year: i32, kind: AlbumKind) -> AlbumRow {
    AlbumRow { rk: rk.into(), title: title.into(), year, thumb: format!("/t/{rk}"), artist_rk: "930001".into(),
        artist: "Artist".into(), kind, tracks: 1, played: 0, added_at: 0 }
}

fn album_head(title: &str) -> Landing {
    Landing::Album(AlbumHead { album: album("931101", title, 2004, AlbumKind::Live), summary: "Notes.".into(),
        studio: "Label".into(), art: "/art".into(), genres: vec!["Jazz".into()] })
}

fn track(rk: &str, disc: u32, index: u32, dur_ms: i64) -> TrackRow {
    TrackRow { rk: rk.into(), title: rk.into(), index, disc, dur_ms, performer: String::new(),
        album_rk: "931101".into(), album: "Album".into(), artist_rk: "930001".into(), artist: "Artist".into(),
        thumb: String::new(), plays: 0, rating: 0, part: format!("/library/parts/{rk}/1/file.flac"),
        container: "flac".into(), codec: "flac".into() }
}

fn albums(start: usize, rows: Vec<AlbumRow>, total: usize) -> Landing {
    Landing::Albums { start, got: rows.len(), rows, total }
}

fn tracks(start: usize, rows: Vec<TrackRow>, total: usize) -> Landing {
    Landing::Tracks { start, got: rows.len(), rows, total }
}

/// `n` plain albums keyed `a{from}`.., a year apart, oldest first.
fn run_of_albums(from: usize, n: usize) -> Vec<AlbumRow> {
    (from..from + n).map(|i| album(&format!("a{i}"), &format!("t{i:03}"), 1900 + i as i32, AlbumKind::Album)).collect()
}

/// An artist's page opened and read to the end with `rows`.
fn artist_ready(store: &mut MusicStore, rows: Vec<AlbumRow>) -> u32 {
    assert!(open(store, ARTIST, "930001", &holding()));
    let generation = store.generation_for_test(ARTIST).expect("open");
    expect_and_answer(store, generation, artist_work("930001"), artist_head("Artist"));
    let total = rows.len();
    expect_and_answer(store, generation, albums_work("930001", 0), albums(0, rows, total));
    plx_machine::assert_fx!(pump(store), []);
    generation
}

/// A pump over an opened page emits its request and says which client it decided on; a command
/// emits nothing; and one request is out per page, so a second pump emits nothing until the first
/// is answered.
#[test]
fn an_open_page_emits_one_request_naming_the_client_it_decided_on() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert!(!store.has_jobs());
    assert!(store.view().artist().is_none() && store.view().album().is_none());

    assert!(open(&mut store, ARTIST, "930001", &holding()));
    assert!(!store.has_jobs(), "a command emits no job: the request is the pump's");
    let page = store.view().artist().expect("open");
    assert_eq!((page.status(), page.title.as_str(), page.header_ready()), (MusicStatus::Loading, "Link", false));

    store.pump(fixture_gate(), &holding());
    assert!(store.has_jobs());
    let (job, port) = one(store.take_jobs());
    assert_eq!(job.req.server(), (sid(), KEY));
    assert_eq!((job.req.slot(), job.addr), (ARTIST, music_addr(1)));
    assert_eq!(port, store.music_port(ARTIST));
    assert!(!store.has_jobs(), "taking the jobs empties the outbox");
    assert!(store.adapter_for_test().busy_for_test(ARTIST), "the request holds the claim while it is out");

    plx_machine::assert_fx!(pump(&mut store), []);
}

/// The request is a pure function of the page: its record first, then its listing window by
/// window, each as the answer to the one before, until the server has no more. Nothing of the
/// listing is shown until all of it has been read.
#[test]
fn an_artists_page_reads_its_record_then_its_albums_window_by_window() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    let total = 2 * WINDOW + 10;

    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0), albums(0, run_of_albums(0, WINDOW), total));
    let page = store.view().artist().unwrap();
    assert!(page.header_ready());
    assert_eq!((page.title.as_str(), page.summary.as_str(), page.thumb.as_str(), page.art.as_str()),
        ("Artist", "A summary.", "/thumb", "/art"));
    assert_eq!((page.genres.as_slice(), page.countries.as_slice()), (&["Jazz".to_string()][..], &["Norway".to_string()][..]));

    expect_and_answer(&mut store, 1, albums_work("930001", WINDOW), albums(WINDOW, run_of_albums(WINDOW, WINDOW), total));
    assert!(store.pump(fixture_gate(), &holding()), "a window that is not the last still moves the page's progress");
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.progress()), (MusicStatus::Loading, (2 * WINDOW, total)));
    assert!(page.groups.is_empty(), "no row is shown while later windows could still sort in above it");

    expect_and_answer(&mut store, 1, albums_work("930001", 2 * WINDOW), albums(2 * WINDOW, run_of_albums(2 * WINDOW, 10), total));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.progress(), page.album_count()), (MusicStatus::Ready, (total, total), total));
    assert_eq!(page.groups.len(), 1);
    let shown: Vec<&str> = page.groups[0].albums.iter().map(|a| a.rk.as_str()).collect();
    assert_eq!((shown[0], shown[total - 1]), ("a129", "a0"), "newest first, across every window");
    assert!(!store.adapter_for_test().busy_for_test(ARTIST));
}

/// The page lists what `music::group_albums` makes of the whole listing, whatever order and
/// whatever windows the server sent it in.
#[test]
fn the_albums_are_grouped_by_kind_once_the_listing_is_whole() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0), albums(0, vec![
        album("5", "e", 2001, AlbumKind::Compilation), album("1", "a", 1999, AlbumKind::Album)], 4));
    expect_and_answer(&mut store, 1, albums_work("930001", 2), albums(2, vec![
        album("3", "c", 2010, AlbumKind::Live), album("2", "b", 2005, AlbumKind::Album)], 4));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().artist().unwrap();
    let shape: Vec<(AlbumKind, Vec<&str>)> = page.groups.iter()
        .map(|g| (g.kind, g.albums.iter().map(|a| a.rk.as_str()).collect())).collect();
    assert_eq!(shape, [(AlbumKind::Album, vec!["2", "1"]), (AlbumKind::Live, vec!["3"]),
        (AlbumKind::Compilation, vec!["5"])]);
}

/// An album's page is its own record and its tracks in playing order, with their discs and length.
#[test]
fn an_albums_page_reads_its_record_then_its_tracks_in_playing_order() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert!(open(&mut store, ALBUM, "931101", &holding()));
    assert_eq!(store.view().album().unwrap().title, "Link");

    expect_and_answer(&mut store, 1, album_work("931101"), album_head("Album"));
    assert!(store.pump(fixture_gate(), &holding()));
    let page = store.view().album().unwrap();
    assert_eq!((page.title.as_str(), page.artist.as_str(), page.artist_rk.as_str()), ("Album", "Artist", "930001"));
    assert_eq!((page.year, page.kind, page.thumb.as_str(), page.art.as_str()), (2004, AlbumKind::Live, "/t/931101", "/art"));
    assert_eq!((page.summary.as_str(), page.studio.as_str(), page.genres.len()), ("Notes.", "Label", 1));
    assert!(page.tracks.is_empty() && page.status() == MusicStatus::Loading);

    expect_and_answer(&mut store, 1, tracks_work("931101", 0), tracks(0, vec![
        track("d2n1", 2, 1, 1000), track("d1n2", 1, 2, 2000), track("d1n1", 1, 1, 3000)], 3));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().album().unwrap();
    assert_eq!(page.status(), MusicStatus::Ready);
    assert_eq!(page.tracks.iter().map(|t| t.rk.as_str()).collect::<Vec<_>>(), ["d1n1", "d1n2", "d2n1"]);
    assert_eq!(page.discs, [Disc { number: 1, tracks: 0..2 }, Disc { number: 2, tracks: 2..3 }]);
    assert_eq!(page.total_ms, 6000);
}

/// A playlist's page is its own record and its items in the PLAYLIST's order: no sort by disc or number, one run
/// with no disc, a track kept each time it is listed, and every window in the order it was sent.
#[test]
fn a_playlists_page_keeps_the_playlists_order_across_its_windows() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert!(open(&mut store, PLAYLIST, "938001", &holding()));
    expect_and_answer(&mut store, 1, Work::Playlist { rk: "938001".into() }, Landing::Playlist(PlaylistHead {
        title: "Mix".into(), summary: "Notes.".into(), thumb: "/playlists/938001/composite/1".into() }));
    let items = |start: usize, rows: Vec<TrackRow>, total| Landing::Items { start, got: rows.len(), rows, total };
    expect_and_answer(&mut store, 1, Work::Items { rk: "938001".into(), start: 0 },
        items(0, vec![track("b", 2, 7, 1000), track("a", 1, 1, 2000)], 4));
    expect_and_answer(&mut store, 1, Work::Items { rk: "938001".into(), start: 2 },
        items(2, vec![track("c", 1, 3, 3000), track("b", 2, 7, 1000)], 4));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().playlist().unwrap();
    assert_eq!((page.status(), page.title.as_str(), page.summary.as_str(), page.thumb.as_str()),
        (MusicStatus::Ready, "Mix", "Notes.", "/playlists/938001/composite/1"));
    assert_eq!(page.tracks.iter().map(|t| t.rk.as_str()).collect::<Vec<_>>(), ["b", "a", "c", "b"]);
    assert_eq!((page.discs.as_slice(), page.total_ms), (&[Disc { number: 1, tracks: 0..4 }][..], 7000));
    assert!(store.view().album().is_none(), "the album's slot is its own");
}

/// **A playlist grows** (the owner's report: large playlists were slow to load, because nothing showed until every
/// window had been read): its first window is shown, Ready, while the next is asked for; a read that fails after rows
/// are shown keeps them and does not read as Failed. An album's page still shows nothing until it is whole.
#[test]
fn a_playlist_shows_each_window_as_it_lands_and_keeps_its_rows_through_a_failed_read() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert!(open(&mut store, PLAYLIST, "938001", &holding()));
    expect_and_answer(&mut store, 1, Work::Playlist { rk: "938001".into() }, Landing::Playlist(PlaylistHead {
        title: "Mix".into(), summary: String::new(), thumb: String::new() }));
    let items = |start: usize, rows: Vec<TrackRow>, total| Landing::Items { start, got: rows.len(), rows, total };
    expect_and_answer(&mut store, 1, Work::Items { rk: "938001".into(), start: 0 },
        items(0, vec![track("a", 1, 1, 1000), track("b", 1, 2, 1000)], 6));
    // The next pump applies the first window and asks for the second.
    let jobs = pump(&mut store);
    assert_eq!(jobs, [job_of(&store, 1, Work::Items { rk: "938001".into(), start: 2 })]);
    let page = store.view().playlist().unwrap();
    assert_eq!((page.status(), page.tracks.len(), page.progress()), (MusicStatus::Ready, 2, (2, 6)),
        "the first window is shown while the rest is read");
    answer(jobs.into_iter().next().unwrap(), Landing::Transport);
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().playlist().unwrap();
    assert_eq!((page.status(), page.tracks.len()), (MusicStatus::Ready, 2), "a failed read keeps what is shown");
    for _ in 0..RETRY_FRAMES - 1 { plx_machine::assert_fx!(pump(&mut store), []); }
    expect_and_answer(&mut store, 1, Work::Items { rk: "938001".into(), start: 2 },
        items(2, vec![track("c", 1, 3, 1000), track("d", 1, 4, 1000), track("e", 1, 5, 1000), track("f", 1, 6, 1000)], 6));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().playlist().unwrap();
    assert_eq!(page.tracks.iter().map(|t| t.rk.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!((page.status(), page.progress(), page.total_ms), (MusicStatus::Ready, (6, 6), 6000));
}

/// The playlist's window is its own, larger one; an album's and an artist's stay at the page size.
#[test]
fn a_playlist_reads_in_larger_windows() {
    assert!(super::super::music_job::PLAYLIST_WINDOW > WINDOW);
}

/// Both pages are open at once (an album is opened from its artist's page): one pump emits a
/// request for each, the artist's first, at addresses of their own, and each answer lands on its
/// own page.
#[test]
fn both_pages_are_read_at_once_each_through_its_own_mailbox() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    open(&mut store, ALBUM, "931101", &holding());
    assert_eq!((store.generation_for_test(ARTIST), store.generation_for_test(ALBUM)), (Some(1), Some(2)),
        "the two pages take their request epochs from one counter");

    let mut jobs = pump(&mut store);
    assert_eq!(jobs, [job_of(&store, 1, artist_work("930001")), job_of(&store, 2, album_work("931101"))]);
    assert_ne!(store.music_port(ARTIST), store.music_port(ALBUM));
    let (album_job, artist_job) = (jobs.remove(1), jobs.remove(0));

    // The album's answer comes back first, and the artist's page is untouched by it.
    answer(album_job, album_head("Album"));
    let mut jobs = pump(&mut store);
    assert_eq!(jobs, [job_of(&store, 2, tracks_work("931101", 0))]);
    assert!(store.view().album().unwrap().header_ready() && !store.view().artist().unwrap().header_ready());

    answer(artist_job, artist_head("Artist"));
    answer(jobs.remove(0), tracks(0, vec![track("t1", 1, 1, 10)], 1));
    plx_machine::assert_fx!(pump(&mut store), [job_of(&store, 1, albums_work("930001", 0))]);
    assert_eq!(store.view().album().unwrap().status(), MusicStatus::Ready);
    assert_eq!(store.view().artist().unwrap().title, "Artist");
}

/// A mailbox takes only its own page's kind of answer: a window of tracks that reached the
/// artist's mailbox changes nothing there.
#[test]
fn an_answer_of_the_other_pages_kind_changes_nothing() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    let (job, port) = one(pump(&mut store));
    let before = store.view().revision();

    port.done(job.addr, MusicAnswer(tracks(0, vec![track("t1", 1, 1, 10)], 1)));
    assert!(!store.pump(fixture_gate(), &holding()));
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.progress(), store.view().revision()), (MusicStatus::Loading, (0, 0), before));
}

/// The next window starts after every row the server sent, kept or not: a row that is not an album
/// is skipped by the parser, and must not be asked for again.
#[test]
fn a_window_advances_by_the_rows_the_server_sent() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0),
        Landing::Albums { start: 0, got: WINDOW, rows: run_of_albums(0, WINDOW - 5), total: WINDOW + 1 });
    expect_and_answer(&mut store, 1, albums_work("930001", WINDOW), albums(WINDOW, run_of_albums(WINDOW, 1), WINDOW + 1));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.album_count(), page.progress()), (MusicStatus::Ready, WINDOW - 4, (WINDOW + 1, WINDOW + 1)));
}

/// A window of no rows ends the listing whatever size the server claimed, and a listing with no
/// rows at all is Empty: an artist with no albums, an album whose every row failed to parse.
#[test]
fn an_empty_window_ends_the_listing_and_a_listing_with_no_rows_is_empty() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0), albums(0, run_of_albums(0, 3), 99));
    expect_and_answer(&mut store, 1, albums_work("930001", 3), albums(3, vec![], 99));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.album_count(), page.progress()), (MusicStatus::Ready, 3, (3, 3)));

    open(&mut store, ALBUM, "931101", &holding());
    let generation = store.generation_for_test(ALBUM).unwrap();
    expect_and_answer(&mut store, generation, album_work("931101"), album_head("Album"));
    expect_and_answer(&mut store, generation, tracks_work("931101", 0),
        Landing::Tracks { start: 0, got: 2, rows: vec![], total: 2 });
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().album().unwrap();
    assert_eq!((page.status(), page.tracks.len(), page.discs.len()), (MusicStatus::Empty, 0, 0));
}

/// Windows are asked for in order, one at a time: an answer for any other offset is dropped.
#[test]
fn a_window_from_another_offset_is_dropped() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0), albums(WINDOW, run_of_albums(0, 2), 2 * WINDOW));
    let before = store.view().revision();
    // the dropped answer released the claim, so the window the page still needs is asked for again
    plx_machine::assert_fx!(pump(&mut store), [job_of(&store, 1, albums_work("930001", 0))]);
    assert_eq!((store.view().artist().unwrap().progress(), store.view().revision()), ((0, 0), before));
}

/// A refused or absent item is final: the page reads Unavailable and nothing more is asked for it.
#[test]
fn a_refused_or_missing_item_is_unavailable_and_is_not_asked_for_again() {
    let _serial = plx_base::testlock::serial();
    for what in [Landing::Denied, Landing::Missing] {
        let mut store = MusicStore::default();
        open(&mut store, ALBUM, "931101", &holding());
        expect_and_answer(&mut store, 1, album_work("931101"), what);
        for _ in 0..2 * RETRY_FRAMES {
            plx_machine::assert_fx!(pump(&mut store), []);
        }
        assert_eq!(store.view().album().unwrap().status(), MusicStatus::Unavailable);
        assert!(!open(&mut store, ALBUM, "931101", &holding()), "opening it again does not ask again");
    }
}

/// An item with no key names nothing a server could be asked for.
#[test]
fn an_item_with_no_key_is_unavailable_and_asks_nothing() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert!(open(&mut store, ARTIST, "", &holding()));
    plx_machine::assert_fx!(pump(&mut store), []);
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Unavailable);
}

/// A failed read marks the page Failed and holds the next attempt off; the attempt then resumes at
/// the window that failed, with the rows read before it kept. Opening the page again asks at once.
#[test]
fn a_failed_read_holds_off_then_resumes_at_the_window_that_failed() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    expect_and_answer(&mut store, 1, artist_work("930001"), artist_head("Artist"));
    expect_and_answer(&mut store, 1, albums_work("930001", 0), albums(0, run_of_albums(0, 2), 4));
    expect_and_answer(&mut store, 1, albums_work("930001", 2), Landing::Transport);

    // The pump that takes the failure starts the hold-off, and the page says so once.
    assert!(store.pump(fixture_gate(), &holding()));
    plx_machine::assert_fx!(store.take_jobs(), []);
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Failed);
    let held_at = store.view().revision();
    for _ in 1..RETRY_FRAMES {
        plx_machine::assert_fx!(pump(&mut store), []);
    }
    assert_eq!(store.view().revision(), held_at, "held off: nothing about the page moves");

    expect_and_answer(&mut store, 1, albums_work("930001", 2), albums(2, run_of_albums(2, 2), 4));
    plx_machine::assert_fx!(pump(&mut store), []);
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.album_count()), (MusicStatus::Ready, 4), "the first window's rows were kept");

    // A page that failed and is opened again asks at once, without waiting the hold-off out.
    open(&mut store, ALBUM, "931101", &holding());
    let generation = store.generation_for_test(ALBUM).unwrap();
    expect_and_answer(&mut store, generation, album_work("931101"), Landing::Transport);
    assert!(store.pump(fixture_gate(), &holding()));
    plx_machine::assert_fx!(store.take_jobs(), []);
    assert!(open(&mut store, ALBUM, "931101", &holding()), "a failed page opened again is a change");
    assert_eq!(store.view().album().unwrap().status(), MusicStatus::Loading);
    plx_machine::assert_fx!(pump(&mut store), [job_of(&store, generation, album_work("931101"))]);
}

/// A server that holds no client has nothing to ask: no job, the page reads Failed, and the next
/// attempt is held off for a stretch of frames. When the server comes up the page is read anew.
#[test]
fn a_server_without_a_client_emits_nothing_reads_failed_and_holds_off() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    let none = ClientKeys::default();
    open(&mut store, ARTIST, "930001", &none);

    assert!(store.pump(fixture_gate(), &none), "the page became Failed");
    plx_machine::assert_fx!(store.take_jobs(), []);
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Failed);
    assert!(!store.adapter_for_test().busy_for_test(ARTIST), "no claim was made");

    // Still no client: neither during the hold-off nor when it ends does the page change again.
    let held_at = store.view().revision();
    for _ in 0..2 * RETRY_FRAMES {
        assert!(!store.pump(fixture_gate(), &none));
        plx_machine::assert_fx!(store.take_jobs(), []);
    }
    assert_eq!(store.view().revision(), held_at);

    // The server comes up: the page was read through no client, so it is rebuilt against the one
    // the registry now holds and asks at once, under a new request epoch.
    assert!(store.pump(fixture_gate(), &holding()));
    plx_machine::assert_fx!(store.take_jobs(), [job_of(&store, 2, artist_work("930001"))]);
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Loading);
}

/// A page read through one client is rebuilt when the registry answers with another (a retoken, a
/// re-registration): the step compares the answer it was handed with the one the page was read
/// through, and reads nothing from the registry itself. The other page's server did not change, so
/// that page is left as it is.
#[test]
fn a_different_client_answer_rebuilds_the_page_and_asks_again() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    let generation = artist_ready(&mut store, run_of_albums(0, 3));
    let other = ServerId::from_raw(4);
    let both = |token| ClientKeys::from_keys([(sid(), ClientKey { token, ..KEY }), (other, KEY)]);
    assert!(store.run(MusicCmd::Open { slot: ALBUM, id: MusicRef::new(other, "77", "Elsewhere") }, &both(KEY.token)));
    let _ = store.pump(fixture_gate(), &both(KEY.token));
    let album_generation = store.generation_for_test(ALBUM);
    let _ = one(store.take_jobs());

    assert!(store.pump(fixture_gate(), &both(KEY.token + 1)), "a page read through another credential is rebuilt");
    assert_ne!(store.generation_for_test(ARTIST), Some(generation), "…as a new listing");
    assert_eq!(store.generation_for_test(ALBUM), album_generation, "the other server's page is not");
    let (job, _) = one(store.take_jobs());
    assert_eq!(job.req.server(), (sid(), ClientKey { token: KEY.token + 1, ..KEY }),
        "the new request names the client the registry now holds");
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.album_count(), page.header_ready()), (MusicStatus::Loading, 0, false));

    // The same answer again changes nothing.
    assert!(!store.pump(fixture_gate(), &both(KEY.token + 1)));
}

/// A refusal hands the request's claim back and the step sees it: the page backs off instead of
/// asking again every frame, then asks once. The runner refuses a job whose admission the tape
/// declined, whose client the registry no longer holds, or that it could start no thread for.
#[test]
fn a_refused_request_releases_its_claim_backs_off_and_is_asked_again() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    let (job, port) = one(pump(&mut store));
    assert!(store.adapter_for_test().busy_for_test(ARTIST));

    port.refused(job.addr);
    assert!(!store.adapter_for_test().busy_for_test(ARTIST), "the refusal released the claim");
    assert!(!store.adapter_for_test().has_mail_for_test(ARTIST), "a refusal answers nothing");

    for _ in 0..RETRY_FRAMES {
        plx_machine::assert_fx!(pump(&mut store), []);
    }
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Loading, "a refusal is not a failed read");
    plx_machine::assert_fx!(pump(&mut store), [job_of(&store, 1, artist_work("930001"))]);
}

/// A refusal that arrives after a newer request has claimed leaves the newer claim alone and is
/// not remembered: the runner refuses a job on its own time, and by then the page may have moved.
#[test]
fn a_refusal_for_a_superseded_request_leaves_the_newer_claim() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    let (old, old_port) = one(pump(&mut store));

    open(&mut store, ARTIST, "930002", &holding()); // another artist supersedes the first
    let (new, _) = one(pump(&mut store));
    assert_ne!(new.addr, old.addr);

    old_port.refused(old.addr);
    assert!(store.adapter_for_test().busy_for_test(ARTIST),
        "the old request's refusal did not release the claim the new one holds");
    answer(StoreJob::Music(new, store.music_port(ARTIST)), artist_head("Second"));
    plx_machine::assert_fx!(pump(&mut store), [job_of(&store, 2, albums_work("930002", 0))]);
}

/// An answer is stamped with its request's epoch, so the pump applies the current listing's
/// answer and discards one for a listing it has since superseded.
#[test]
fn an_answer_applies_to_its_own_listing_and_a_superseded_one_is_dropped() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    let stale = pump(&mut store).remove(0);

    open(&mut store, ARTIST, "930002", &holding());
    let current = pump(&mut store).remove(0);

    answer(stale, artist_head("Stale"));
    store.pump(fixture_gate(), &holding());
    assert!(!store.view().artist().unwrap().header_ready(), "a superseded listing's answer lands nowhere");
    assert!(store.adapter_for_test().busy_for_test(ARTIST), "…and leaves the current request's claim held");

    answer(current, artist_head("Fresh"));
    assert!(store.pump(fixture_gate(), &holding()));
    let page = store.view().artist().unwrap();
    assert!(page.header_ready());
    assert_eq!((page.title.as_str(), page.id().rk.as_str()), ("Fresh", "930002"));
}

/// Opening the item a page already holds reads nothing again, and opening another item replaces
/// that page only: the artist's listing is still there when its album's page is replaced or closed.
#[test]
fn opening_the_same_item_keeps_the_page_and_another_item_replaces_only_its_slot() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    let generation = artist_ready(&mut store, run_of_albums(0, 3));
    let revision = store.view().revision();

    assert!(!open(&mut store, ARTIST, "930001", &holding()), "the same item is not a change");
    assert_eq!((store.generation_for_test(ARTIST), store.view().revision()), (Some(generation), revision));
    plx_machine::assert_fx!(pump(&mut store), []);

    assert!(open(&mut store, ALBUM, "931101", &holding()));
    assert!(open(&mut store, ALBUM, "931102", &holding()), "another album replaces the first");
    let (job, _) = one(pump(&mut store));
    assert_eq!(job.req.slot(), ALBUM);
    let page = store.view().artist().unwrap();
    assert_eq!((page.status(), page.album_count()), (MusicStatus::Ready, 3), "the artist's page was not read again");
    assert_eq!(store.generation_for_test(ARTIST), Some(generation));
}

/// A page closes the item it names and no other: a page that closes late, after its slot was
/// opened on another item, takes nothing with it.
#[test]
fn a_close_closes_the_item_it_names_and_no_other() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    open(&mut store, ARTIST, "930002", &holding());
    let (job, port) = one(pump(&mut store));

    assert!(!store.run(MusicCmd::Close { slot: ARTIST, id: item("930001") }, &holding()), "not the item the slot holds");
    assert!(!store.run(MusicCmd::Close { slot: ALBUM, id: item("930002") }, &holding()), "not that slot's item");
    assert_eq!(store.view().artist().unwrap().id().rk, "930002");
    assert!(store.adapter_for_test().busy_for_test(ARTIST));

    assert!(store.run(MusicCmd::Close { slot: ARTIST, id: item("930002") }, &holding()));
    assert!(store.view().artist().is_none());
    assert!(!store.adapter_for_test().busy_for_test(ARTIST), "the closed page's claim was released");
    // its answer, when it comes, lands on nothing, and nothing is asked for a closed page
    port.done(job.addr, MusicAnswer(artist_head("Late")));
    assert!(!store.pump(fixture_gate(), &holding()));
    plx_machine::assert_fx!(store.take_jobs(), []);
    assert!(store.view().artist().is_none());
}

/// A job's port is captured when the job is emitted. A `Reset` between the request and the runner
/// rotates the store's adapter and drops both pages, and the job still answers into the retired
/// adapter, where nothing is pumped, never into the replacement's mailbox.
#[test]
fn a_reset_drops_both_pages_and_a_job_emitted_before_it_answers_into_the_retired_adapter() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    open(&mut store, ALBUM, "931101", &holding());
    let jobs = pump(&mut store);
    let Some(StoreJob::Music(job, port)) = jobs.into_iter().next() else { panic!("not a music job") };
    assert_eq!(port, store.music_port(ARTIST));

    assert!(store.run(MusicCmd::Reset, &holding()));
    assert!(store.view().artist().is_none() && store.view().album().is_none());
    assert_ne!(port, store.music_port(ARTIST), "the job holds the retired adapter's port");
    assert!(!store.run(MusicCmd::Reset, &holding()), "resetting an empty store changes nothing");
    open(&mut store, ARTIST, "930001", &holding());

    port.done(job.addr, MusicAnswer(artist_head("Old")));
    assert!(!store.adapter_for_test().has_mail_for_test(ARTIST), "the replacement's mailbox never sees the answer");
}

/// The notice (what the Bridge delivers to the screens) is raised by every change and by nothing
/// else: an idle pump raises none.
#[test]
fn every_change_raises_the_notice_and_an_idle_pump_raises_none() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    assert_eq!(store.take_notice(), None);
    open(&mut store, ARTIST, "930001", &holding());
    assert!(store.take_notice().is_some(), "an open is a change");

    let job = pump(&mut store).remove(0);
    assert_eq!(store.take_notice(), None, "emitting a request changes nothing a screen reads");
    answer(job, artist_head("Artist"));
    store.pump(fixture_gate(), &holding());
    let landed = store.take_notice().expect("a landing is a change");
    assert_eq!(landed, store.gen());
    let _ = store.take_jobs();
    store.pump(fixture_gate(), &holding());
    assert_eq!(store.take_notice(), None);
}

/// DUMP MODE through the real pump: a page's request that is out lands on the pump that runs,
/// however late the worker posts, and the pump waits on that page's mailbox only. The album's page
/// has nothing out, so its take returns at once instead of failing closed.
#[test]
fn dump_mode_a_request_out_lands_on_the_pump_that_runs_and_an_idle_page_does_not_wait() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    open(&mut store, ALBUM, "", &holding()); // open, and with nothing to ask
    let (job, port) = one(pump(&mut store));
    let gate = plx_machine::landgate::Gate::default();
    gate.arm_dump(std::time::Duration::from_secs(20));
    let join = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(25));
        port.done(job.addr, MusicAnswer(artist_head("Artist")));
    });
    assert!(store.pump(&gate, &holding()), "the record the pump owed must be taken by the pump that asked");
    assert!(store.view().artist().unwrap().header_ready());
    join.join().unwrap();
}

/// Under a replay the answer comes from the recording, not the mailbox, so nothing takes the mail
/// that would have released the request's claim. The page must still go on to its next request:
/// the admissions a recording holds are the header's AND each window's.
#[test]
fn a_replayed_answer_releases_the_claim_so_the_next_request_is_asked() {
    let _serial = plx_base::testlock::serial();
    let mut store = MusicStore::default();
    open(&mut store, ARTIST, "930001", &holding());
    let request = |work: Work| MusicReq { sid: sid(), key: KEY, work }.admission(music_addr(1));
    let recorded = |what: Landing| serde_json::json!({"kind":"content","store":"music","slot":0,
        "data":serde_json::to_value(Mail { gen: 1, what }).unwrap()});
    let admitted = |work: Work| serde_json::json!({"content_resource":true,"request":request(work),"admitted":true});
    // What the runner does with each job under a replay: it asks the tape and launches nothing.
    let admit = |store: &mut MusicStore| {
        let (job, _) = one(store.take_jobs());
        assert!(tape::admit(job.req.admission(job.addr), || panic!("a replay launches nothing")));
    };
    tape::init(None, true);

    // Each frame is handed what the recording holds for it: the admissions it made and the
    // landings it took.
    tape::begin([admitted(artist_work("930001"))].into(), [].into());
    assert!(!store.pump(fixture_gate(), &holding()));
    admit(&mut store);

    tape::begin([admitted(albums_work("930001", 0))].into(), [recorded(artist_head("Recorded"))].into());
    assert!(store.pump(fixture_gate(), &holding()), "the recorded record lands");
    assert_eq!(store.view().artist().unwrap().title, "Recorded");
    admit(&mut store); // the same pump went on to ask for the first window

    tape::begin([].into(), [recorded(albums(0, run_of_albums(0, 2), 2))].into());
    assert!(store.pump(fixture_gate(), &holding()));
    assert_eq!(store.view().artist().unwrap().status(), MusicStatus::Ready);
    assert!(!store.adapter_for_test().busy_for_test(ARTIST));
    assert!(!store.has_jobs());

    let results = tape::take_results();
    let (requests, failure) = tape::finish();
    tape::reset_for_test();
    assert_eq!(failure, None);
    assert_eq!((requests.len(), results.len()), (2, 2), "both admissions and both landings were consumed");
    for result in &results {
        assert_eq!(tape::validate_result(result), Ok((super::super::StoreId::Music, 0)));
    }
    for request in &requests {
        assert_eq!(tape::validate_admission(request, KEY.instance), Ok(()));
    }
}
