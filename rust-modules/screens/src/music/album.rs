//! An album's page (`AppArg::Content(ContentArg::Album)`): the cover, the title, the artist and a
//! line of facts, Play and Shuffle, then the tracks in playing order, under a heading per disc when
//! the album has more than one. The same page is a playlist's (`ContentArg::Playlist`, [`Of`]): its
//! tracks in the playlist's own order, as the columns the Library's Tracks listing has
//! (`registry::track_columns`: track, album artist, album, rating, length) under their headings. The Music store owns the read and the order
//! (`plx_data::stores::music`, `plx_data::music::order_tracks`); this screen owns presentation.
//!
//! The track list is a list section of the page's `Stack` (`Kind::Custom` with one element per
//! track), drawn with the table's row metrics and its focus pill, as Search draws its recent
//! searches: an album's row is the track's number, its title and its length. It is not a `TableView`,
//! which `docs/music-plan.md` named for it: a `TableView` owns its own scroll and focus index,
//! and this list has to scroll with the head above it in the page's one scroll.
//!
//! **A press asks, it starts nothing.** OK on a track, on Play or on Shuffle is a
//! [`ContentReq::Play`] of a [`PlayIntent::Tracks`]: the page's tracks in playing order, the album or playlist
//! as the queue's container, and the place to start at (Shuffle's first track is the server's to
//! deal). What plays them is the application's.

use std::ffi::CString;

use plx_data::music::TrackRow;
use plx_data::stores::music::{AlbumPage, MusicRef, MusicSlot, MusicStatus};
use plx_machine::machine::{Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputEvent, InputKind,
    Key, Leave, LogicalState, Machine, Measure};
use plx_machine::present::Provenance;
use plx_ui::a11y::A11y;
use plx_ui::cards::{CardSource, Kind, SectionSpec, Stack, StackPage, TileLabel};
use plx_ui::consts::*;
use plx_ui::label::{HAlign, Label, VAlign};
use plx_ui::route_screen;
use plx_ui::screen::{AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, GroupKind, GroupSpec, HitSource,
    RenderStrategy, Screen, ScreenEvent, Seat};
use plx_ui::table::{CONTENT_X, HDR_H, ROW_H};
use plx_ui::theme;
use plx_ui::widgets::{self, Art, Button};
use plx_ui::{Env, Painter, Rect, View};

use super::{art_rect, crumb_band, status_bits, status_overlay, ART, HEAD_ART_RES, COL_X, HEADER_TOP, HEAD_H, META_DY,
    STATUS_FRAME, TEXT_W};
use crate::registry::track_columns::{self, track_length, TrackLine};
use crate::registry::{AppFx, ContentLike, ContentReq, MusicLike, PlayIntent};

/// Whose track list the page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of { Album, Playlist }

impl Of {
    fn slot(self) -> MusicSlot {
        match self { Of::Album => MusicSlot::Album, Of::Playlist => MusicSlot::Playlist }
    }
    /// The page's route word.
    fn word(self) -> &'static str {
        match self { Of::Album => crate::registry::word::ALBUM, Of::Playlist => crate::registry::word::PLAYLIST }
    }
    /// What the server's queue of `rk` is asked of.
    fn queue(self, rk: &str) -> plx_plex::plex::QueueOf {
        match self {
            Of::Album => plx_plex::plex::QueueOf::Item(rk.to_owned()),
            Of::Playlist => plx_plex::plex::QueueOf::Playlist(rk.to_owned()),
        }
    }
}

/// The page's sections, in document order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sec {
    /// The cover, the title, the artist, the facts line, Play and Shuffle: drawn by the page, the two
    /// controls its focus elements. Play is there from the moment the page enters, before the album is read: it
    /// is the page's first seat, and a page that enters with nothing to seat is left with no focus
    /// when its content lands. Until the tracks are read it is drawn disabled and OK does nothing.
    Head,
    /// The track list: one focus element per track.
    Tracks,
    /// The quiet read-outs, and *Try again* for a failed read.
    Status,
}

/// Play is the page's first seat (a fresh mount targets `GroupId(0)`).
const PLAY_GROUP: GroupId = GroupId(0);
const TRACKS_GROUP: GroupId = GroupId(1);
const STATUS_GROUP: GroupId = GroupId(2);

const PLAY_ELEM: u32 = 0;
const RETRY_ELEM: u32 = 1;
/// Shuffle, beside Play: the album's queue in a shuffled order, from the track the server deals first.
const SHUFFLE_ELEM: u32 = 2;
/// A track's element is its place in the playing order. The store publishes an album's tracks
/// once, whole and ordered, and does not re-read them while the page is open.
const FIRST_TRACK_ELEM: u32 = 0x1000;

fn track_elem(n: usize) -> u32 {
    FIRST_TRACK_ELEM + (n as u32).min(0x00ff_ffff)
}

fn track_of(elem: u32) -> Option<usize> {
    elem.checked_sub(FIRST_TRACK_ELEM).map(|n| n as usize)
}

/// The list's left edge: a row's text starts on the page's margin, under the cover's left edge.
const LIST_X: f32 = MARGIN_X - CONTENT_X;
const LIST_W: f32 = SCR_W - 2.0 * LIST_X;
/// The column a track's number is set in, right-aligned, and the air between it and the title.
const NUM_W: f32 = 56.0;
const NUM_GAP: f32 = theme::space::MD;
/// The column a track's length is set in, right-aligned at the row's content edge.
const LEN_W: f32 = 120.0;

/// Where each row of the list stands, top to bottom: a heading per disc when the album has more
/// than one, then that disc's tracks. A playlist's rows stand under its column headings.
#[derive(Default)]
struct Rows {
    /// Track `n`'s top, from the list's own top.
    tops: Vec<f32>,
    /// A disc heading's top and its disc number.
    headings: Vec<(f32, u32)>,
    /// The column headings' band is over the first row.
    columns: bool,
    height: f32,
}

impl Rows {
    fn of(album: &AlbumPage, of: Of) -> Self {
        let columns = of == Of::Playlist && !album.tracks.is_empty();
        let mut rows = Rows { tops: vec![0.0; album.tracks.len()], columns, ..Default::default() };
        let mut y = if columns { track_columns::HEAD_H } else { 0.0 };
        let headed = album.discs.len() > 1;
        for disc in &album.discs {
            if headed {
                rows.headings.push((y, disc.number));
                y += HDR_H;
            }
            for n in disc.tracks.clone() {
                if let Some(top) = rows.tops.get_mut(n) { *top = y; }
                y += ROW_H;
            }
            if headed { y += theme::space::MD; }
        }
        rows.height = y;
        rows
    }
}

/// The facts line: an album's year (a playlist has none), how many tracks it has and how long they run.
fn meta_line(album: &AlbumPage) -> CString {
    let mut parts = Vec::new();
    if album.year > 0 { parts.push(album.year.to_string()); }
    if album.status() == MusicStatus::Ready {
        parts.push(plx_os::i18n::msg::browse_count_tracks(album.tracks.len() as i64));
        if album.total_ms > 0 { parts.push(plx_ui::fmt::duration(album.total_ms)); }
    }
    CString::new(plx_ui::caption_policy::join(parts).unwrap_or_default()).unwrap_or_default()
}

/// A page with no cards: the type `StackPage::Cards` needs, never built.
pub(crate) struct NoCards;

impl<H: plx_machine::machine::Host<Elem = u32>> CardSource<H> for NoCards {
    fn len(&self) -> usize { 0 }
    fn elem(&self, _i: usize) -> u32 { PLAY_ELEM }
    fn index_of(&self, _e: &u32) -> Option<usize> { None }
    fn art(&self, _i: usize) -> Art<'_> { Art::Poster(None) }
    fn label(&self, _i: usize) -> TileLabel { TileLabel::default() }
}

/// The page's content, which the stack's sections read.
pub(crate) struct Page {
    entry: EntryId,
    of: Of,
    id: MusicRef,
    /// What the rows and the head are built from, as of one store revision. Derived, not logical
    /// state.
    synced: Option<u64>,
    rows: Rows,
    meta: CString,
    /// Each track's number and length as an album's row draws them, by place. Derived.
    numbers: Vec<CString>,
    lengths: Vec<CString>,
    /// Each disc heading's words, in `rows.headings` order. Derived.
    disc_names: Vec<CString>,
    /// The count line of an album with no tracks ("0 tracks"). Derived.
    empty: CString,
}

impl Page {
    fn album<'a, H: MusicLike>(&self, cx: &Cx<'a, H>) -> Option<&'a AlbumPage> {
        let music = H::music(cx);
        match self.of { Of::Album => music.album(), Of::Playlist => music.playlist() }.filter(|a| a.id().same_item(&self.id))
    }

    fn ready<'a, H: MusicLike>(&self, cx: &Cx<'a, H>) -> Option<&'a AlbumPage> {
        self.album(cx).filter(|a| a.status() == MusicStatus::Ready)
    }

    fn sync<H: MusicLike>(&mut self, cx: &Cx<'_, H>) {
        let revision = H::music(cx).revision();
        if self.synced == Some(revision) { return; }
        self.synced = Some(revision);
        let album = self.album(cx);
        self.meta = album.map(meta_line).unwrap_or_default();
        let ready = album.filter(|a| a.status() == MusicStatus::Ready);
        self.rows = ready.map(|a| Rows::of(a, self.of)).unwrap_or_default();
        let c = |text: String| CString::new(text).unwrap_or_default();
        let tracks: &[TrackRow] = ready.map_or(&[], |a| a.tracks.as_slice());
        self.numbers = tracks.iter().map(|t| c(if t.index > 0 { t.index.to_string() } else { String::new() })).collect();
        self.lengths = tracks.iter().map(|t| c(track_length(t.dur_ms))).collect();
        self.disc_names = self.rows.headings.iter()
            .map(|&(_, number)| c(plx_os::i18n::msg::browse_music_disc(i64::from(number)))).collect();
    }

    /// Play's rect for a head whose top edge is at `top`: on the cover's bottom line, in the title
    /// column.
    fn play_rect(measure: &dyn Measure, top: f32) -> Rect {
        let label = plx_os::i18n::msg::browse_detail_play_c();
        let w = plx_appkit::hero_layout::pill_w(measure, label, theme::size::BODY, true, None);
        let h = plx_appkit::hero_layout::CD;
        Rect::new(COL_X, top + HEADER_TOP + ART - h, w, h)
    }

    /// Shuffle's rect: after Play on the same line, the hero row's gap between them.
    fn shuffle_rect(measure: &dyn Measure, top: f32) -> Rect {
        let play = Self::play_rect(measure, top);
        let label = plx_os::i18n::msg::browse_music_shuffle_c();
        let w = plx_appkit::hero_layout::pill_w(measure, label, theme::size::BODY, true, None);
        Rect::new(play.x + play.w + plx_appkit::hero_layout::CGAP, play.y, w, play.h)
    }

    /// The head's control `n`: Play, then Shuffle.
    fn head_rect(measure: &dyn Measure, top: f32, n: usize) -> Rect {
        if n == 1 { Self::shuffle_rect(measure, top) } else { Self::play_rect(measure, top) }
    }

    /// Track `n`'s row for a list whose top edge is at `top`.
    fn row_rect(&self, n: usize, top: f32) -> Rect {
        Rect::new(LIST_X, top + self.rows.tops.get(n).copied().unwrap_or(0.0), LIST_W, ROW_H)
    }

    fn draw_header(&self, p: Painter, album: Option<&AlbumPage>, back_to: Option<&str>, focus: Option<u32>,
        measure: &dyn Measure, top: f32) {
        if let Some(back_to) = back_to {
            route_screen::draw_back_crumb(p, crumb_band(top), back_to, measure);
        }
        let thumb = album.map_or("", |a| a.thumb.as_str());
        widgets::card_named(p, art_rect(top), Art::Thumb { sid: self.id.sid.raw(), key: thumb, res: HEAD_ART_RES },
            None, theme::CARD_RING_RAD, false, 1.0, 0.0);
        let name = album.map(|a| a.title.as_str()).filter(|t| !t.is_empty()).unwrap_or(&self.id.name);
        let title = measure.fit_line(name, TEXT_W, theme::size::DISPLAY, true);
        Label::new(title.as_ptr(), theme::size::DISPLAY, theme::TEXT_PRIMARY).bold()
            .v(VAlign::CapTop).draw(p, Rect::new(COL_X, top + HEADER_TOP, TEXT_W, 0.0));
        let artist = measure.fit_line(album.map_or("", |a| a.artist.as_str()), TEXT_W, theme::size::LABEL, false);
        Label::new(artist.as_ptr(), theme::size::LABEL, theme::TEXT_PRIMARY)
            .v(VAlign::CapTop).draw(p, Rect::new(COL_X, top + HEADER_TOP + META_DY, TEXT_W, 0.0));
        // A playlist has no artist of its own: its facts stand where an album's artist does.
        let facts_dy = match self.of { Of::Album => META_DY + theme::space::XL, Of::Playlist => META_DY };
        Label::new(self.meta.as_ptr(), theme::size::LABEL, theme::TEXT_SECONDARY)
            .v(VAlign::CapTop).draw(p, Rect::new(COL_X, top + HEADER_TOP + facts_dy, TEXT_W, 0.0));
        if !album.is_some_and(|a| a.status() == MusicStatus::Failed) {
            // Enabled once there is a track with a file to play; before that it holds the seat.
            let playable = album.is_some_and(|a| a.status() == MusicStatus::Ready && a.tracks.iter().any(TrackRow::playable));
            Button::new(plx_os::i18n::msg::browse_detail_play_c().as_ptr(), theme::size::BODY, Self::play_rect(measure, top))
                .icon(plx_ui::icons::Icon::Play)
                .enabled(playable)
                .focused(focus == Some(PLAY_ELEM))
                .draw(&Env::inert(), p);
            Button::new(plx_os::i18n::msg::browse_music_shuffle_c().as_ptr(), theme::size::BODY, Self::shuffle_rect(measure, top))
                .icon(plx_ui::icons::Icon::Shuffle)
                .enabled(playable)
                .focused(focus == Some(SHUFFLE_ELEM))
                .draw(&Env::inert(), p);
        }
    }

    fn draw_tracks(&self, p: Painter, album: &AlbumPage, focus: Option<u32>, measure: &dyn Measure, top: f32) {
        for (&(y, _), name) in self.rows.headings.iter().zip(&self.disc_names) {
            if !plx_ui::on_axis(top + y, HDR_H, SCR_H, 0.0) { continue; }
            Label::new(name.as_ptr(), theme::size::CAPTION, theme::TEXT_TERTIARY)
                .draw(p, Rect::new(LIST_X + CONTENT_X, top + y, 0.0, HDR_H));
        }
        if self.rows.columns { track_columns::draw_heads(p, Rect::new(LIST_X, top, LIST_W, track_columns::HEAD_H)); }
        for (n, track) in album.tracks.iter().enumerate() {
            let rect = self.row_rect(n, top);
            if !plx_ui::on_axis(rect.y, rect.h, SCR_H, 0.0) { continue; }
            let focused = focus == Some(track_elem(n));
            if self.of == Of::Playlist {
                track_columns::draw_row(p, rect, &TrackLine::of_track(track), focused, measure);
                continue;
            }
            if focused { track_columns::draw_pill(p, rect); }
            // A track with no file is listed and cannot be played: it reads as unavailable.
            let (ink, quiet) = match (focused, track.playable()) {
                (true, _) => (theme::ACCENT_INK, theme::ACCENT_INK),
                (false, true) => (theme::TEXT_PRIMARY, theme::TEXT_SECONDARY),
                (false, false) => (theme::TEXT_TERTIARY, theme::TEXT_TERTIARY),
            };
            let x = rect.x + CONTENT_X;
            if let Some(number) = self.numbers.get(n) {
                Label::new(number.as_ptr(), theme::size::BODY, quiet).h(HAlign::Right)
                    .draw(p, Rect::new(x, rect.y, NUM_W, rect.h));
            }
            let title_x = x + NUM_W + NUM_GAP;
            let right = rect.x + rect.w - CONTENT_X;
            let title = measure.fit_line(&track.title, right - LEN_W - title_x, theme::size::BODY, false);
            Label::new(title.as_ptr(), theme::size::BODY, ink).draw(p, Rect::new(title_x, rect.y, 0.0, rect.h));
            if let Some(length) = self.lengths.get(n) {
                Label::new(length.as_ptr(), theme::size::BODY, quiet).h(HAlign::Right)
                    .draw(p, Rect::new(right - LEN_W, rect.y, LEN_W, rect.h));
            }
        }
    }
}

impl<H: ContentLike + MusicLike> StackPage<H> for Page {
    type Key = Sec;
    type Cards<'a> = NoCards;

    /// Everything `sections` reads: the store's content and the page's status.
    fn revision(&self, cx: &Cx<'_, H>) -> u64 {
        H::music(cx).revision() << 3 | status_bits(self.album(cx).map(AlbumPage::status))
    }

    /// A remembered track whose album is still being read: the list is not there yet.
    fn pending(&self, cx: &Cx<'_, H>, want: &u32) -> bool {
        *want >= FIRST_TRACK_ELEM && self.album(cx).is_none_or(|a| a.status() == MusicStatus::Loading)
    }

    fn sections(&self, cx: &Cx<'_, H>, out: &mut Vec<SectionSpec<Sec>>) {
        let album = self.album(cx);
        let ready = album.is_some_and(|a| a.status() == MusicStatus::Ready);
        // Play is a stop unless the page is a verdict with no head (unavailable) or a failed read,
        // whose one stop is *Try again*: `reconcile` moves a focus on Play there (`fallback`).
        let play = !album.is_some_and(|a| matches!(a.status(), MusicStatus::Unavailable | MusicStatus::Failed));
        out.push(SectionSpec::new(Sec::Head, Kind::Custom { height: HEAD_H, focusable: play }, PLAY_GROUP).named("head"));
        if ready {
            // The list as the store has it NOW, not as last synced: `sections` and the lengths it
            // implies are read in the event that lands the album, before the page's next sync.
            let height = album.map_or(0.0, |a| Rows::of(a, self.of).height);
            out.push(SectionSpec::new(Sec::Tracks, Kind::Custom { height: height + MARGIN_Y, focusable: true }, TRACKS_GROUP)
                .named("tracks"));
        }
        let failed = album.is_some_and(|a| a.status() == MusicStatus::Failed);
        let retry = if failed {
            status_overlay(Some(MusicStatus::Failed), c"", cx.tick.ms).action_frame_measured(cx.measure)
        } else { None };
        out.push(SectionSpec::new(Sec::Status,
            Kind::Overlay { rect: retry.unwrap_or(STATUS_FRAME), focusable: retry.is_some() }, STATUS_GROUP).ranked(1).named("status"));
    }

    fn fallback(&self, _cx: &Cx<'_, H>, out: &mut Vec<Sec>) {
        out.extend([Sec::Head, Sec::Status, Sec::Tracks]);
    }

    fn cards<'a>(&'a self, _cx: &'a Cx<'_, H>, _k: Sec) -> Option<NoCards> { None }

    fn elem_of(&self, k: Sec) -> Option<u32> {
        match k {
            Sec::Head => Some(PLAY_ELEM),
            Sec::Status => Some(RETRY_ELEM),
            Sec::Tracks => None,
        }
    }

    fn plain_len(&self, k: Sec) -> usize {
        match k {
            Sec::Tracks => self.rows.tops.len(),
            Sec::Head => 2,
            Sec::Status => 1,
        }
    }

    fn plain_elem(&self, k: Sec, n: usize) -> Option<u32> {
        match k {
            Sec::Tracks => (n < self.rows.tops.len()).then(|| track_elem(n)),
            Sec::Head if n == 1 => Some(SHUFFLE_ELEM),
            _ => if n == 0 { StackPage::<H>::elem_of(self, k) } else { None },
        }
    }

    /// The ids a test reaches the page's controls by: `head.play`, `head.shuffle`, and a track by its place
    /// (`tracks.<n>`, the section's own numbering).
    fn plain_name(&self, k: Sec, n: usize) -> Option<&'static str> {
        match (k, n) {
            (Sec::Head, 1) => Some("shuffle"),
            (Sec::Head, _) => Some("play"),
            _ => None,
        }
    }

    /// Play and a track row start a title, so each names the track its press plays. Shuffle names none: the
    /// server deals the first track.
    fn plain_a11y<'a>(&'a self, cx: &Cx<'_, H>, k: Sec, n: usize, a11y: A11y<'a>) -> A11y<'a> {
        let Some(album) = self.ready(cx) else { return a11y };
        let track = match k {
            Sec::Head if n == 1 => None,
            Sec::Head => album.tracks.iter().find(|t| t.playable()),
            Sec::Tracks => album.tracks.get(n),
            Sec::Status => None,
        };
        match track {
            Some(track) => a11y.with_subject(track.rk.clone()),
            None => a11y,
        }
    }

    fn plain_step(&self, k: Sec, at: usize, dir: Dir) -> Option<usize> {
        match (k, dir) {
            (Sec::Tracks, Dir::Up) => at.checked_sub(1),
            (Sec::Tracks, Dir::Down) => Some(at + 1).filter(|&n| n < self.rows.tops.len()),
            // Play, then Shuffle beside it
            (Sec::Head, Dir::Left) => at.checked_sub(1),
            (Sec::Head, Dir::Right) => Some(at + 1).filter(|&n| n < StackPage::<H>::plain_len(self, k)),
            _ => None,
        }
    }

    fn focus_rect(&self, cx: &Cx<'_, H>, k: Sec, section: Rect) -> Rect {
        match k {
            Sec::Head => Self::play_rect(cx.measure, section.y),
            Sec::Tracks | Sec::Status => section,
        }
    }

    fn element_rect(&self, cx: &Cx<'_, H>, k: Sec, n: usize, section: Rect) -> Rect {
        match k {
            Sec::Tracks => self.row_rect(n, section.y),
            Sec::Head => Self::head_rect(cx.measure, section.y, n),
            _ => self.focus_rect(cx, k, section),
        }
    }

    /// Focus on Play shows the whole head: the page rests at its top.
    fn reveal_margin(&self, _k: Sec) -> f32 { HEADER_TOP }

    /// The page follows the focused track: its row, and the heading over it when the row is its disc's
    /// first or the first under a playlist's column headings. A list is often taller than a screen, and the section's own block would
    /// rest the page on the list's top with the rows past the fold out of sight.
    fn reveal_band(&self, _cx: &Cx<'_, H>, k: Sec, n: usize) -> Option<(f32, f32)> {
        if k != Sec::Tracks { return None; }
        let top = *self.rows.tops.get(n)?;
        let heading = self.rows.headings.iter().map(|&(y, _)| y).chain(self.rows.columns.then_some(0.0))
            .find(|y| (y + HDR_H - top).abs() < 0.5);
        Some(heading.map_or((top, ROW_H), |y| (y, top + ROW_H - y)))
    }

    fn plain_group(&self, _cx: &Cx<'_, H>, k: Sec, id: GroupId, extent: Rect) -> GroupSpec {
        let stop = EdgeRule::Stop;
        match k {
            Sec::Tracks => GroupSpec { id, kind: GroupKind::Column, seat: Seat::Remembered, reachable: AxisMask::BOTH,
                edge: [EdgeRule::Geometric, stop, stop, stop], extent, len: self.rows.tops.len(), elem: ElemKind::Bare },
            Sec::Head => GroupSpec { id, kind: GroupKind::Row { wrap: false }, seat: Seat::First, reachable: AxisMask::BOTH,
                edge: [stop, EdgeRule::Geometric, stop, stop], extent, len: 2, elem: ElemKind::Control },
            Sec::Status => GroupSpec { id, kind: GroupKind::Free, seat: Seat::First, reachable: AxisMask::BOTH,
                edge: [stop; 4], extent, len: 1, elem: ElemKind::Bare },
        }
    }

    fn custom_draw(&self, k: Sec, f: &mut DrawFrame<'_, '_, H>, r: Rect, _scroll: f32) {
        let p = f.painter.alpha(f.page_alpha);
        let album = self.album(f.cx);
        let status = album.map(AlbumPage::status);
        let focus = f.focus.current.filter(|key| key.entry == self.entry).map(|key| key.elem);
        match k {
            Sec::Head => if status != Some(MusicStatus::Unavailable) && plx_ui::on_axis(r.y, HEAD_H, SCR_H, 0.0) {
                self.draw_header(p, album, H::back_to(f.cx).as_deref(), focus, f.measure, r.y);
            },
            Sec::Tracks => if let Some(album) = album.filter(|a| a.status() == MusicStatus::Ready) {
                self.draw_tracks(p, album, focus, f.measure, r.y);
            },
            Sec::Status => if status != Some(MusicStatus::Ready) {
                status_overlay(status, &self.empty, f.cx.tick.ms).focused(focus == Some(RETRY_ELEM))
                    .draw_measured(&Env::inert(), p, f.measure);
            },
        }
    }
}

pub struct AlbumScreen {
    page: Page,
    /// The page's layout, one scroll, groups and reconcile. Presentation, not logical state: its
    /// motion is in the canon, its content is the store's.
    stack: Stack<Sec>,
}

plx_ui::focusable_via_view!(AlbumScreen, H: [ContentLike + MusicLike], view);

impl LogicalState for AlbumScreen {
    fn write(&self, c: &mut Canon) {
        let page = &self.page;
        c.u32(page.entry.0).u32(page.of as u32).u32(u32::from(page.id.sid.raw())).str(&page.id.rk).str(&page.id.name);
        self.stack.write(c);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("{} sid={} rk={}", self.page.of.word(), self.page.id.sid.raw(), self.page.id.rk));
    }
}

impl AlbumScreen {
    pub const SHAPE: &'static str = "AlbumScreen{entry:u32,of:u32,sid:u32,rk:String,name:String,stack:Stack{scroll,target,sections}}";

    /// An album's page.
    pub fn new(entry: EntryId, id: MusicRef) -> Self { Self::over(Of::Album, entry, id) }

    /// A playlist's page.
    pub fn playlist(entry: EntryId, id: MusicRef) -> Self { Self::over(Of::Playlist, entry, id) }

    fn over(of: Of, entry: EntryId, id: MusicRef) -> Self {
        let empty = CString::new(plx_os::i18n::msg::browse_count_tracks(0)).unwrap_or_default();
        Self {
            page: Page { entry, of, id, synced: None, rows: Rows::default(), meta: CString::default(), numbers: Vec::new(),
                lengths: Vec::new(), disc_names: Vec::new(), empty },
            stack: Stack::new(entry).home_when_unfocused(true),
        }
    }

    /// The page's `Focusable`: the stack's view over the page.
    fn view<H: ContentLike + MusicLike>(&self) -> impl plx_ui::screen::Focusable<H> + '_ {
        self.stack.view(&self.page)
    }

    /// What a press on `elem` asks for: the page's tracks from that track on, or from the first
    /// track that has a file for Play. A track with no file asks for nothing.
    fn activate<H: ContentLike + MusicLike>(&self, elem: u32, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        if elem == RETRY_ELEM {
            super::open(self.page.of.slot(), &self.page.id, fx);
            return Handled::Yes;
        }
        let Some(album) = self.page.ready(cx) else { return Handled::No };
        let shuffle = elem == SHUFFLE_ELEM;
        let start = if elem == PLAY_ELEM || shuffle {
            album.tracks.iter().position(TrackRow::playable)
        } else {
            track_of(elem).filter(|&n| album.tracks.get(n).is_some_and(TrackRow::playable))
        };
        if let Some(start) = start {
            fx.push(Fx::App(AppFx::Content(ContentReq::Play {
                play: PlayIntent::Tracks { sid: self.page.id.sid, tracks: album.tracks.clone(), start,
                    container: self.page.of.queue(&self.page.id.rk), shuffle },
                resume_ns: 0,
            })));
        }
        Handled::Yes
    }
}

impl AlbumScreen {
    /// **The track a hold opens the menu on**: the focused row's track, with the server it is on, while the page
    /// is shown and the row has a file. The application reads it to open the track's menu (Play next, Add to
    /// queue: `docs/music-plan.md`, stage 8) and asks it again at the press, so a page that moved under the hold
    /// opens nothing.
    pub fn focused_track<H: MusicLike>(&self, focus: Option<FocusKey<u32>>, cx: &Cx<'_, H>)
        -> Option<(plx_plex::plex::ServerId, TrackRow)> {
        let key = focus.filter(|key| key.entry == self.page.entry)?;
        let track = self.page.ready(cx)?.tracks.get(track_of(key.elem)?)?.clone();
        track.playable().then_some((self.page.id.sid, track))
    }
}

impl<H: ContentLike + MusicLike> Machine<H> for AlbumScreen {
    type Ev = ScreenEvent<H>;
    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        // The rows are current before the stack reads the page for this event.
        self.page.sync(cx);
        self.stack.on(&self.page, ev, cx, fx);
        match ev {
            ScreenEvent::Enter(_) | ScreenEvent::Uncover => {
                super::open(self.page.of.slot(), &self.page.id, fx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::StoreChanged(ord, _) if *ord == plx_data::stores::StoreId::Music.ord() => {
                fx.invalidate(Provenance::Landing(fx.from()));
                Handled::Yes
            }
            ScreenEvent::FocusMoved { .. } => { fx.invalidate(Provenance::Input); Handled::Yes }
            ScreenEvent::Activate(elem) => self.activate(*elem, cx, fx),
            ScreenEvent::PressCommit(_) => match cx.focus.current.filter(|key| key.entry == self.page.entry) {
                Some(key) => self.activate(key.elem, cx, fx),
                None => Handled::No,
            },
            // A held OK on a track opens its menu; the application reads which track from the page.
            ScreenEvent::PressHold(_) if self.focused_track(cx.focus.current, cx).is_some() => {
                fx.push(Fx::App(AppFx::Content(ContentReq::ItemMenu)));
                Handled::Yes
            }
            ScreenEvent::Input(InputEvent { kind: InputKind::Key { key: Key::Back, edge: Edge::Down, .. }, .. }) => {
                fx.push(Fx::App(AppFx::Content(ContentReq::Back)));
                Handled::Yes
            }
            ScreenEvent::WillLeave(Leave::ForGood) => {
                super::close(self.page.of.slot(), &self.page.id, fx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike + MusicLike> Screen<H> for AlbumScreen {
    fn redraw_focused(&self, f: &mut DrawFrame<'_, '_, H>, focus: Option<FocusKey<u32>>) {
        self.stack.view(&self.page).redraw_focused(f, focus);
    }
    fn glides(&self) -> bool { true }
    fn name(&self) -> &'static str { self.page.of.word() }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_length_is_minutes_and_seconds_and_none_is_blank() {
        assert_eq!(track_length(187_000), "3:07");
        assert_eq!(track_length(59_499), "0:59");
        assert_eq!(track_length(59_500), "1:00");
        assert_eq!(track_length(3_725_000), "62:05");
        assert_eq!(track_length(0), "");
        assert_eq!(track_length(-5), "");
    }

    #[test]
    fn a_track_element_names_its_place_and_nothing_below_the_first_is_a_track() {
        assert_eq!(track_of(track_elem(0)), Some(0));
        assert_eq!(track_of(track_elem(41)), Some(41));
        assert_eq!(track_of(PLAY_ELEM), None);
        assert_eq!(track_of(RETRY_ELEM), None);
    }
}
