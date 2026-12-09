//! The Tier 2 card-conformance harness for the artist's page (`cards_conformance_tests.rs`). A
//! child module of `artist` so it reads the private geometry the screen's own tests read.
//!
//! The page is mounted over `n` albums and three singles, so it has two shelves of covers. One
//! case is answered `Unsupported`, for what the page is: a landing that reorders, inserts or
//! removes a cover cannot happen (the store publishes an artist's albums once, whole, and does not
//! re-read them while the page is open, which is why a cover's element is its place). The page
//! keeps no memory of its own (`music/mod.rs`): the engine's remembered focus names the same place
//! on return, which `memory_roundtrip` drives as the container does, and the case passes on that.
use super::*;
use crate::music::tests::MusicHost;
use plx_data::stores::music::MusicStore;
use plx_machine::machine::{FocusKey, FocusRead, InputOwner, PressRead, Tick};
use plx_ui::cards::conformance::{CardHarness, Landing, Nb};
use plx_ui::fixture::FixtureMeasure;
use plx_ui::screen::{At, By, Dir, Focusable, Placed, Step};

const ENTRY: EntryId = EntryId(9);
/// The singles under the albums: a second shelf, so the walk crosses one.
const SINGLES: usize = 3;

fn artist() -> MusicRef { MusicRef::new(plx_plex::plex::ServerId::UNSET, "930001", "The Artist") }

/// Album `i` of `kind`. Each is a year older than the one before, so the store's newest-first
/// order is the order they are made in.
fn row(prefix: &str, i: usize, kind: AlbumKind) -> AlbumRow {
    let rk = format!("{prefix}{i}");
    AlbumRow { title: format!("Album {rk}"), year: 2020 - i as i32, thumb: format!("/library/metadata/{rk}/thumb/1"),
        rk, artist_rk: "930001".into(), artist: "The Artist".into(), kind, tracks: 10, played: 0, added_at: 0 }
}

pub(crate) struct Harness {
    store: MusicStore,
    screen: ArtistScreen,
    focus: Option<FocusKey<u32>>,
    press: f32,
    ms: u32,
    n: usize,
}

pub(crate) fn mount(n: usize) -> Box<dyn CardHarness> { Box::new(Harness::new(n)) }

impl Harness {
    fn new(n: usize) -> Self {
        let mut store = MusicStore::default();
        store.install_artist_for_test(artist(), (0..n).map(|i| row("a", i, AlbumKind::Album))
            .chain((0..SINGLES).map(|i| row("s", i, AlbumKind::SingleEp))).collect());
        let mut h = Self { store, screen: ArtistScreen::new(ENTRY, artist()), focus: None, press: 1.0, ms: 0, n };
        // the stack lays its sections out on the first event it sees
        h.step(ScreenEvent::Tick(Tick { ms: 0, dt_us: 16_667 }));
        h
    }

    fn cx(&self) -> Cx<'_, MusicHost> {
        Cx { views: self.store.view(), tick: Tick { ms: self.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
            modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
            press: PressRead { scale: self.press, owner: self.focus, ..Default::default() },
            focus: FocusRead { current: self.focus, ..Default::default() },
            owner: InputOwner::Entry(ENTRY) }
    }

    /// Step one event; true when the step reported page motion.
    fn step(&mut self, ev: ScreenEvent<MusicHost>) -> bool {
        let mut present = plx_machine::present::Present::new();
        let mut out = Vec::new();
        let (_, moving) = plx_machine::motion::report::scoped_motion(|| {
            let cx = Cx { views: self.store.view(), tick: Tick { ms: self.ms, dt_us: 16_667 }, measure: &FixtureMeasure,
                modal: Default::default(), page_image: Default::default(), hold_hint: Default::default(),
                press: PressRead { scale: self.press, owner: self.focus, ..Default::default() },
                focus: FocusRead { current: self.focus, ..Default::default() }, owner: InputOwner::Entry(ENTRY) };
            let mut fx = Effects::new(&mut out,
                plx_machine::machine::MachineId::Instance(plx_machine::machine::InstanceId(9)), &mut present);
            Machine::<MusicHost>::step(&mut self.screen, &ev, &cx, &mut fx);
        });
        moving || present.page_moving()
    }

    fn key(&self, elem: u32) -> FocusKey<u32> { FocusKey { entry: ENTRY, elem } }
}

impl CardHarness for Harness {
    fn cards(&self) -> Vec<u32> {
        let cx = self.cx();
        (0..KINDS.len()).flat_map(|kind| {
            let len = self.screen.page.group(&cx, kind).map_or(0, |g| g.albums.len());
            (0..len).map(move |i| card_elem(kind, i))
        }).collect()
    }
    fn focused(&self) -> Option<u32> { self.focus.map(|k| k.elem) }
    fn focus(&mut self, elem: u32, by: By) {
        let from = self.focus;
        self.focus = Some(self.key(elem));
        self.step(ScreenEvent::FocusMoved { from, to: self.key(elem), by });
    }
    fn tick(&mut self, frames: u32) -> bool {
        let mut moved = false;
        for _ in 0..frames {
            self.ms += 16;
            moved |= self.step(ScreenEvent::Tick(Tick { ms: self.ms, dt_us: 16_667 }));
        }
        moved
    }
    fn cover(&mut self) { self.step(ScreenEvent::Cover); }
    fn uncover(&mut self) { self.step(ScreenEvent::Uncover); }
    fn set_press(&mut self, scale: f32) { self.press = scale; }
    fn neighbour(&self, elem: u32, dir: Dir) -> Nb {
        match Focusable::<MusicHost>::neighbour(&self.screen, self.key(elem), dir, &self.cx()) {
            Step::Move(k) => Nb::To(k.elem),
            Step::Edge => Nb::Edge,
        }
    }
    fn place(&self, elem: u32, at: At) -> Option<Placed> {
        Focusable::<MusicHost>::place(&self.screen, &elem, &self.cx(), at)
    }
    /// The rect the page registers as the stop of `elem` (the shelf's draw registers the rect it
    /// paints), at the live press.
    fn drawn_rect(&self, elem: u32, _press: f32) -> Option<Rect> {
        card_of(elem)?;
        let cx = self.cx();
        let mut frame = DrawFrame::new(&cx, plx_ui::Painter::root());
        self.screen.stack.view(&self.screen.page).record_stops(&mut frame);
        frame.stops().iter().find(|s| s.key.elem == elem).map(|s| s.rect)
    }
    fn scale(&self, elem: u32) -> Option<f32> {
        card_of(elem)?;
        self.screen.stack.view(&self.screen.page).scale_of(&self.cx(), &elem)
    }
    fn focus_scale(&self) -> f32 { SHELF_STYLE.focus_scale }
    fn canon(&self) -> u64 { LogicalState::hash(&self.screen) }
    fn identity(&self, elem: u32) -> String {
        self.screen.page.album(&self.cx(), elem).map(|a| a.rk.clone()).unwrap_or_default()
    }
    fn scroll(&self) -> Option<f32> { Some(self.screen.stack.scroll()) }
    fn landing(&mut self, _: Landing) -> Result<(), &'static str> {
        Err("an artist's albums are published once, whole, and not re-read while the page is open")
    }
    /// What the container does on a return to this page: a fresh instance over the same listing,
    /// the (empty) memory restored, and the engine's remembered focus reconciled and handed back.
    fn memory_roundtrip(&mut self) -> Result<Box<dyn CardHarness>, &'static str> {
        let mem = Screen::<MusicHost>::memory_at(&self.screen, self.focus);
        let mut fresh = Harness::new(self.n);
        fresh.step(ScreenEvent::RestoreMemory(mem));
        let want = self.focus.ok_or("nothing focused")?;
        let now = Focusable::<MusicHost>::reconcile(&fresh.screen, want, &fresh.cx());
        fresh.focus(now.elem, By::Restore);
        Ok(Box::new(fresh))
    }
}
