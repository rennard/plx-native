//! The Now Playing sheet (`AppArg::NowPlaying`, `docs/music.md`): the track the app's music engine
//! holds, and its transport rows.
//!
//! It is a host of the shared [`plx_ui::menu::Menu`], like *Also available*
//! (`screens::alt_sources`): the table, the focus travel, the entrance and the drawing are the
//! menu's. This file owns the row model and what a pick means.
//!
//! - **It reads one thing**, the Metadata store's `music()` ([`MusicNow`]), which the app's engine
//!   publishes whenever what it holds changes. A store change rebuilds the rows in place; a store
//!   with no track dismisses the sheet, because there is nothing left to show.
//! - **A pick is a request**, [`ContentReq::Music`], and the app's engine performs it. The sheet
//!   never assumes the outcome: the Pause row turns into Resume when the store says the track is
//!   paused, not when the row is pressed.
//! - **Pause, Next and Previous leave the sheet up**; Stop and BACK close it. Music plays on behind
//!   a closed sheet, and pressing the playing track again brings it back.
//!
//! The first row is the track itself (its title and length). It is a row, so it has an id and can
//! take focus, and picking it does nothing.
//!
//! **Not measured on a television or in the simulator.** No page control opens it, so it hangs
//! from a centred line of its own ([`centred_anchor`]) and where that puts it has not been seen.

use std::borrow::Cow;
use std::convert::Infallible;

use crate::registry::{AppFx, AppLike, ContentReq, MusicCmd, PageMemory};
use plx_data::metadata::MusicNow;
use plx_machine::machine::{
    Canon, Cx, Effects, EntryId, FocusKey, Fx, GroupId, Handled, LogicalState, Machine, NavOp,
};
use plx_ui::a11y::{A11y, A11yPath};
use plx_ui::form::{Form, FormSection, RowKey, RowKind};
use plx_ui::menu::{no_pages, Class, Event, Host, Menu, Out, Page};
use plx_ui::screen::{
    At, Dir, FocusSource, Focusable, GroupSpec, HitSource, Placed, RenderStrategy, Screen,
    ScreenEvent, Step,
};
use plx_ui::table::Row;

/// The sheet's rows, in table order. The discriminant is the row's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowId {
    Track,
    Toggle,
    Next,
    Previous,
    Stop,
}

/// What picking a row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The track row: there to be read.
    None,
    Cmd(MusicCmd),
}

/// The form for `now`: the track, then its four transport rows.
pub fn form_for(now: &MusicNow) -> Form<RowId, Action, Infallible> {
    use plx_os::i18n::msg;
    let key = |id: RowId| RowKey(id as u32);
    let mut track = Row::new(now.title.clone()).server_label();
    if now.dur_ms > 0 {
        track = track.value(plx_ui::fmt::duration(now.dur_ms));
    }
    // The toggle is worded from what the store says the track is doing, never from the last press.
    let toggle = if now.paused {
        Row::new(msg::browse_detail_resume())
    } else {
        Row::new(msg::browse_music_pause())
    };
    let section = FormSection::new(msg::browse_music_now_playing())
        .item_keyed(RowId::Track, key(RowId::Track), RowKind::Choice, Action::None, track)
        .item_keyed(RowId::Toggle, key(RowId::Toggle), RowKind::Choice, Action::Cmd(MusicCmd::Toggle), toggle)
        .item_keyed(
            RowId::Next,
            key(RowId::Next),
            RowKind::Choice,
            Action::Cmd(MusicCmd::Next),
            Row::new(msg::browse_music_next()),
        )
        .item_keyed(
            RowId::Previous,
            key(RowId::Previous),
            RowKind::Choice,
            Action::Cmd(MusicCmd::Previous),
            Row::new(msg::browse_music_previous()),
        )
        .item_keyed(
            RowId::Stop,
            key(RowId::Stop),
            RowKind::Choice,
            Action::Cmd(MusicCmd::Stop),
            Row::new(msg::browse_music_stop()),
        );
    Form::new().section(section)
}

/// Where the sheet hangs. No page control opens it, so there is no drawn rect to hang it from: it
/// hangs under a line a menu's least width wide, centred across the screen and three tenths of the
/// way down it, which puts a five-row sheet about the middle.
fn centred_anchor() -> [u32; 4] {
    use plx_ui::consts::{SCR_H, SCR_W};
    let width = plx_ui::table::MENU_MIN_W;
    [(SCR_W - width) * 0.5, SCR_H * 0.3, width, 0.0].map(f32::to_bits)
}

type NowMenu = Menu<Infallible, RowId, Action>;

pub struct NowPlayingScreen {
    entry: EntryId,
    /// The track the rows were last built from. `None` once the store holds none.
    now: Option<MusicNow>,
    menu: NowMenu,
}

impl NowPlayingScreen {
    pub fn new(entry: EntryId, now: Option<&MusicNow>) -> Self {
        let menu = Menu::new(Host::Sheet { anchor: centred_anchor() }, Class::Action, crate::registry::BAND);
        let mut screen = Self { entry, now: now.cloned(), menu };
        if let Some(now) = screen.now.clone() {
            // Focus opens on the row a viewer is most likely to want, not on the title.
            let mut build = |page: Option<Infallible>| {
                page.is_none().then(|| Page::root(form_for(&now)).initial(Some(RowId::Toggle)))
            };
            screen.menu.step(Event::ReplaceRoot { slide: None }, &mut build);
        }
        screen
    }

    /// Take the store's track. True when the rows changed; `self.now` is `None` afterwards when
    /// the store holds no track, which is the caller's cue to dismiss.
    fn refresh(&mut self, live: Option<&MusicNow>) -> bool {
        if self.now.as_ref() == live {
            return false;
        }
        self.now = live.cloned();
        if let Some(now) = self.now.clone() {
            let mut build = |page: Option<Infallible>| page.is_none().then(|| Page::root(form_for(&now)));
            self.menu.step(Event::Refresh { keep: None }, &mut build);
        }
        true
    }

    fn dismiss<H: AppLike>(&self, fx: &mut Effects<'_, H>) {
        fx.push(Fx::Nav(NavOp::Dismiss(self.entry)));
    }

    fn run<H: AppLike>(&mut self, out: Out<Action>, fx: &mut Effects<'_, H>) {
        match out {
            Out::Stay | Out::Moved | Out::Edge | Out::Picked(Action::None) => {}
            Out::Dismiss => self.dismiss(fx),
            Out::Picked(Action::Cmd(cmd)) => {
                fx.push(Fx::App(AppFx::Content(ContentReq::Music(cmd))));
                if cmd == MusicCmd::Stop {
                    self.dismiss(fx);
                }
            }
        }
    }
}

impl<H: AppLike<Memory = PageMemory> + crate::registry::MetadataLike> Machine<H> for NowPlayingScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        match ev {
            ScreenEvent::Mount | ScreenEvent::Enter(_) => {
                self.refresh(H::metadata(cx).music());
                if self.now.is_none() {
                    self.dismiss(fx);
                }
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) => {
                if *ord == plx_data::stores::StoreId::Metadata.ord() && self.refresh(H::metadata(cx).music()) {
                    if self.now.is_none() {
                        self.dismiss(fx);
                    } else {
                        fx.invalidate(plx_machine::present::Provenance::Landing(fx.from()));
                    }
                }
                Handled::Yes
            }
            _ => match self.menu.on_screen(ev, cx, self.entry, fx, &mut no_pages) {
                Some(glued) => {
                    self.run(glued.out, fx);
                    glued.handled
                }
                None => Handled::No,
            },
        }
    }
}

impl plx_ui::menu::HasMenu for NowPlayingScreen {
    type Page = Infallible;
    type Row = RowId;
    type Act = Action;
    fn menu(&self) -> &Menu<Infallible, RowId, Action> {
        &self.menu
    }
    fn menu_entry(&self) -> EntryId {
        self.entry
    }
}

impl<H: AppLike<Memory = PageMemory>> Focusable<H> for NowPlayingScreen {
    fn groups(&self, cx: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        self.menu.groups(GroupId(0), cx.measure, out);
    }
    fn group_of(&self, elem: &u32, _cx: &Cx<'_, H>) -> Option<GroupId> {
        self.menu.group_of(elem, GroupId(0))
    }
    fn neighbour(&self, key: FocusKey<u32>, dir: Dir, _cx: &Cx<'_, H>) -> Step<u32> {
        self.menu.neighbour(self.entry, key, dir)
    }
    fn place(&self, elem: &u32, cx: &Cx<'_, H>, _at: At) -> Option<Placed> {
        self.menu.place(elem, cx.measure)
    }
    fn reconcile(&self, want: FocusKey<u32>, _cx: &Cx<'_, H>) -> FocusKey<u32> {
        self.menu.reconcile(self.entry, want, GroupId(0))
    }
    fn seat(&self, _g: GroupId, _from: Placed, _cx: &Cx<'_, H>) -> FocusKey<u32> {
        self.menu.seat(self.entry)
    }

    fn a11y(&self, elem: &u32, _cx: &Cx<'_, H>) -> Option<A11y<'_>> {
        let form = self.menu.form();
        let slot = form.index_of_key(RowKey(*elem))?;
        plx_ui::geom::table_a11y(&form.table, Some(form), slot)
    }
    fn a11y_elems(&self, g: GroupId, _cx: &Cx<'_, H>, out: &mut Vec<u32>) {
        if g == GroupId(0) {
            let form = self.menu.form();
            out.extend(
                plx_ui::geom::table_elems(&form.table, Some(form))
                    .filter_map(|i| form.key_at(i))
                    .map(|k| k.0),
            );
        }
    }
    fn a11y_find(&self, path: &A11yPath, _cx: &Cx<'_, H>) -> Option<u32> {
        let form = self.menu.form();
        let slot = plx_ui::geom::table_a11y_find(&form.table, Some(form), path)?;
        form.key_at(slot).map(|k| k.0)
    }
}

impl LogicalState for NowPlayingScreen {
    fn write(&self, c: &mut Canon) {
        c.option(self.now.as_ref(), |c, now| {
            c.str(&now.title).bool(now.paused).u32(now.at).u32(now.of).u64(now.dur_ms.max(0) as u64);
        });
        let table = &self.menu.form().table;
        c.u32(table.sel as u32);
        table.write_motion(c);
    }
    fn probe(&self, out: &mut String) {
        out.push_str("now_playing");
    }
}

impl<H: AppLike<Memory = PageMemory> + crate::registry::MetadataLike> Screen<H> for NowPlayingScreen {
    fn name(&self) -> &'static str {
        "now_playing"
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _cx: &Cx<'_, H>) -> Option<Cow<'_, str>> {
        None
    }
    plx_ui::menu_screen_methods!(H, "dt.now_playing");
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn focus_source(&self) -> FocusSource {
        FocusSource::Engine
    }
    fn hit_source(&self) -> HitSource {
        HitSource::Engine
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::registry::AppMsg;
    use plx_machine::machine::{
        Chrome, FocusRead, Host as MachineHost, InputOwner, PressRead, ScreenId, Tick,
    };
    use plx_ui::screen::ScreenArg;

    #[derive(Clone)]
    struct FixtureArg;
    impl LogicalState for FixtureArg {
        fn write(&self, _: &mut Canon) {}
        fn probe(&self, _: &mut String) {}
    }
    impl ScreenArg for FixtureArg {
        fn chrome(&self) -> Chrome {
            Chrome::None
        }
        fn id(&self) -> ScreenId {
            ScreenId(1)
        }
        fn title(&self) -> Option<&str> {
            None
        }
        fn same_instance(&self, _: &Self) -> bool {
            true
        }
    }
    /// A host whose store holds nothing: the tests hand the sheet its track directly, so nothing
    /// here needs a process-wide fixture.
    struct HostFixture;
    impl crate::registry::MetadataLike for HostFixture {
        fn metadata<'a>(_cx: &Cx<'a, Self>) -> plx_data::metadata::MetadataView<'a> {
            // Never stepped, and read by no test below: an empty store that outlives the call.
            Box::leak(Box::new(plx_data::stores::metadata::MetadataStore::default())).view()
        }
    }
    impl MachineHost for HostFixture {
        type Arg = FixtureArg;
        type Fx = AppFx;
        type Msg = AppMsg;
        type Elem = u32;
        type Views<'a> = ();
        type Init = FixtureArg;
        type Memory = PageMemory;
    }

    fn fixture_cx() -> Cx<'static, HostFixture> {
        Cx {
            views: (),
            tick: Tick::default(),
            measure: &plx_ui::fixture::FixtureMeasure,
            focus: FocusRead::default(),
            press: PressRead::default(),
            modal: Default::default(),
            page_image: Default::default(),
            hold_hint: Default::default(),
            owner: InputOwner::Entry(EntryId(5)),
        }
    }

    fn track(paused: bool) -> MusicNow {
        MusicNow { title: "So What".to_owned(), paused, at: 1, of: 5, dur_ms: 562_000 }
    }

    fn sheet(paused: bool) -> NowPlayingScreen {
        NowPlayingScreen::new(EntryId(5), Some(&track(paused)))
    }

    fn actions(screen: &NowPlayingScreen) -> Vec<Action> {
        let form = screen.menu.form();
        (0..5u32)
            .filter_map(|key| form.index_of_key(RowKey(key)))
            .filter_map(|slot| form.binding_at(slot).map(|binding| binding.action))
            .collect()
    }

    /// The Now Playing sheet over a playing track, run through the id conformance
    /// (`AppArg::NowPlaying`; the coverage table calls this).
    pub(crate) fn now_playing_conforms() -> plx_ui::a11y::Namespaces {
        vec![plx_ui::a11y::conform::<HostFixture, _>(&sheet(false), &fixture_cx())]
    }

    #[test]
    fn the_sheet_conforms() {
        now_playing_conforms();
    }

    /// **Every string this app owns fits the sheet in every shipped language**, playing and
    /// paused (the two labels the toggle row can wear). The track's title is the server's text
    /// and is marked so (`server_label`), so it is not judged.
    #[test]
    fn every_app_owned_run_fits_the_sheet_in_every_language() {
        use plx_os::i18n::{language_on_this_thread_for_test, SHIPPED};
        use plx_ui::form::FormTable;
        let mut out = Vec::new();
        for language in SHIPPED {
            let _guard = language_on_this_thread_for_test(language);
            for paused in [false, true] {
                let mut form_table =
                    FormTable::<RowId, Action, Infallible>::with_class(crate::registry::BAND, Class::Action);
                form_table.set(form_for(&track(paused)), None);
                let table = &form_table.table;
                let what = format!("{} paused={paused}", language.tag());
                out.extend(table.app_fit_failures(plx_ui::table::MENU_MAX_W, &what));
                out.extend(table.app_fit_failures_hugged(&what));
            }
        }
        plx_ui::table::assert_no_fit_failures(&out);
    }

    #[test]
    fn the_rows_are_the_track_then_the_four_transport_requests() {
        assert_eq!(
            actions(&sheet(false)),
            [
                Action::None,
                Action::Cmd(MusicCmd::Toggle),
                Action::Cmd(MusicCmd::Next),
                Action::Cmd(MusicCmd::Previous),
                Action::Cmd(MusicCmd::Stop),
            ]
        );
    }

    #[test]
    fn a_changed_track_rebuilds_the_rows_and_an_unchanged_one_does_not() {
        let mut screen = sheet(false);
        assert!(!screen.refresh(Some(&track(false))), "the same track is no change");
        assert!(screen.refresh(Some(&track(true))), "a pause is a change");
        assert_eq!(screen.now, Some(track(true)));
        assert_eq!(actions(&screen).len(), 5, "the rebuilt sheet keeps its five rows");
    }

    #[test]
    fn a_store_with_no_track_leaves_the_sheet_nothing_to_show() {
        let mut screen = sheet(false);
        assert!(screen.refresh(None));
        assert_eq!(screen.now, None, "which is the cue to dismiss");
        assert!(!screen.refresh(None), "and it is not reported twice");
    }
}
