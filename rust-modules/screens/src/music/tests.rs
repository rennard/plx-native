//! Host tests for the artist's and the album's page: each mounted over a Music store with a page
//! stood ready (`MusicStore::install_*_for_test`), stepped with the events the container sends and
//! read through the same `Focusable` the focus engine reads.
//!
//! What these can see: which sections exist, what each element is called and names, what a press
//! asks for, and where a row stands. What they cannot: anything drawn (the capture job's scenes),
//! and what the application does with the request (`src/app`'s tests).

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
        thumb: String::new(), plays: 0, part: part.into(), container: "flac".into(), codec: "flac".into() }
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

#[test]
fn both_pages_answer_accessibility_ids_under_their_own_namespaces() {
    assert_eq!(artist_conforms(), ["artist", "artist"]);
    assert_eq!(album_conforms(), ["album", "album"]);
}

#[test]
fn an_artist_has_a_shelf_per_kind_it_has_newest_first_and_a_cover_names_its_album() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let rig = artist_rig(discography());
    let cx = rig.cx();
    let cards: Vec<_> = ids(&rig.screen, &cx).into_iter().filter(|(_, role, _)| *role == Role::Card).collect();
    let shown: Vec<(&str, Option<&str>)> = cards.iter().map(|(path, _, subject)| (path.as_str(), subject.as_deref())).collect();
    // Shelf 0 is the albums, 1 the singles and EPs, 2 the live albums; no compilations, so no shelf 3.
    assert_eq!(shown, [
        ("shelf.0.card.0", Some("a3")), ("shelf.0.card.1", Some("a2")), ("shelf.0.card.2", Some("a1")),
        ("shelf.1.card.0", Some("s2")), ("shelf.1.card.1", Some("s1")),
        ("shelf.2.card.0", Some("l1")),
    ]);
    assert!(ids(&rig.screen, &cx).iter().all(|(path, _, _)| !path.starts_with("section.")), "a section left unnamed");
}

#[test]
fn ok_on_a_cover_opens_that_albums_page() {
    let _guard = plx_base::testlock::serial();
    let _policy = crate::registry::captions::PolicyPin::default_setting();
    let mut rig = artist_rig(discography());
    let cover = find(&rig.screen, &rig.cx(), "shelf.1.card.0").expect("the first single");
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
        ("head.play", Some("t1")),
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
    let first = find(&rig.screen, &cx, "shelf.0.card.0").expect("the newest album");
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
            [("head.play", None)], "one stop, naming no track yet");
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
}
