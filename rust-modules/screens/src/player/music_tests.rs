//! **The player's music mode** (`player/music.rs`), graded through `PlayerScreen::step` the way the dispatcher drives
//! it, over a session holding a track's request: the HUD it draws from, the transport that stays up, BACK, and the
//! Previous/Next pair the album gives it.
use super::*;
use crate::player::overlay_tests::{derive_state, TestHost};
use plx_machine::machine::{Cx, Edge, Effects, Fx, Handled, InputEvent, InputKind, InputOwner, MachineId, Source, Tick};
use plx_media::player::PlaybackState;
use plx_ui::consts::WCODE_BACK;
use plx_ui::fixture::FixtureMeasure;

const ENTRY: EntryId = EntryId(11);
const INST: InstanceId = InstanceId(5);

fn album(sid: plx_plex::plex::ServerId) -> plx_media::route::TrackQueue {
    plx_media::route::TrackQueue::new(["21", "22", "23"].iter().map(|rk| plx_plex::plex::QueueRow {
        sid, rk: (*rk).into(), kind: "track".into(), title: format!("Track {rk}"),
        show_title: "Artist".into(), parent_title: "Album".into(), dur_ms: 240_000, thumb: "/art/album".into(),
        part: format!("/library/parts/{rk}/1/file.flac"), acodec: "flac".into(),
        ..Default::default() }).collect())
}

/// A session playing track `rk` of a three-track album, and a page holding the classic HUD and the music one.
fn music(rk: &str) -> (plx_media::route::PlaybackSession, PlayerScreen) {
    let sid = plx_plex::plex::ServerId::from_raw(0);
    let mut ps = plx_media::route::PlaybackSession::IDLE;
    plx_media::route::mark_track_for_test(&mut ps, album(sid), sid, rk);
    derive_state(&mut ps, PlaybackState::Playing);
    let page = PlayerScreen::new(ENTRY, plx_appkit::player_hud::loaded::classic_for_test())
        .with_music_hud(plx_appkit::player_hud::loaded::music_for_test());
    (ps, page)
}

fn cx_over(ps: &plx_media::route::PlaybackSession, ms: u32) -> Cx<'_, TestHost> {
    Cx {
        views: ps,
        tick: Tick { ms, dt_us: 16_000 },
        measure: &FixtureMeasure,
        focus: Default::default(),
        press: Default::default(),
        modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
        owner: InputOwner::Entry(ENTRY),
    }
}

fn run(ps: &plx_media::route::PlaybackSession, page: &mut PlayerScreen, ms: u32, ev: ScreenEvent<TestHost>) -> (Handled, Vec<PlayerReq>) {
    crate::player::overlay_tests::publish_presentation_fixture(crate::player::overlay_tests::presentation_fixture(ps));
    let mut out = Vec::new();
    let mut present = plx_machine::present::Present::new();
    let handled = page.step(&ev, &cx_over(ps, ms), &mut Effects::new(&mut out, MachineId::Instance(INST), &mut present));
    let reqs = out.into_iter().filter_map(|e| match e.fx { Fx::App(AppFx::Player(req)) => Some(req), _ => None }).collect();
    (handled, reqs)
}

fn back(ps: &plx_media::route::PlaybackSession, page: &mut PlayerScreen, ms: u32) -> (Handled, Vec<PlayerReq>) {
    let ev = ScreenEvent::<TestHost>::Input(InputEvent {
        kind: InputKind::Key { key: plx_machine::machine::Key::Other, sym: 0, wcode: WCODE_BACK, edge: Edge::Down, at_edge: false },
        at: Tick { ms, dt_us: 0 },
        source: Source::Sdl,
    });
    run(ps, page, ms, ev)
}

fn tick(ps: &plx_media::route::PlaybackSession, page: &mut PlayerScreen, ms: u32) {
    run(ps, page, ms, ScreenEvent::Tick(Tick { ms, dt_us: 16_000 }));
}

/// A track draws from the music HUD whatever the viewer chose, and anything else from the viewer's; a new compile of
/// the viewer's HUD changes what a film draws and never what a track does.
#[test]
fn a_track_draws_from_the_music_hud_and_a_film_from_the_viewers() {
    let _g = plx_base::testlock::serial();
    let (ps, mut page) = music("22");
    tick(&ps, &mut page, 0);
    assert!(std::sync::Arc::ptr_eq(&page.compiled, &page.music_hud), "a track is drawn with builtin:music");
    let viewer = plx_appkit::player_hud::loaded::classic_for_test();
    run(&ps, &mut page, 16, ScreenEvent::App(AppMsg::PlayerCompiled(std::sync::Arc::clone(&viewer))));
    assert!(std::sync::Arc::ptr_eq(&page.compiled, &page.music_hud), "the viewer's new HUD does not reach a track");
    let film = plx_media::route::PlaybackSession::IDLE;
    tick(&film, &mut page, 32);
    assert!(std::sync::Arc::ptr_eq(&page.compiled, &viewer), "a film is drawn with the viewer's HUD");
}

/// A page mounted with no music HUD (a controlled run before its first player frame) draws a track with the
/// viewer's: there is always a compile to draw from.
#[test]
fn a_page_with_no_music_hud_draws_a_track_with_the_viewers() {
    let _g = plx_base::testlock::serial();
    let (ps, _) = music("22");
    let viewer = plx_appkit::player_hud::loaded::classic_for_test();
    let mut page = PlayerScreen::new(ENTRY, std::sync::Arc::clone(&viewer));
    tick(&ps, &mut page, 0);
    assert!(std::sync::Arc::ptr_eq(&page.compiled, &viewer));
}

/// The transport stays up for a track long past the linger, and a hide-first BACK would hide nothing: the first BACK
/// leaves.
#[test]
fn a_tracks_transport_stays_up_and_one_back_leaves() {
    let _g = plx_base::testlock::serial();
    let (ps, mut page) = music("22");
    tick(&ps, &mut page, 0);
    let later = 60_000;
    tick(&ps, &mut page, later);
    assert!(page.hud_up(&ps, later), "no picture to uncover: the transport stays up");
    let (handled, reqs) = back(&ps, &mut page, later + 16);
    assert_eq!(handled, Handled::Yes);
    assert!(matches!(reqs.as_slice(), [PlayerReq::Minimise]), "one BACK leaves a track, asking to keep it playing: {reqs:?}");
}

/// The album is the queue: Previous and Next are offered by the neighbours a track has, exactly as an episode's are.
#[test]
fn previous_and_next_follow_the_albums_tracks() {
    let _g = plx_base::testlock::serial();
    for (rk, previous, next) in [("21", false, true), ("22", true, true), ("23", true, false)] {
        let (ps, _) = music(rk);
        let controls = player_hud::Controls::now(&ps);
        assert_eq!((controls.previous, controls.next), (previous, next), "track {rk}");
    }
}

/// What the page asked the picture source for: the path, the size, and whether a blurred copy was asked with it.
static ASKED: std::sync::Mutex<Vec<(String, i32, i32, bool)>> = std::sync::Mutex::new(Vec::new());
struct ArtSpy;
impl plx_ui::tex::Source for ArtSpy {
    fn probe(&self, _: u16, path: &str, w: i32, h: i32, _: bool, spec: Option<plx_ui::art_fit::Derive>)
        -> Option<plx_machine::machine::PosterKey> {
        ASKED.lock().unwrap().push((path.to_owned(), w, h, spec.is_some()));
        None
    }
    fn warm(&self, _: u16, _: &str, _: i32, _: i32, _: bool, _: Option<plx_ui::art_fit::Derive>) -> plx_ui::tex::Warm {
        plx_ui::tex::Warm::Known
    }
    fn logo(&self, _: u16, _: &str) -> Option<plx_machine::machine::PosterKey> { None }
    fn logo_warm(&self, _: u16, _: &str) -> plx_ui::tex::Warm { plx_ui::tex::Warm::Known }
    fn unresident(&self, _: plx_machine::machine::PosterKey, _: bool) {}
    fn idle(&self) -> bool { true }
}

/// **The player shows the album's cover, and not only its blur**: the picture itself is asked for at the size it is
/// drawn, square and centred, on the screen and clear of the music HUD's scrim and controls.
#[test]
fn a_track_shows_its_cover_over_the_blurred_ground() {
    let _g = plx_base::testlock::serial();
    let (ps, mut page) = music("22");
    tick(&ps, &mut page, 0);
    plx_ui::tex::install(&ArtSpy);
    plx_ui::tex::reset_for_test(usize::MAX);
    ASKED.lock().unwrap().clear();
    let cx = cx_over(&ps, 16);
    let f = DrawFrame::new(&cx, plx_ui::Painter::recording());
    let cards = plx_ui::draw_census::capture_fits(|| page.draw_music_art(&ps, &f));
    let cover = super::music::COVER;
    let asked = ASKED.lock().unwrap().clone();
    assert!(asked.iter().any(|(path, _, _, copy)| path == "/art/album" && *copy), "the blurred ground: {asked:?}");
    assert_eq!(cards.len(), 1, "one card, the cover");
    page.busy = player_hud::Busy::Readout(plx_ui::widgets::StatusKind::Working, c"Loading");
    let cards = plx_ui::draw_census::capture_fits(|| page.draw_music_art(&ps, &f));
    assert!(cards.is_empty(), "the loading read-out stands where the cover does, so the cover waits");
    let row = plx_media::route::playing_track(&ps).expect("a track plays");
    let art = super::music::cover_art(row);
    let sharp = plx_ui::widgets::card_art_request(&art).expect("the cover has a picture");
    assert_eq!((sharp.path, sharp.w, sharp.h, sharp.derive), ("/art/album", (cover.w * 1.5) as i32, (cover.h * 1.5) as i32, None),
        "the picture itself, at one and a half times the size it is drawn");
    assert_eq!((cover.w, cover.x + cover.w * 0.5), (cover.h, 960.0), "square, in the middle");
    assert!(cover.y >= 54.0 && cover.y + cover.h <= 1080.0 - 470.0, "between the safe margin and the HUD's scrim");
}
