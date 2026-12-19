//! Music's own pages (`docs/music-plan.md`, stage 2): an artist's page ([`artist`]), and an album's
//! page, which is a playlist's too ([`album`]). They are `plx_ui::cards::Stack` pages over the Music store
//! (`plx_data::stores::music`), which holds one page of each kind at once: an album is opened from
//! its artist's page and BACK returns to an artist whose listing is still there.
//!
//! What they share is here: how a page asks the store for its item, the read-out it shows while
//! the listing is not on screen, and the header's geometry (a square picture, a title column, the
//! crumb above the title).
//!
//! No page here keeps a page memory. A page's elements are positions in a listing the store shows
//! whole or not at all and does not re-read while the page is open, so the focus the engine
//! remembers for the entry names the same card on return.

use plx_data::stores::music::{MusicCmd, MusicRef, MusicSlot, MusicStatus};
use plx_data::stores::{StoreCmd, StoreId};
use plx_machine::machine::{Effects, Fx};
use plx_ui::consts::{MARGIN_X, SCR_W};
use plx_ui::route_screen::{CRUMB_BAND, CRUMB_RISE};
use plx_ui::widgets::{StatusKind, StatusOverlay};
use plx_ui::{theme, Rect};

use crate::registry::{AppFx, AppLike};

pub mod album;
pub mod artist;
#[cfg(test)]
pub(crate) mod tests;

/// The header's top: the page's content edge, as the Collection page's.
pub(crate) const HEADER_TOP: f32 = MARGIN_X;
/// The item's picture: a square, because a cover is one and an artist's picture is cropped to one.
pub(crate) const ART: f32 = 250.0;
/// What a cover on an artist's page is asked for at: the tile's ([`crate::registry::tile_facts::COVER_RES`]).
pub(crate) const ART_RES: (std::os::raw::c_int, std::os::raw::c_int) = crate::registry::tile_facts::COVER_RES;
/// What the head's one picture is asked for at: twice the [`ART`] it is drawn at, one texture on the page, so it is
/// drawn from four times the pixels it shows.
pub(crate) const HEAD_ART_RES: (std::os::raw::c_int, std::os::raw::c_int) = (2 * ART as std::os::raw::c_int, 2 * ART as std::os::raw::c_int);
/// The title column, one XL gap past the picture, to the page's right margin.
pub(crate) const COL_X: f32 = MARGIN_X + ART + theme::space::XL;
pub(crate) const TEXT_W: f32 = SCR_W - MARGIN_X - COL_X;
/// The meta line's cap top below the title's: the Collection header's own step.
pub(crate) const META_DY: f32 = 65.0;
/// The head block's height in the page's flow: the top margin, the picture and the air under it.
pub(crate) const HEAD_H: f32 = HEADER_TOP + ART + theme::space::XL;
/// Where the quiet read-outs stand: the region under the head.
pub(crate) const STATUS_FRAME: Rect = Rect { x: MARGIN_X, y: HEAD_H, w: SCR_W - 2.0 * MARGIN_X, h: 475.0 };

/// The picture's rect and the crumb's band for a head whose top edge is at `top` on screen.
pub(crate) fn art_rect(top: f32) -> Rect {
    Rect::new(MARGIN_X, top + HEADER_TOP, ART, ART)
}

pub(crate) fn crumb_band(top: f32) -> Rect {
    Rect::new(COL_X, top + HEADER_TOP - CRUMB_RISE, TEXT_W, CRUMB_BAND)
}

/// Ask the store to open `id` in `slot`. A page already open on that item is left as it is, and
/// one that failed asks again at once (`MusicCmd::Open`), so this is also Retry.
pub(crate) fn open<H: AppLike>(slot: MusicSlot, id: &MusicRef, fx: &mut Effects<'_, H>) {
    fx.push(Fx::App(AppFx::Store(StoreId::Music, StoreCmd::Music(MusicCmd::Open { slot, id: id.clone() }))));
}

/// Tell the store the page for `id` is gone for good.
pub(crate) fn close<H: AppLike>(slot: MusicSlot, id: &MusicRef, fx: &mut Effects<'_, H>) {
    fx.push(Fx::App(AppFx::Store(StoreId::Music, StoreCmd::Music(MusicCmd::Close { slot, id: id.clone() }))));
}

/// A status as a small number, for a page's `StackPage::revision`.
pub(crate) fn status_bits(status: Option<MusicStatus>) -> u64 {
    match status {
        None => 0,
        Some(MusicStatus::Loading) => 1,
        Some(MusicStatus::Ready) => 2,
        Some(MusicStatus::Empty) => 3,
        Some(MusicStatus::Unavailable) => 4,
        Some(MusicStatus::Failed) => 5,
    }
}

/// The page's read-out for every status but Ready, the Collection page's set: Loading and Empty are
/// quiet answers in the listing's region; an item the server refuses or does not hold is the
/// page-filling verdict, with BACK the way out; a failed read is the shared "can't reach" read-out
/// with *Try again*. `empty` is the count line of a listing with nothing in it ("0 albums").
pub(crate) fn status_overlay<'a>(status: Option<MusicStatus>, empty: &'a core::ffi::CStr, tick: u32) -> StatusOverlay<'a> {
    use plx_os::i18n::msg;
    match status.unwrap_or(MusicStatus::Loading) {
        // placeholder-exempt: builds the value only; counted where drawn (StatusOverlay::draw_geometry, Working)
        MusicStatus::Loading => StatusOverlay::new(STATUS_FRAME, msg::browse_library_loading_c(), StatusKind::Working).phase(tick),
        MusicStatus::Empty => StatusOverlay::new(STATUS_FRAME, empty, StatusKind::Empty),
        MusicStatus::Unavailable => StatusOverlay::new(Rect::FULL, msg::browse_music_unavailable_c(), StatusKind::Failed)
            .page(plx_ui::icons::Icon::ServerBadgeMinus),
        MusicStatus::Failed => StatusOverlay::new(Rect::FULL, msg::browse_home_failed_c(), StatusKind::Failed)
            .page(plx_ui::icons::Icon::ServerBadgeMinus)
            .action(msg::browse_action_retry_c())
            .glyph_ceiling(HEAD_H),
        MusicStatus::Ready => StatusOverlay::new(STATUS_FRAME, c"", StatusKind::Empty),
    }
}
