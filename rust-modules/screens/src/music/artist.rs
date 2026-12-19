//! An artist's page (`AppArg::Content(ContentArg::Artist)`): the artist's picture, name and a
//! line of facts, then one grid of square covers per kind of album (albums, singles and EPs, live
//! albums, compilations), each newest first under its heading, every cover over its title and year. The Music store owns the read and the grouping
//! (`plx_data::stores::music`, `plx_data::music::group_albums`); this screen owns presentation.
//!
//! OK on a cover opens that album's page. A cover has no hold menu: every row the item menu builds
//! is worded for video (`docs/music-plan.md`, "What the card kinds changed").

use std::ffi::CString;

use plx_data::music::{AlbumGroup, AlbumKind, AlbumRow};
use plx_data::stores::music::{ArtistPage, MusicRef, MusicSlot, MusicStatus};
use plx_machine::machine::{Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, Host, InputEvent,
    InputKind, Key, Leave, LogicalState, Machine, Measure};
use plx_machine::present::Provenance;
use plx_ui::cards::{CardEvent, CardSource, GridSpec, Kind, RowStyle, SectionSpec, Stack, StackEvent, StackPage, TileLabel, Under};
use plx_ui::consts::*;
use plx_ui::label::{Label, VAlign};
use plx_ui::route_screen;
use plx_ui::screen::{AxisMask, DrawFrame, EdgeRule, ElemKind, FocusSource, GroupKind, GroupSpec, HitSource,
    RenderStrategy, Screen, ScreenEvent, Seat};
use plx_ui::theme;
use plx_ui::widgets::{self, Art};
use plx_ui::{Env, Painter, Rect};

use super::{art_rect, crumb_band, status_bits, status_overlay, ART_RES, HEAD_ART_RES, COL_X, HEADER_TOP, HEAD_H, META_DY,
    STATUS_FRAME, TEXT_W};
use crate::registry::{AppFx, ContentArg, ContentLike, ContentReq, MusicLike};

#[cfg(test)]
pub(crate) mod cards_harness; // Tier 2 card conformance (cards_conformance_tests.rs)

/// The kinds of album in the order the page lists their grids, which is `AlbumKind`'s own.
const KINDS: [AlbumKind; 4] = [AlbumKind::Album, AlbumKind::SingleEp, AlbumKind::Live, AlbumKind::Compilation];

fn kind_ix(kind: AlbumKind) -> usize {
    match kind {
        AlbumKind::Album => 0,
        AlbumKind::SingleEp => 1,
        AlbumKind::Live => 2,
        AlbumKind::Compilation => 3,
    }
}

/// A grid's heading.
fn kind_title(ix: usize) -> &'static std::ffi::CStr {
    use plx_os::i18n::msg;
    match KINDS[ix] {
        AlbumKind::Album => msg::browse_kind_albums_c(),
        AlbumKind::SingleEp => msg::browse_music_singles_eps_c(),
        AlbumKind::Live => msg::browse_music_live_c(),
        AlbumKind::Compilation => msg::browse_music_compilations_c(),
    }
}

/// The page's sections, in document order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sec {
    /// The artist's picture, name and facts line, drawn by the page. It is the page's one focus
    /// element while the albums are still being read ([`SEAT_ELEM`]) and none once they are.
    Head,
    /// The heading over a kind's grid. Not a stop.
    Heading(usize),
    /// The grid of one kind of album, by its place in [`KINDS`].
    Albums(usize),
    /// The quiet read-outs, and *Try again* for a failed read.
    Status,
}

/// The head's group is `GroupId(0)`, the group a fresh mount seats: the page enters before its
/// albums are read, when no grid exists, and a page that enters with nothing to seat is left with
/// no focus at all when the grids land (the engine reconciles the focus it holds and seats none
/// it does not). So the head holds the seat while the listing is read, and the landing moves it:
/// the head stops being an element, and `reconcile` falls back to the first cover (`fallback`), or
/// to *Try again* for a read that failed.
const HEAD_GROUP: GroupId = GroupId(0);
/// A grid's group is its kind's place, so a remembered cover keeps its group whichever grids
/// are present.
const GRID_GROUP: [GroupId; 4] = [GroupId(1), GroupId(2), GroupId(3), GroupId(4)];
const STATUS_GROUP: GroupId = GroupId(9);
/// The headings hold no element.
const HEADING_GROUP: GroupId = GroupId(10);

/// The head as a focus element: the seat a loading page holds. It draws no focus and OK on it does
/// nothing.
const SEAT_ELEM: u32 = 0;
const RETRY_ELEM: u32 = 1;
/// A cover's element is its grid and its place in it: `FIRST_CARD_ELEM + (kind << 16) + index`.
/// The store publishes an artist's albums once, whole and in a fixed order, and does not re-read
/// them while the page is open, so a place names one album for the page's life.
const FIRST_CARD_ELEM: u32 = 0x1000;
const KIND_SPAN: u32 = 0x1_0000;

fn card_elem(kind: usize, index: usize) -> u32 {
    FIRST_CARD_ELEM + kind as u32 * KIND_SPAN + (index as u32).min(KIND_SPAN - 1)
}

/// The kind and place a cover's element names.
fn card_of(elem: u32) -> Option<(usize, usize)> {
    let at = elem.checked_sub(FIRST_CARD_ELEM)?;
    let kind = (at / KIND_SPAN) as usize;
    (kind < KINDS.len()).then_some((kind, (at % KIND_SPAN) as usize))
}

/// A heading's band, down to its covers' top edge: a shelf's own.
const HEADING_H: f32 = TITLE_DY + CARD_DY;
/// Six covers across the page, each over its title and its year whether or not it has focus.
const GRID_COLS: usize = 6;
const GRID_STYLE: RowStyle = RowStyle {
    gap: (SCR_W - 2.0 * MARGIN_X - GRID_COLS as f32 * RowStyle::SQUARE.w) / (GRID_COLS - 1) as f32,
    ..RowStyle::SQUARE
};
/// The stack places each grid and drives its scroll, so the spec's own top and edge are never read.
const GRID: GridSpec = GridSpec::new(0.0, 0.0).columns(GRID_COLS, GRID_STYLE, MARGIN_X).under(Under::Names);

/// A cover's two lines: the album's title over its year. The block every tile that is not a
/// poster wears (`captions::still_block`): a cover does not carry its title the way a poster does,
/// so it is shown whatever the Under posters setting says.
pub(crate) fn album_label(album: &AlbumRow) -> TileLabel {
    let year = if album.year > 0 { album.year.to_string() } else { String::new() };
    crate::registry::captions::still_block(&album.title, &year)
}

/// One grid's covers (`CardSource`): the albums of one kind, as the store grouped them.
pub(crate) struct Albums<'a> {
    sid: plx_plex::plex::ServerId,
    kind: usize,
    group: &'a AlbumGroup,
}

impl<H: Host<Elem = u32>> CardSource<H> for Albums<'_> {
    fn len(&self) -> usize { self.group.albums.len() }
    fn elem(&self, i: usize) -> u32 { card_elem(self.kind, i) }
    fn index_of(&self, e: &u32) -> Option<usize> {
        card_of(*e).filter(|&(kind, i)| kind == self.kind && i < self.group.albums.len()).map(|(_, i)| i)
    }
    fn art(&self, i: usize) -> Art<'_> {
        Art::Thumb { sid: self.sid.raw(), key: self.group.albums.get(i).map_or("", |a| a.thumb.as_str()), res: ART_RES }
    }
    fn label(&self, i: usize) -> TileLabel {
        self.group.albums.get(i).map(album_label).unwrap_or_default()
    }
    /// The album's ratingKey: OK on the cover opens that album's page, so a press by id names it.
    fn subject(&self, i: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.group.albums.get(i).map(|a| std::borrow::Cow::Borrowed(a.rk.as_str()))
    }
}

/// The artist's facts line: how many albums the page lists, then every genre the server names for
/// the artist. The draw fits it to the title column, so a long run of genres ends in an ellipsis
/// rather than at a count.
fn meta_line(artist: &ArtistPage) -> String {
    let mut parts = Vec::new();
    if artist.status() == MusicStatus::Ready {
        parts.push(plx_os::i18n::msg::browse_count_albums(artist.album_count() as i64));
    }
    parts.extend(artist.genres.iter().cloned());
    plx_ui::caption_policy::join(parts).unwrap_or_default()
}

/// The page's content, which the stack's sections read.
pub(crate) struct Page {
    entry: EntryId,
    id: MusicRef,
    /// The facts line and the store revision it was built at. Derived, not logical state.
    meta: (Option<u64>, String),
    /// The count line of an artist with no albums ("0 albums"). Derived.
    empty: CString,
}

impl Page {
    fn artist<'a, H: MusicLike>(&self, cx: &Cx<'a, H>) -> Option<&'a ArtistPage> {
        H::music(cx).artist().filter(|a| a.id().same_item(&self.id))
    }

    fn ready<'a, H: MusicLike>(&self, cx: &Cx<'a, H>) -> Option<&'a ArtistPage> {
        self.artist(cx).filter(|a| a.status() == MusicStatus::Ready)
    }

    fn group<'a, H: MusicLike>(&self, cx: &Cx<'a, H>, kind: usize) -> Option<&'a AlbumGroup> {
        self.ready(cx)?.groups.iter().find(|g| kind_ix(g.kind) == kind)
    }

    fn album<'a, H: MusicLike>(&self, cx: &Cx<'a, H>, elem: u32) -> Option<&'a AlbumRow> {
        let (kind, index) = card_of(elem)?;
        self.group(cx, kind)?.albums.get(index)
    }

    fn sync<H: MusicLike>(&mut self, cx: &Cx<'_, H>) {
        let revision = H::music(cx).revision();
        if self.meta.0 == Some(revision) { return; }
        self.meta = (Some(revision), self.artist(cx).map(meta_line).unwrap_or_default());
    }

    fn draw_header(&self, p: Painter, artist: Option<&ArtistPage>, back_to: Option<&str>, measure: &dyn Measure, top: f32) {
        if let Some(back_to) = back_to {
            route_screen::draw_back_crumb(p, crumb_band(top), back_to, measure);
        }
        let thumb = artist.map_or("", |a| a.thumb.as_str());
        widgets::card_named(p, art_rect(top), Art::Thumb { sid: self.id.sid.raw(), key: thumb, res: HEAD_ART_RES },
            None, theme::CARD_RING_RAD, false, 1.0, 0.0);
        let name = artist.map(|a| a.title.as_str()).filter(|t| !t.is_empty()).unwrap_or(&self.id.name);
        let title = measure.fit_line(name, TEXT_W, theme::size::DISPLAY, true);
        Label::new(title.as_ptr(), theme::size::DISPLAY, theme::TEXT_PRIMARY).bold()
            .v(VAlign::CapTop).draw(p, Rect::new(COL_X, top + HEADER_TOP, TEXT_W, 0.0));
        let meta = measure.fit_line(&self.meta.1, TEXT_W, theme::size::LABEL, false);
        Label::new(meta.as_ptr(), theme::size::LABEL, theme::TEXT_SECONDARY)
            .v(VAlign::CapTop).draw(p, Rect::new(COL_X, top + HEADER_TOP + META_DY, TEXT_W, 0.0));
    }
}

impl<H: ContentLike + MusicLike> StackPage<H> for Page {
    type Key = Sec;
    type Cards<'a> = Albums<'a>;

    /// Everything `sections` reads: the store's content and the page's status.
    fn revision(&self, cx: &Cx<'_, H>) -> u64 {
        H::music(cx).revision() << 3 | status_bits(self.artist(cx).map(ArtistPage::status))
    }

    /// A remembered cover whose artist is still being read: the grids are not there yet.
    fn pending(&self, cx: &Cx<'_, H>, want: &u32) -> bool {
        card_of(*want).is_some() && self.artist(cx).is_none_or(|a| a.status() == MusicStatus::Loading)
    }

    fn sections(&self, cx: &Cx<'_, H>, out: &mut Vec<SectionSpec<Sec>>) {
        let artist = self.artist(cx);
        // Named for what they are (the accessibility ids: `albums.<kind>.card.<i>`, `status.0`): a
        // grid's position moves with the kinds the artist has, its kind does not.
        let loading = artist.is_none_or(|a| a.status() == MusicStatus::Loading);
        out.push(SectionSpec::new(Sec::Head, Kind::Custom { height: HEAD_H, focusable: loading }, HEAD_GROUP).named("head"));
        if let Some(artist) = artist.filter(|a| a.status() == MusicStatus::Ready) {
            for group in &artist.groups {
                let kind = kind_ix(group.kind);
                out.push(SectionSpec::new(Sec::Heading(kind), Kind::Custom { height: HEADING_H, focusable: false }, HEADING_GROUP)
                    .named_at("heading", kind));
                // A sideways move stops at a row's end: the covers of another grid are above or below.
                out.push(SectionSpec::new(Sec::Albums(kind), Kind::Grid { spec: GRID }, GRID_GROUP[kind])
                    .edges([EdgeRule::Geometric, EdgeRule::Geometric, EdgeRule::Stop, EdgeRule::Stop])
                    .named_at("albums", kind));
            }
        }
        let failed = artist.is_some_and(|a| a.status() == MusicStatus::Failed);
        let retry = if failed {
            status_overlay(Some(MusicStatus::Failed), c"", cx.tick.ms).action_frame_measured(cx.measure)
        } else { None };
        out.push(SectionSpec::new(Sec::Status,
            Kind::Overlay { rect: retry.unwrap_or(STATUS_FRAME), focusable: retry.is_some() }, STATUS_GROUP).ranked(1).named("status"));
    }

    fn fallback(&self, _cx: &Cx<'_, H>, out: &mut Vec<Sec>) {
        out.extend((0..KINDS.len()).map(Sec::Albums));
        out.extend([Sec::Status, Sec::Head]);
    }

    fn cards<'a>(&'a self, cx: &'a Cx<'_, H>, k: Sec) -> Option<Albums<'a>> {
        match k {
            Sec::Albums(kind) => self.group(cx, kind).map(|group| Albums { sid: self.id.sid, kind, group }),
            Sec::Head | Sec::Heading(_) | Sec::Status => None,
        }
    }

    fn elem_of(&self, k: Sec) -> Option<u32> {
        match k {
            Sec::Head => Some(SEAT_ELEM),
            Sec::Status => Some(RETRY_ELEM),
            Sec::Heading(_) | Sec::Albums(_) => None,
        }
    }

    /// The loading seat stands on the picture.
    fn focus_rect(&self, _cx: &Cx<'_, H>, k: Sec, section: Rect) -> Rect {
        match k {
            Sec::Head => art_rect(section.y),
            Sec::Heading(_) | Sec::Albums(_) | Sec::Status => section,
        }
    }

    /// A cover has no hold menu (the module doc).
    fn card_has_menu(&self, _cx: &Cx<'_, H>, _k: Sec, _elem: &u32) -> bool { false }

    /// The page follows the focused row of covers: its tiles and the names under them, with the heading over
    /// a grid's first row.
    fn reveal_band(&self, _cx: &Cx<'_, H>, k: Sec, n: usize) -> Option<(f32, f32)> {
        if !matches!(k, Sec::Albums(_)) { return None; }
        let (row, air) = ((n / GRID_COLS) as f32, Under::Names.row_gap());
        let top = row * (GRID_STYLE.h + air);
        let over = if row == 0.0 { HEADING_H } else { 0.0 };
        Some((top - over, over + GRID_STYLE.h + air))
    }

    fn plain_group(&self, _cx: &Cx<'_, H>, _k: Sec, id: GroupId, extent: Rect) -> GroupSpec {
        GroupSpec { id, kind: GroupKind::Free, seat: Seat::First, reachable: AxisMask::BOTH, edge: [EdgeRule::Stop; 4],
            extent, len: 1, elem: ElemKind::Bare }
    }

    fn custom_draw(&self, k: Sec, f: &mut DrawFrame<'_, '_, H>, r: Rect, _scroll: f32) {
        let p = f.painter.alpha(f.page_alpha);
        let artist = self.artist(f.cx);
        let status = artist.map(ArtistPage::status);
        match k {
            Sec::Head => if status != Some(MusicStatus::Unavailable) && plx_ui::on_axis(r.y, HEAD_H, SCR_H, 0.0) {
                self.draw_header(p, artist, H::back_to(f.cx).as_deref(), f.measure, r.y);
            },
            Sec::Status => if status != Some(MusicStatus::Ready) {
                let focused = f.focus.current.is_some_and(|key| key.entry == self.entry && key.elem == RETRY_ELEM);
                status_overlay(status, &self.empty, f.cx.tick.ms).focused(focused).draw_measured(&Env::inert(), p, f.measure);
            },
            Sec::Heading(kind) => if plx_ui::on_axis(r.y, HEADING_H, SCR_H, 0.0) {
                plx_ui::cards::draw_heading_c(p.translate(0.0, r.y), kind_title(kind), c"", c"", MARGIN_X, 0.0, 1.0, f.measure);
            },
            Sec::Albums(_) => {}
        }
    }
}

pub struct ArtistScreen {
    page: Page,
    /// The page's layout, one scroll, groups, reconcile and the grids. Presentation, not logical
    /// state: its motion is in the canon, its content is the store's.
    stack: Stack<Sec>,
}

plx_ui::focusable_via_view!(ArtistScreen, H: [ContentLike + MusicLike], view);

impl LogicalState for ArtistScreen {
    fn write(&self, c: &mut Canon) {
        let page = &self.page;
        c.u32(page.entry.0).u32(u32::from(page.id.sid.raw())).str(&page.id.rk).str(&page.id.name);
        self.stack.write(c);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("artist sid={} rk={}", self.page.id.sid.raw(), self.page.id.rk));
    }
}

impl ArtistScreen {
    pub const SHAPE: &'static str = "ArtistScreen{entry:u32,sid:u32,rk:String,name:String,stack:Stack{scroll,target,sections}}";

    pub fn new(entry: EntryId, id: MusicRef) -> Self {
        let empty = CString::new(plx_os::i18n::msg::browse_count_albums(0)).unwrap_or_default();
        Self {
            page: Page { entry, id, meta: (None, String::new()), empty },
            stack: Stack::new(entry).home_when_unfocused(true),
        }
    }

    /// The page's `Focusable`: the stack's view over the page.
    fn view<H: ContentLike + MusicLike>(&self) -> impl plx_ui::screen::Focusable<H> + '_ {
        self.stack.view(&self.page)
    }
}

impl<H: ContentLike + MusicLike> Machine<H> for ArtistScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        // The facts line is current before the stack reads the page for this event.
        self.page.sync(cx);
        let card = match self.stack.on(&self.page, ev, cx, fx) {
            Some(StackEvent::Card(_, card)) => Some(card),
            _ => None,
        };
        match ev {
            ScreenEvent::Enter(_) | ScreenEvent::Uncover => {
                super::open(MusicSlot::Artist, &self.page.id, fx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) if *ord == plx_data::stores::StoreId::Music.ord() => {
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            ScreenEvent::FocusMoved { .. } => { fx.invalidate(Provenance::Input); Handled::Yes }
            ScreenEvent::Activate(elem) if *elem == RETRY_ELEM => {
                super::open(MusicSlot::Artist, &self.page.id, fx);
                Handled::Yes
            }
            ScreenEvent::PressCommit(_) => {
                if let Some(CardEvent::Activate(elem)) = card {
                    if let Some(album) = self.page.album(cx, elem) {
                        fx.push(Fx::App(AppFx::Content(ContentReq::Push(ContentArg::Album(
                            MusicRef::new(self.page.id.sid, &album.rk, &album.title))))));
                    }
                }
                Handled::Yes
            }
            ScreenEvent::Input(InputEvent { kind: InputKind::Key { key: Key::Back, edge: Edge::Down, .. }, .. }) => {
                fx.push(Fx::App(AppFx::Content(ContentReq::Back)));
                Handled::Yes
            }
            ScreenEvent::WillLeave(Leave::ForGood) => {
                super::close(MusicSlot::Artist, &self.page.id, fx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike + MusicLike> Screen<H> for ArtistScreen {
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<FocusKey<u32>>) {
        self.stack.view(&self.page).redraw_focused(f, focus);
    }
    fn glides(&self) -> bool { true }
    fn name(&self) -> &'static str { crate::registry::word::ARTIST }
    fn state(&self) -> &dyn LogicalState { self }
    fn crumb(&self, cx: &Cx<'_, H>) -> Option<std::borrow::Cow<'_, str>> {
        H::back_to(cx).map(|name| std::borrow::Cow::Owned(name.into_owned()))
    }
    fn prepare(&mut self, _budget: &mut plx_ui::frame::Budget, _cx: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        // The app's ground first, as every page the dispatcher draws lays it: the page owns the
        // whole frame and paints no wash of its own, so without this clear a scroll draws over the
        // frames before it.
        plx_gfx::gfx::frame_clear(theme::CLEAR_RGB.0, theme::CLEAR_RGB.1, theme::CLEAR_RGB.2);
        self.stack.view(&self.page).paint(f);
    }
    fn render(&self) -> RenderStrategy { RenderStrategy::Page }
    fn focus_source(&self) -> FocusSource { FocusSource::Engine }
    fn hit_source(&self) -> HitSource { HitSource::Engine }
    fn as_any(&self) -> Option<&dyn std::any::Any> { Some(self) }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> { Some(self) }
}
