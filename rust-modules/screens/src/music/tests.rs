//! Host tests for the artist's, the album's and the playlist's page: each mounted over a Music store with a page
//! stood ready (`MusicStore::install_*_for_test`), stepped with the events the container sends and
//! read through the same `Focusable` the focus engine reads.
//!
//! What these can see: which sections exist, what each element is called and names, what a press
//! asks for, where a row stands, and that a draw clears the frame. What they cannot: anything else
//! drawn (the capture scenes), and what the application does with the request (`src/app`'s tests).

use super::album::AlbumScreen;
use super::artist::ArtistScreen;
use crate::registry::{AppFx, ContentArg, ContentReq, MusicLike, PageMemory, PlayIntent};
use plx_data::music::{AlbumKind, AlbumRow, TrackRow};
use plx_data::stores::music::{MusicRef, MusicSlot, MusicStatus, MusicStore, MusicView};
use plx_machine::machine::{Cx, Effects, EntryId, FocusKey, FocusRead, Fx, Host, InputOwner, Machine, PressRead, Tick};
use plx_plex::plex::ServerId;
use plx_ui::a11y::{A11yPath, Role};
use plx_ui::fixture::FixtureMeasure;
use plx_ui::screen::{By, Focusable, Screen, ScreenEvent};

pub(crate) struct MusicHost;
impl Host for MusicHost {
    type Arg = super::super::family::SettingsPage;
    type Fx = AppFx;
    type Msg = crate::registry::AppMsg;
    type Elem = u32;
    type Views<'a> = MusicView<'a>;
    type Init = super::super::family::NoInit;
    type Memory = PageMemory;
}
impl crate::registry::ScreenInputsLike for MusicHost {
    fn screen_inputs<'a>(_: &Cx<'a, Self>) -> &'a crate::registry::ScreenInputs { crate::registry::caption_fixture() }
}
impl MusicLike for MusicHost {
    fn music<'a>(cx: &Cx<'a, Self>) -> MusicView<'a> { cx.views }
}

const ENTRY: EntryId = EntryId(9);

fn artist_ref() -> MusicRef { MusicRef::new(ServerId::UNSET, "930001", "The Artist") }
fn album_ref() -> MusicRef { MusicRef::new(ServerId::UNSET, "931101", "The Album") }

fn album(rk: &str, year: i32, kind: AlbumKind) -> AlbumRow {
    AlbumRow { rk: rk.into(), title: format!("Album {rk}"), year, thumb: format!("/library/metadata/{rk}/thumb/1"),
        artist_rk: "930001".into(), artist: "The Artist".into(), kind, tracks: 10, played: 0, added_at: 0 }
}

fn track(rk: &str, disc: u32, index: u32, part: &str) -> TrackRow {
    TrackRow { rk: rk.into(), title: format!("Track {rk}"), index, disc, dur_ms: 187_000, performer: String::new(),
        album_rk: "931101".into(), album: "The Album".into(), artist_rk: "930001".into(), artist: "The Artist".into(),
        thumb: String::new(), plays: 0, rating: 0, part: part.into(), container: "flac".into(), codec: "flac".into() }
}

/// Three albums, two singles and a live album: three shelves.
fn discography() -> Vec<AlbumRow> {
    vec![album("a1", 1999, AlbumKind::Album), album("a2", 2005, AlbumKind::Album), album("a3", 2010, AlbumKind::Album),
        album("s1", 2001, AlbumKind::SingleEp), album("s2", 2002, AlbumKind::SingleEp), album("l1", 2007, AlbumKind::Live)]
}

/// Five tracks on two discs; the fourth has no file.
fn track_list() -> Vec<TrackRow> {
    vec![track("t1", 1, 1, "/p/1"), track("t2", 1, 2, "/p/2"), track("t3", 1, 3, "/p/3"),
        track("t4", 2, 1, ""), track("t5", 2, 2, "/p/5")]
}

/// A page over a store, stepped the way the container steps it.
struct Rig<S> {
    store: MusicStore,
    screen: S,
    focus: Option<FocusKey<u32>>,
    ms: u32,
}

impl<S: Machine<MusicHost, Ev = ScreenEvent<MusicHost>>> Rig<S> {
    fn new(store: MusicStore, screen: S) -> Self {
        let mut rig = Self { store, screen, focus: None, ms: 0 };
        // the stack lays its sections out on the first event it sees
        rig.step(ScreenEvent::Tick(Tick { ms: 0, dt_us: 16_667 }));
        rig
    }

    fn cx(&self) -> Cx<'_, MusicHost> {
        Cx { views: self.store.view(), tick: Tick { ms: self.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
            modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
            press: PressRead { scale: 1.0, owner: self.focus, ..Default::default() },
            focus: FocusRead { current: self.focus, ..Default::default() },
            owner: InputOwner::Entry(ENTRY) }
    }

    /// Step one event and answer the application effects it pushed.
    fn step(&mut self, ev: ScreenEvent<MusicHost>) -> Vec<AppFx> {
        let mut present = plx_machine::present::Present::new();
        let mut out = Vec::new();
        {
            let cx = Cx { views: self.store.view(), tick: Tick { ms: self.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
                modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
                press: PressRead { scale: 1.0, owner: self.focus, ..Default::default() },
                focus: FocusRead { current: self.focus, ..Default::default() }, owner: InputOwner::Entry(ENTRY) };
            let mut fx = Effects::new(&mut out,
                plx_machine::machine::MachineId::Instance(plx_machine::machine::InstanceId(9)), &mut present);
            self.screen.step(&ev, &cx, &mut fx);
        }
        out.into_iter().filter_map(|stamped| match stamped.fx { Fx::App(app) => Some(app), _ => None }).collect()
    }

    fn focus(&mut self, elem: u32) {
        let (from, to) = (self.focus, FocusKey { entry: ENTRY, elem });
        self.focus = Some(to);
        self.step(ScreenEvent::FocusMoved { from, to, by: By::Dir });
    }
}

fn artist_rig(albums: Vec<AlbumRow>) -> Rig<ArtistScreen> {
    let mut store = MusicStore::default();
    store.install_artist_for_test(artist_ref(), albums);
    Rig::new(store, ArtistScreen::new(ENTRY, artist_ref()))
}

fn album_rig(tracks: Vec<TrackRow>) -> Rig<AlbumScreen> {
    let mut store = MusicStore::default();
    store.install_album_for_test(album_ref(), "The Artist", 2004, tracks);
    Rig::new(store, AlbumScreen::new(ENTRY, album_ref()))
}

fn playlist_ref() -> MusicRef { MusicRef::new(ServerId::UNSET, "938001", "The Playlist") }

fn playlist_rig(tracks: Vec<TrackRow>) -> Rig<AlbumScreen> {
    let mut store = MusicStore::default();
    store.install_playlist_for_test(playlist_ref(), tracks);
    Rig::new(store, AlbumScreen::playlist(ENTRY, playlist_ref()))
}

fn ids<S: Focusable<MusicHost>>(screen: &S, cx: &Cx<'_, MusicHost>) -> Vec<(String, Role, Option<String>)> {
    plx_ui::a11y::listing::<MusicHost, _>(screen, cx).into_iter()
        .map(|a| (a.path.to_string(), a.role, a.subject.map(|s| s.into_owned()))).collect()
}

fn find<S: Focusable<MusicHost>>(screen: &S, cx: &Cx<'_, MusicHost>, id: &str) -> Option<u32> {
    screen.a11y_find(&A11yPath::parse_relative(id).expect("a path"), cx)
}

/// The artist's page through the id conformance (`ContentArg::Artist`; the registry's coverage
/// table calls this): ready with three shelves, and failed with its *Try again*.
pub(crate) fn artist_conforms() -> plx_ui::a11y::Namespaces {
    use plx_ui::a11y::conform;
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut namespaces = Vec::new();
    let rig = artist_rig(discography());
    namespaces.push(conform::<MusicHost, _>(&rig.screen, &rig.cx()));
    let mut failed = artist_rig(Vec::new());
    failed.store.set_status_for_test(MusicSlot::Artist, MusicStatus::Failed);
    failed.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    namespaces.push(conform::<MusicHost, _>(&failed.screen, &failed.cx()));
    namespaces
}

/// The album's page through the id conformance (`ContentArg::Album`): ready with its list, and
/// failed with its *Try again*.
pub(crate) fn album_conforms() -> plx_ui::a11y::Namespaces {
    use plx_ui::a11y::conform;
    let _guard = plx_base::testlock::serial();
    let mut namespaces = Vec::new();
    let rig = album_rig(track_list());
    namespaces.push(conform::<MusicHost, _>(&rig.screen, &rig.cx()));
    let mut failed = album_rig(Vec::new());
    failed.store.set_status_for_test(MusicSlot::Album, MusicStatus::Failed);
    failed.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    namespaces.push(conform::<MusicHost, _>(&failed.screen, &failed.cx()));
    namespaces
}

/// The playlist's page through the id conformance (`ContentArg::Playlist`), ready and failed.
pub(crate) fn playlist_conforms() -> plx_ui::a11y::Namespaces {
    use plx_ui::a11y::conform;
    let _guard = plx_base::testlock::serial();
    let mut namespaces = Vec::new();
    let rig = playlist_rig(track_list());
    namespaces.push(conform::<MusicHost, _>(&rig.screen, &rig.cx()));
    let mut failed = playlist_rig(Vec::new());
    failed.store.set_status_for_test(MusicSlot::Playlist, MusicStatus::Failed);
    failed.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    namespaces.push(conform::<MusicHost, _>(&failed.screen, &failed.cx()));
    namespaces
}

/// **A playlist's page is the album's over the playlist's own list**: it opens and closes the playlist's slot, keeps the
/// playlist's order with no disc heading although its tracks come from several discs, and Play, a row and Shuffle all
/// name the playlist as the queue's container.
#[test]
fn a_playlists_page_lists_its_own_order_and_plays_the_playlist() {
    use plx_data::stores::music::MusicCmd;
    use plx_data::stores::StoreCmd;
    let _guard = plx_base::testlock::serial();
    let mut rig = playlist_rig(vec![track("p3", 2, 9, "/p/3"), track("p1", 1, 1, "/p/1"), track("p2", 1, 4, "/p/2")]);
    let opened = rig.step(ScreenEvent::Uncover);
    assert!(matches!(opened.as_slice(),
        [AppFx::Store(_, StoreCmd::Music(MusicCmd::Open { slot: MusicSlot::Playlist, id }))] if id.rk == "938001"));
    let row = plx_ui::table::ROW_H;
    let y = |n: usize| {
        let cx = rig.cx();
        let elem = find(&rig.screen, &cx, &format!("tracks.{n}")).expect("a row");
        Focusable::<MusicHost>::place(&rig.screen, &elem, &cx, plx_ui::screen::At::SpringTarget).expect("placed").rect.y
    };
    assert_eq!((y(1) - y(0), y(2) - y(1)), (row, row), "no heading between two discs' tracks");

    let want = plx_plex::plex::QueueOf::Playlist("938001".into());
    for (id, at, shuffled) in [("head.play", 0, false), ("tracks.1", 1, false), ("head.shuffle", 0, true)] {
        let elem = find(&rig.screen, &rig.cx(), id).expect("a control");
        rig.focus(elem);
        let asked = rig.step(ScreenEvent::Activate(elem));
        assert_eq!(asked_tracks(&asked), Some((vec!["p3", "p1", "p2"], at)), "{id}");
        assert!(matches!(asked.as_slice(), [AppFx::Content(ContentReq::Play {
            play: PlayIntent::Tracks { container, shuffle, .. }, .. })] if *container == want && *shuffle == shuffled), "{id}");
    }
    let closed = rig.step(ScreenEvent::WillLeave(plx_machine::machine::Leave::ForGood));
    assert!(matches!(closed.as_slice(),
        [AppFx::Store(_, StoreCmd::Music(MusicCmd::Close { slot: MusicSlot::Playlist, .. }))]));
}

#[test]
fn both_pages_answer_accessibility_ids_under_their_own_namespaces() {
    assert_eq!(artist_conforms(), ["artist", "artist"]);
    assert_eq!(album_conforms(), ["album", "album"]);
    assert_eq!(playlist_conforms(), ["playlist", "playlist"]);
}

#[test]
fn an_artist_has_a_grid_per_kind_it_has_newest_first_and_a_cover_names_its_album() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let rig = artist_rig(discography());
    let cx = rig.cx();
    let cards: Vec<_> = ids(&rig.screen, &cx).into_iter().filter(|(_, role, _)| *role == Role::Card).collect();
    let shown: Vec<(&str, Option<&str>)> = cards.iter().map(|(path, _, subject)| (path.as_str(), subject.as_deref())).collect();
    // Grid 0 is the albums, 1 the singles and EPs, 2 the live albums; no compilations, so no grid 3.
    assert_eq!(shown, [
        ("albums.0.card.0", Some("a3")), ("albums.0.card.1", Some("a2")), ("albums.0.card.2", Some("a1")),
        ("albums.1.card.0", Some("s2")), ("albums.1.card.1", Some("s1")),
        ("albums.2.card.0", Some("l1")),
    ]);
    assert!(ids(&rig.screen, &cx).iter().all(|(path, _, _)| !path.starts_with("section.")), "a section left unnamed");
}

#[test]
fn ok_on_a_cover_opens_that_albums_page() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut rig = artist_rig(discography());
    let cover = find(&rig.screen, &rig.cx(), "albums.1.card.0").expect("the first single");
    rig.focus(cover);
    let asked = rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(1)));
    let [AppFx::Content(ContentReq::Push(ContentArg::Album(id)))] = asked.as_slice() else {
        panic!("OK on a cover pushes one album page, and {} effects came", asked.len());
    };
    assert_eq!((id.rk.as_str(), id.name.as_str(), id.sid), ("s2", "Album s2", ServerId::UNSET));
}

#[test]
fn a_page_asks_the_store_for_its_item_on_entry_and_releases_it_only_when_left_for_good() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    use plx_data::stores::music::MusicCmd;
    use plx_data::stores::StoreCmd;
    let mut rig = artist_rig(discography());
    let opened = rig.step(ScreenEvent::Uncover);
    assert!(matches!(opened.as_slice(),
        [AppFx::Store(_, StoreCmd::Music(MusicCmd::Open { slot: MusicSlot::Artist, id }))] if id.rk == "930001"));
    // Covered by the album's page: the artist's listing stays in the store for the way back.
    assert!(rig.step(ScreenEvent::Cover).is_empty());
    let closed = rig.step(ScreenEvent::WillLeave(plx_machine::machine::Leave::ForGood));
    assert!(matches!(closed.as_slice(),
        [AppFx::Store(_, StoreCmd::Music(MusicCmd::Close { slot: MusicSlot::Artist, id }))] if id.rk == "930001"));
}

#[test]
fn an_album_lists_play_and_a_row_per_track_and_each_names_the_track_it_plays() {
    let _guard = plx_base::testlock::serial();
    let rig = album_rig(track_list());
    let cx = rig.cx();
    let shown = ids(&rig.screen, &cx);
    let shown: Vec<(&str, Option<&str>)> = shown.iter().map(|(path, _, subject)| (path.as_str(), subject.as_deref())).collect();
    assert_eq!(shown, [
        ("head.play", Some("t1")), ("head.shuffle", None),
        ("tracks.0", Some("t1")), ("tracks.1", Some("t2")), ("tracks.2", Some("t3")),
        ("tracks.3", Some("t4")), ("tracks.4", Some("t5")),
    ]);
}

fn asked_tracks(asked: &[AppFx]) -> Option<(Vec<&str>, usize)> {
    match asked {
        [AppFx::Content(ContentReq::Play { play: PlayIntent::Tracks { tracks, start, .. }, resume_ns: 0 })] =>
            Some((tracks.iter().map(|t| t.rk.as_str()).collect(), *start)),
        _ => None,
    }
}

/// **Play and a row ask for the album's queue; Shuffle asks for it shuffled, naming no track**: the server deals the
/// first one (`docs/music-plan.md`, stage 4). Each carries the album as the queue's container.
#[test]
fn shuffle_asks_for_the_albums_queue_shuffled_from_the_track_the_server_deals() {
    let _guard = plx_base::testlock::serial();
    let mut rig = album_rig(track_list());
    let play = find(&rig.screen, &rig.cx(), "head.play").expect("Play");
    rig.focus(play);
    let asked = rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(1)));
    assert!(matches!(asked.as_slice(), [AppFx::Content(ContentReq::Play {
        play: PlayIntent::Tracks { container, shuffle: false, .. }, .. })] if *container == plx_plex::plex::QueueOf::Item(album_ref().rk)), "Play asks for the album's queue in order");
    let shuffle = find(&rig.screen, &rig.cx(), "head.shuffle").expect("Shuffle");
    rig.focus(shuffle);
    let asked = rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(2)));
    assert!(matches!(asked.as_slice(), [AppFx::Content(ContentReq::Play {
        play: PlayIntent::Tracks { container, shuffle: true, tracks, .. }, resume_ns: 0 })]
        if *container == plx_plex::plex::QueueOf::Item(album_ref().rk) && tracks.len() == 5), "Shuffle asks for it shuffled");
}

#[test]
fn play_asks_for_the_album_from_its_first_track_and_a_row_from_that_track() {
    let _guard = plx_base::testlock::serial();
    let mut rig = album_rig(track_list());
    let play = find(&rig.screen, &rig.cx(), "head.play").expect("Play");
    rig.focus(play);
    let asked = rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(1)));
    assert_eq!(asked_tracks(&asked), Some((vec!["t1", "t2", "t3", "t4", "t5"], 0)));

    let third = find(&rig.screen, &rig.cx(), "tracks.2").expect("the third track");
    rig.focus(third);
    let asked = rig.step(ScreenEvent::Activate(third));
    assert_eq!(asked_tracks(&asked), Some((vec!["t1", "t2", "t3", "t4", "t5"], 2)), "the whole album is the queue");
}

#[test]
fn a_track_with_no_file_asks_for_nothing_and_play_skips_to_the_first_that_has_one() {
    let _guard = plx_base::testlock::serial();
    let mut rig = album_rig(track_list());
    let dead = find(&rig.screen, &rig.cx(), "tracks.3").expect("the track with no file");
    rig.focus(dead);
    assert!(rig.step(ScreenEvent::Activate(dead)).is_empty());

    let mut headless = album_rig(vec![track("x1", 1, 1, ""), track("x2", 1, 2, "/p/2")]);
    let play = find(&headless.screen, &headless.cx(), "head.play").expect("Play");
    headless.focus(play);
    let asked = headless.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(1)));
    assert_eq!(asked_tracks(&asked), Some((vec!["x1", "x2"], 1)));
}

#[test]
fn rows_stand_a_row_apart_and_a_second_disc_stands_under_its_heading() {
    let _guard = plx_base::testlock::serial();
    let rig = album_rig(track_list());
    let cx = rig.cx();
    let y = |id: &str| {
        let elem = find(&rig.screen, &cx, id).expect("a row");
        Focusable::<MusicHost>::place(&rig.screen, &elem, &cx, plx_ui::screen::At::SpringTarget).expect("placed").rect.y
    };
    let row = plx_ui::table::ROW_H;
    assert_eq!(y("tracks.1") - y("tracks.0"), row);
    assert_eq!(y("tracks.2") - y("tracks.1"), row);
    // Disc 2's first track: a row, the gap under disc 1 and disc 2's heading below the last of disc 1.
    assert_eq!(y("tracks.3") - y("tracks.2"), row + plx_ui::theme::space::MD + plx_ui::table::HDR_H);
    // One disc: no heading, so the list starts a heading higher.
    let single = album_rig(vec![track("t1", 1, 1, "/p/1"), track("t2", 1, 2, "/p/2")]);
    let single_cx = single.cx();
    let first = find(&single.screen, &single_cx, "tracks.0").expect("a row");
    let single_y = Focusable::<MusicHost>::place(&single.screen, &first, &single_cx, plx_ui::screen::At::SpringTarget).expect("placed").rect.y;
    assert_eq!(y("tracks.0") - single_y, plx_ui::table::HDR_H);
}

#[test]
fn down_from_play_reaches_the_first_track_and_up_from_it_returns() {
    let _guard = plx_base::testlock::serial();
    use plx_ui::screen::{Dir, Step};
    let rig = album_rig(track_list());
    let cx = rig.cx();
    let key = |elem| FocusKey { entry: ENTRY, elem };
    let (first, second) = (find(&rig.screen, &cx, "tracks.0").unwrap(), find(&rig.screen, &cx, "tracks.1").unwrap());
    let step = |from, dir| match Focusable::<MusicHost>::neighbour(&rig.screen, key(from), dir, &cx) {
        Step::Move(k) => Some(k.elem),
        Step::Edge => None,
    };
    assert_eq!(step(first, Dir::Down), Some(second));
    assert_eq!(step(second, Dir::Up), Some(first));
    let last = find(&rig.screen, &cx, "tracks.4").unwrap();
    assert_eq!(step(last, Dir::Down), None, "the list ends");
}

#[test]
fn a_failed_read_offers_try_again_which_asks_the_store_again() {
    let _guard = plx_base::testlock::serial();
    use plx_data::stores::music::MusicCmd;
    use plx_data::stores::StoreCmd;
    let mut rig = album_rig(track_list());
    rig.store.set_status_for_test(MusicSlot::Album, MusicStatus::Failed);
    rig.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    let cx = rig.cx();
    let shown = ids(&rig.screen, &cx);
    assert_eq!(shown.iter().map(|(path, _, _)| path.as_str()).collect::<Vec<_>>(), ["status.0"], "only Try again is a stop");
    let retry = find(&rig.screen, &cx, "status.0").expect("Try again");
    let asked = rig.step(ScreenEvent::Activate(retry));
    assert!(matches!(asked.as_slice(),
        [AppFx::Store(_, StoreCmd::Music(MusicCmd::Open { slot: MusicSlot::Album, id }))] if id.rk == "931101"));
}

/// A page as it enters: opened in the store, nothing read yet.
fn loading_store(slot: MusicSlot, id: MusicRef) -> MusicStore {
    use plx_data::stores::music::MusicCmd;
    let mut store = MusicStore::default();
    store.run(MusicCmd::Open { slot, id }, &plx_plex::plex::ClientKeys::default());
    store
}

fn key(elem: u32) -> FocusKey<u32> { FocusKey { entry: ENTRY, elem } }

/// The engine seats a page when it enters and afterwards only reconciles the focus it holds: a
/// page with nothing to seat at entry has no focus when its content lands. So the artist's page
/// holds a seat on its head while the albums are read, and the landing moves it to the first
/// cover; a failed read moves it to *Try again*.
#[test]
fn an_artists_page_holds_a_seat_while_it_loads_and_the_landing_moves_it_to_the_first_cover() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut rig = Rig::new(loading_store(MusicSlot::Artist, artist_ref()), ArtistScreen::new(ENTRY, artist_ref()));
    let seat = {
        let cx = rig.cx();
        let shown = ids(&rig.screen, &cx);
        assert_eq!(shown.iter().map(|(path, _, _)| path.as_str()).collect::<Vec<_>>(), ["head.0"]);
        let mut groups = Vec::new();
        Focusable::<MusicHost>::groups(&rig.screen, &cx, &mut groups);
        assert_eq!(groups.first().map(|g| g.id), Some(plx_machine::machine::GroupId(0)), "the group a fresh mount seats");
        find(&rig.screen, &cx, "head.0").expect("the loading seat")
    };
    rig.focus(seat);
    assert!(rig.step(ScreenEvent::Activate(seat)).is_empty(), "OK on the seat asks for nothing");
    assert_eq!(Focusable::<MusicHost>::reconcile(&rig.screen, key(seat), &rig.cx()), key(seat), "still loading: it stands");

    rig.store.install_artist_for_test(artist_ref(), discography());
    rig.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    let cx = rig.cx();
    let first = find(&rig.screen, &cx, "albums.0.card.0").expect("the newest album");
    assert_eq!(Focusable::<MusicHost>::reconcile(&rig.screen, key(seat), &cx), key(first));
    assert!(find(&rig.screen, &cx, "head.0").is_none(), "the head is no stop once the shelves are there");
    drop(cx);

    let mut failed = Rig::new(loading_store(MusicSlot::Artist, artist_ref()), ArtistScreen::new(ENTRY, artist_ref()));
    failed.store.set_status_for_test(MusicSlot::Artist, MusicStatus::Failed);
    failed.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    let cx = failed.cx();
    let retry = find(&failed.screen, &cx, "status.0").expect("Try again");
    assert_eq!(Focusable::<MusicHost>::reconcile(&failed.screen, key(seat), &cx), key(retry));
}

/// The album's page has Play from the moment it enters, for the same reason: it is the seat. OK
/// on it asks for nothing until the tracks are read, and a failed read moves focus to *Try again*.
#[test]
fn an_albums_play_is_its_seat_from_entry_and_asks_for_nothing_until_the_tracks_are_read() {
    let _guard = plx_base::testlock::serial();
    let mut rig = Rig::new(loading_store(MusicSlot::Album, album_ref()), AlbumScreen::new(ENTRY, album_ref()));
    let play = {
        let cx = rig.cx();
        let shown = ids(&rig.screen, &cx);
        assert_eq!(shown.iter().map(|(path, _, subject)| (path.as_str(), subject.as_deref())).collect::<Vec<_>>(),
            [("head.play", None), ("head.shuffle", None)], "Play and Shuffle, naming no track yet");
        let mut groups = Vec::new();
        Focusable::<MusicHost>::groups(&rig.screen, &cx, &mut groups);
        assert_eq!(groups.first().map(|g| g.id), Some(plx_machine::machine::GroupId(0)), "the group a fresh mount seats");
        find(&rig.screen, &cx, "head.play").expect("Play")
    };
    rig.focus(play);
    assert!(rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(1))).is_empty(), "nothing to play yet");

    rig.store.install_album_for_test(album_ref(), "The Artist", 2004, track_list());
    rig.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 1));
    assert_eq!(Focusable::<MusicHost>::reconcile(&rig.screen, key(play), &rig.cx()), key(play), "the landing leaves the seat on Play");
    let asked = rig.step(ScreenEvent::PressCommit(plx_machine::machine::PressId(2)));
    assert_eq!(asked_tracks(&asked).map(|(_, start)| start), Some(0));

    rig.store.set_status_for_test(MusicSlot::Album, MusicStatus::Failed);
    rig.step(ScreenEvent::StoreChanged(plx_data::stores::StoreId::Music.ord(), 2));
    let cx = rig.cx();
    let retry = find(&rig.screen, &cx, "status.0").expect("Try again");
    assert_eq!(Focusable::<MusicHost>::reconcile(&rig.screen, key(play), &cx), key(retry));
}

#[test]
fn the_pages_names_are_their_route_words() {
    let artist = ArtistScreen::new(ENTRY, artist_ref());
    let album = AlbumScreen::new(ENTRY, album_ref());
    assert_eq!(Screen::<MusicHost>::name(&artist), "artist");
    assert_eq!(Screen::<MusicHost>::name(&album), "album");
    assert_eq!(Screen::<MusicHost>::name(&AlbumScreen::playlist(ENTRY, playlist_ref())), "playlist");
}

/// The frame clears one draw lays down outside its painter (`gfx::frame_clear`), read from a
/// backdrop discovery walk with a recording painter, as the Watchlist's tests read theirs. No GL
/// call is made.
fn frame_clears<S: Screen<MusicHost> + Machine<MusicHost, Ev = ScreenEvent<MusicHost>>>(rig: &mut Rig<S>) -> usize {
    let sources = std::rc::Rc::new(std::cell::RefCell::new(plx_gfx::gfx::backdrop::Sources::default()));
    let cx = Cx { views: rig.store.view(), tick: Tick { ms: rig.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
        modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
        press: PressRead { scale: 1.0, owner: rig.focus, ..Default::default() },
        focus: FocusRead { current: rig.focus, ..Default::default() }, owner: InputOwner::Entry(ENTRY) };
    {
        let _discovery = plx_ui::frame::backdrop::discover(sources.clone());
        let mut f = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        rig.screen.draw(&mut f);
    }
    let n = sources.borrow().paints.len();
    n
}

/// **Both pages lay down the app's ground themselves.** A page the dispatcher draws owns the whole
/// frame, and neither page paints a wash, so one that does not clear draws over whatever the back
/// buffer held: the simulator walk of 2026-12-09 showed every frame of a scroll left on screen
/// under the next (the settled captures never scrolled, so they never showed it).
#[test]
fn both_pages_clear_the_frame_before_they_draw() {
    assert_eq!(frame_clears(&mut artist_rig(discography())), 1, "the artist's page");
    assert_eq!(frame_clears(&mut album_rig(track_list())), 1, "the album's page");
    assert_eq!(frame_clears(&mut playlist_rig(track_list())), 1, "the playlist's page");
}

/// **A sideways move at a row's end stays in its grid.** A grid's group spans the page's width, so with
/// the kind's own rules the engine's geometric search reads every other grid as lying to the RIGHT of a
/// cover that stands left of the screen's centre, and an artist's last rows are short: the simulator walk
/// of 2026-12-09 had Right on the second kind's last cover land on the kind above. Up and Down still travel
/// between them.
#[test]
fn right_and_left_at_a_rows_end_stay_in_the_grid() {
    use plx_ui::focus::{FocusEngine, Outcome};
    use plx_ui::screen::Dir;
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut rig = artist_rig(discography());
    let (first, last, below) = {
        let cx = rig.cx();
        (find(&rig.screen, &cx, "albums.1.card.0").expect("the first single"),
            find(&rig.screen, &cx, "albums.1.card.1").expect("the last single"),
            find(&rig.screen, &cx, "albums.2.card.0").expect("the live album"))
    };
    let mut engine = FocusEngine::new();
    for (from, dir) in [(last, Dir::Right), (first, Dir::Left)] {
        rig.focus(from);
        let cx = rig.cx();
        let group = Focusable::<MusicHost>::group_of(&rig.screen, &from, &cx);
        engine.set(cx.owner, key(from), group, By::Restore);
        let moved = engine.move_dir(cx.owner, &rig.screen, &[], dir, &cx);
        assert!(matches!(moved, Outcome::Nothing), "{dir:?} from the row's end moved focus: {:?}", engine.current(cx.owner));
    }
    rig.focus(last);
    let cx = rig.cx();
    engine.set(cx.owner, key(last), Focusable::<MusicHost>::group_of(&rig.screen, &last, &cx), By::Restore);
    assert!(matches!(engine.move_dir(cx.owner, &rig.screen, &[], Dir::Down, &cx), Outcome::Moved { to, .. } if to == key(below)),
        "Down still reaches the grid below");
}

/// **Right on Play reaches Shuffle and Left goes back**, on the album's page and the playlist's. The other tests
/// reach Shuffle by its id; a simulator walk of 2026-12-18 found that no key did.
#[test]
fn right_and_left_walk_between_play_and_shuffle() {
    use plx_ui::focus::{FocusEngine, Outcome};
    use plx_ui::screen::Dir;
    let _guard = plx_base::testlock::serial();
    for rig in [album_rig(track_list()), playlist_rig(track_list())] {
        let cx = rig.cx();
        let (play, shuffle) = (find(&rig.screen, &cx, "head.play").expect("Play"), find(&rig.screen, &cx, "head.shuffle").expect("Shuffle"));
        let mut engine = FocusEngine::new();
        engine.set(cx.owner, key(play), Focusable::<MusicHost>::group_of(&rig.screen, &play, &cx), By::Restore);
        assert!(matches!(engine.move_dir(cx.owner, &rig.screen, &[], Dir::Right, &cx), Outcome::Moved { to, .. } if to == key(shuffle)), "Right");
        assert!(matches!(engine.move_dir(cx.owner, &rig.screen, &[], Dir::Right, &cx), Outcome::Nothing), "the row ends at Shuffle");
        assert!(matches!(engine.move_dir(cx.owner, &rig.screen, &[], Dir::Left, &cx), Outcome::Moved { to, .. } if to == key(play)), "Left");
    }
}

/// The text a frame of the page paints, the ink of each run above half.
fn painted<S: Machine<MusicHost, Ev = ScreenEvent<MusicHost>> + plx_ui::screen::Screen<MusicHost>>(rig: &mut Rig<S>) -> Vec<String> {
    let store = &rig.store;
    let cx = Cx { views: store.view(), tick: Tick { ms: rig.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
        modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
        press: PressRead { scale: 1.0, owner: rig.focus, ..Default::default() },
        focus: FocusRead { current: rig.focus, ..Default::default() }, owner: InputOwner::Entry(ENTRY) };
    let sources = std::rc::Rc::new(std::cell::RefCell::new(plx_ui::frame::backdrop::Sources::default()));
    sources.borrow_mut().begin(vec![]);
    let _walk = plx_ui::frame::backdrop::discover(sources.clone());
    let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::root());
    plx_ui::draw_census::capture_runs(|| rig.screen.draw(&mut frame)).into_iter()
        .filter(|run| run.ink[3] > 0.5).map(|run| run.text).collect()
}

/// **Every cover on the artist's page is named**, focused or not: its title and its year.
#[test]
fn every_cover_wears_its_title_and_year_whether_or_not_it_has_focus() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut rig = artist_rig(vec![album("a1", 1999, AlbumKind::Album), album("a2", 2005, AlbumKind::Album), album("a3", 2010, AlbumKind::Album)]);
    let said = painted(&mut rig);
    for text in ["Album a1", "1999", "Album a2", "2005", "Album a3", "2010"] {
        assert_eq!(said.iter().filter(|s| *s == text).count(), 1, "{text} in {said:?}");
    }
}

/// **A kind's covers wrap into rows**, and a move up out of the grid below enters the last row.
#[test]
fn an_artists_covers_wrap_and_up_from_the_next_grid_lands_on_the_last_row() {
    use plx_ui::focus::{FocusEngine, Outcome};
    use plx_ui::screen::Dir;
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut albums: Vec<AlbumRow> = (0..8).map(|n| album(&format!("a{n}"), 2000 + n, AlbumKind::Album)).collect();
    albums.push(album("s1", 2001, AlbumKind::SingleEp));
    let rig = artist_rig(albums);
    let cx = rig.cx();
    let at = |id: &str| {
        let elem = find(&rig.screen, &cx, id).expect("a cover");
        (elem, Focusable::<MusicHost>::place(&rig.screen, &elem, &cx, plx_ui::screen::At::SpringTarget).expect("placed").rect)
    };
    let ((_, first), (_, sixth), (seventh, wrapped), (single, below)) =
        (at("albums.0.card.0"), at("albums.0.card.5"), at("albums.0.card.6"), at("albums.1.card.0"));
    assert_eq!(first.y, sixth.y, "six across");
    assert!(wrapped.x == first.x && wrapped.y >= first.y + first.h + 80.0, "the seventh starts a row clear of the names above it");
    assert!(below.y > wrapped.y + wrapped.h + 80.0);
    let mut engine = FocusEngine::new();
    engine.set(cx.owner, key(single), Focusable::<MusicHost>::group_of(&rig.screen, &single, &cx), By::Restore);
    let moved = matches!(engine.move_dir(cx.owner, &rig.screen, &[], Dir::Up, &cx), Outcome::Moved { .. });
    assert_eq!((moved, engine.current(cx.owner)), (true, Some(key(seventh))));
}

/// **A playlist's row says the track, its album's artist, the album and the length**, under a heading each;
/// the stars are shapes, so the rating's heading is the one word its column paints.
#[test]
fn a_playlists_rows_are_columns_under_their_headings() {
    let _guard = plx_base::testlock::serial();
    let _english = plx_os::i18n::language_on_this_thread_for_test(plx_os::i18n::Preference::En);
    let row = TrackRow { rating: 9, performer: "A Guest".into(), album: "One Album".into(), artist: "One Artist".into(), ..track("p1", 1, 4, "/p/1") };
    let mut rig = playlist_rig(vec![row]);
    let said = painted(&mut rig);
    let from = said.iter().position(|s| s == "Track").expect("the headings");
    assert_eq!(said[from..], ["Track", "Album artist", "Album", "Rating", "Length", "Track p1", "One Artist", "One Album", "3:07"]);
    let said = painted(&mut album_rig(track_list()));
    assert!(!said.iter().any(|s| s == "Album artist"), "an album's page names its artist once, in its head: {said:?}");
}

/// Tick the page `frames` times, as the container does between events.
fn settle<S: Machine<MusicHost, Ev = ScreenEvent<MusicHost>>>(rig: &mut Rig<S>, frames: u32) {
    for _ in 0..frames {
        rig.ms += 16;
        rig.step(ScreenEvent::Tick(Tick { ms: rig.ms, dt_us: 16_667 }));
    }
}

/// **The page follows the focused row.** An album longer than a screen (forty tracks here; a row
/// is 60 px) is walked to its last track and back: whichever row has focus comes to rest wholly on
/// screen, inside the page's top and bottom margins. The stack's own reveal shows a focused SECTION,
/// which for a list taller than the screen pins the list's top and leaves every row past the fold
/// focused but unseen (found in the simulator walk of 2026-12-09: the mock's fourteen-track album
/// already runs past the fold; forty tracks make the list alone taller than a screen).
#[test]
fn a_long_albums_focused_row_is_brought_on_screen() {
    use plx_ui::screen::At;
    let _guard = plx_base::testlock::serial();
    let tracks: Vec<TrackRow> = (1..=40).map(|n| track(&format!("t{n}"), 1, n, "/library/parts/1/file.flac")).collect();
    let mut rig = album_rig(tracks);
    let row = |rig: &Rig<AlbumScreen>, n: usize| {
        let cx = rig.cx();
        find(&rig.screen, &cx, &format!("tracks.{n}")).unwrap_or_else(|| panic!("track row {n}"))
    };
    for n in [0usize, 20, 39, 20, 0] {
        let elem = row(&rig, n);
        rig.focus(elem);
        settle(&mut rig, 240);
        let cx = rig.cx();
        let rect = Focusable::<MusicHost>::place(&rig.screen, &elem, &cx, At::Drawn).expect("the focused row is placed").rect;
        assert!(rect.y >= plx_ui::consts::MARGIN_Y - 0.5 && rect.y + rect.h <= plx_ui::consts::SCR_H - plx_ui::consts::MARGIN_Y + 0.5,
            "track {n} rests at y {}..{}, off the screen's safe height", rect.y, rect.y + rect.h);
    }
}
