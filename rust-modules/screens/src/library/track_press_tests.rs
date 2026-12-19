// OK on a row of a music library's Tracks listing plays the track as the start of a queue of the
// listing, instead of opening the page of the album that lists it (the owner's report, 2026-12-19:
// "selecting a track should start the track playing in a play queue, right now it goes to artist").
use super::*;
use plx_data::browse::LibraryType;
use plx_data::pms::{PmsMovie, TrackFacts, KIND_TRACK};

fn tracks_page() -> LibraryScreen {
    LibraryScreen::new(ENTRY, InstanceId(23), SecKind::Artist)
}

/// A Tracks listing of `n` rows of section 4, sorted by title, every row with a file but the one at `no_file`.
fn as_tracks(n: usize, no_file: Option<usize>) -> Fixture {
    let mut fixture = Fixture::new();
    let sid = plx_plex::plex::ServerId::from_raw(0);
    let rows = (0..n).map(|i| PmsMovie {
        sid, rk: format!("{}", 936_001 + i), title: format!("Track {i}"), kind: KIND_TRACK,
        show_rk: "931101".into(), dur_ns: 200_000_000_000, acodec: "flac".into(),
        part: if Some(i) == no_file { String::new() } else { format!("/library/parts/{i}/1/file.flac") },
        track: Some(TrackFacts { album_artist: "Artist".into(), album: "Album".into(), rating: 0 }),
        byline: Some("Artist".into()), ..Default::default()
    }).collect();
    fixture.directory = plx_data::browse::view::DirectorySnapshot::fixture(1, 0, vec![
        plx_data::browse::view::SectionView { sid: Some(sid), key: 4, kind: SecKind::Artist,
            row: plx_data::browse::SrcRow { section: 0, title: "Music".into(), pinned: true, current: true, ..Default::default() } }]);
    fixture.listing = fixture.listing.with_library_type(LibraryType::Tracks).with_section(1, 4)
        .with_sorts(&[("titleSort", "Title")], 0).with_total(n).with_page(0, rows);
    fixture
}

fn run(page: &mut LibraryScreen, fixture: &Fixture, event: ScreenEvent<HostFixture>) -> Vec<Fx<HostFixture>> {
    let mut out = Vec::new();
    let mut present = plx_machine::present::Present::new();
    page.step(&event, &fixture.cx(None), &mut Effects::new(&mut out, MachineId::Instance(InstanceId(23)), &mut present));
    out.into_iter().map(|effect| effect.fx).collect()
}

fn press_row(page: &mut LibraryScreen, fixture: &Fixture, row: usize) -> Vec<Fx<HostFixture>> {
    run(page, fixture, ScreenEvent::Mount);
    page.initial = false;
    let elem = page.pair.detail.elem_at(row).expect("the row is an element");
    page.relayout(Some(page.key(elem)));
    run(page, fixture, ScreenEvent::Activate(elem))
}

/// **The defect:** OK on a track opened its album's page (`LibraryReq::Detail`). It plays the track: the
/// queue is the server's of the listing as it is sorted, started at that track, and until that lands the
/// rows of the list from the pressed one on.
#[test]
fn ok_on_a_row_of_the_tracks_listing_plays_it_as_the_start_of_the_listings_queue() {
    let _guard = plx_base::testlock::serial();
    let fixture = as_tracks(12, None);
    let mut page = tracks_page();
    let out = press_row(&mut page, &fixture, 4);
    let [Fx::App(AppFx::Content(crate::registry::ContentReq::Play {
        play: crate::registry::PlayIntent::Tracks { tracks, start, container, shuffle, .. }, resume_ns: 0 }))] = out.as_slice()
    else { panic!("the press plays the track ({} effects)", out.len()) };
    assert_eq!((*start, *shuffle), (0, false));
    assert_eq!(tracks.iter().map(|t| t.rk.as_str()).collect::<Vec<_>>(),
        ["936005", "936006", "936007", "936008", "936009", "936010", "936011", "936012"], "from the pressed row on");
    assert!(tracks.iter().all(|t| t.playable() && t.album == "Album"));
    let plx_plex::plex::QueueOf::Directory(path) = container else { panic!("the listing is the queue: {container:?}") };
    assert!(path.starts_with("/library/sections/4/all?"), "{path}");
    assert!(path.contains("type=10") && path.contains("sort=titleSort"), "{path}");
    assert!(!path.contains("X-Plex-Container"), "no paging window: {path}");
}

/// A row with no file plays nothing and keeps the old press (its album's page): only OK on a playable track
/// plays.
#[test]
fn a_track_with_no_file_keeps_its_old_press() {
    let _guard = plx_base::testlock::serial();
    let fixture = as_tracks(6, Some(2));
    let mut page = tracks_page();
    let out = press_row(&mut page, &fixture, 2);
    assert!(matches!(out.as_slice(), [Fx::App(AppFx::Library(LibraryReq::Detail { .. }))]), "{} effects", out.len());
}

/// Any other listing keeps its press: an album's cover in the Albums listing opens the album.
#[test]
fn a_row_of_another_listing_opens_its_page() {
    let _guard = plx_base::testlock::serial();
    let mut fixture = as_tracks(6, None);
    fixture.listing = fixture.listing.with_library_type(LibraryType::Albums);
    let mut page = tracks_page();
    let out = press_row(&mut page, &fixture, 1);
    assert!(matches!(out.as_slice(), [Fx::App(AppFx::Library(LibraryReq::Detail { .. }))]), "{} effects", out.len());
}
