//! **The mini-player bar** (`docs/music-plan.md`, stage 8): the track that plays on after its player page was left,
//! as a bar along the bottom of every page. A composition of `plx_ui` components over plain values the application
//! fills ([`MiniPlayer`]); it reads no session and owns no state. The application decides when it shows, what a key
//! or a click on it does, and when it has focus (`app::music_bar`).
//!
//! The bar: the cover, the title over the artist, the transport state (a pause mark while paused, a play mark
//! while playing), on the panel ground, a progress line along its foot.
//! Focused, it wears the card's focus ring (`Painter::rect`'s `focus`), the one ring every card wears.
//! Not yet looked at on the set.

use plx_ui::label::HAlign;
use plx_ui::text_view::TextView;
use plx_ui::theme;
use plx_ui::widgets::{self, Art};
use plx_ui::{Painter, Rect};

/// The bar's size and place: centred, its foot on the safe frame's bottom margin.
pub const BAR_W: f32 = 960.0;
pub const BAR_H: f32 = 104.0;
const BAR_BOTTOM: f32 = 48.0;
const BAR_RADIUS: f32 = 20.0;
/// The cover's side, inset by the bar's padding.
const PAD: f32 = 16.0;
const COVER: f32 = BAR_H - 2.0 * PAD;
/// The progress line along the foot.
const LINE_H: f32 = 4.0;
/// The transport mark's box.
const MARK: f32 = 36.0;
/// The size a cover is asked for: twice its own, one picture on screen.
pub const COVER_RES: (std::os::raw::c_int, std::os::raw::c_int) = ((2.0 * COVER) as _, (2.0 * COVER) as _);

/// What the bar shows, filled by the application from the playing track.
pub struct MiniPlayer<'a> {
    /// The server the cover is on (`ServerId::raw`), and its path; an empty path draws the cover's absence.
    pub sid: u16,
    pub thumb: &'a str,
    pub title: &'a str,
    /// Who it is by (the performer, else the album's artist).
    pub artist: &'a str,
    /// 0..1, how far through the track.
    pub progress: f32,
    pub paused: bool,
    pub focused: bool,
}

/// The bar's rect.
pub fn rect() -> Rect {
    Rect::new((plx_ui::consts::SCR_W - BAR_W) * 0.5, plx_ui::consts::SCR_H - BAR_BOTTOM - BAR_H, BAR_W, BAR_H)
}

/// Draw the bar.
pub fn draw(p: Painter, bar: &MiniPlayer<'_>) {
    let frame = rect();
    p.rect(frame, BAR_RADIUS, theme::PANEL_TOP, theme::PANEL_BOT, if bar.focused { 1.0 } else { 0.0 });
    let cover = Rect::new(frame.x + PAD, frame.y + PAD, COVER, COVER);
    if bar.thumb.is_empty() {
        widgets::absent_card(p, cover, theme::STILL_RADIUS);
    } else {
        widgets::card_named(p, cover, Art::Thumb { sid: bar.sid, key: bar.thumb, res: COVER_RES }, None,
            theme::STILL_RADIUS, false, 1.0, 0.0);
    }
    let mark_x = frame.x + frame.w - PAD - MARK;
    let text_x = cover.x + cover.w + PAD;
    let text_w = (mark_x - PAD - text_x).max(0.0);
    // Server text, one line each: it ends in an ellipsis where it does not fit.
    let half = COVER * 0.5;
    for (text, size, ink, top) in [(bar.title, theme::size::BODY, theme::TEXT_PRIMARY, cover.y),
        (bar.artist, theme::size::CAPTION, theme::TEXT_SECONDARY, cover.y + half)]
    {
        let view = TextView::new(text, size, ink).h(HAlign::Start).max_lines(1);
        let y = top + ((half - view.line_h()) * 0.5).max(0.0);
        view.draw(p, Rect::new(text_x, y, text_w, half));
    }
    let mark = if bar.paused { plx_ui::icons::Icon::Pause } else { plx_ui::icons::Icon::Play };
    plx_ui::icons::draw(p, mark, Rect::new(mark_x, frame.y + (frame.h - MARK) * 0.5, MARK, MARK), theme::TEXT_PRIMARY);
    let line = Rect::new(frame.x + BAR_RADIUS, frame.y + frame.h - PAD * 0.5 - LINE_H, frame.w - 2.0 * BAR_RADIUS, LINE_H);
    p.rect(line, LINE_H * 0.5, theme::CONTROL_IDLE_FILL_UNKEYED, theme::CONTROL_IDLE_FILL_UNKEYED, 0.0);
    let done = line.w * bar.progress.clamp(0.0, 1.0);
    if done > 0.5 {
        p.rect(Rect::new(line.x, line.y, done, line.h), LINE_H * 0.5, theme::TEXT_PRIMARY, theme::TEXT_PRIMARY, 0.0);
    }
}

/// Is the screen point `(x, y)` on the bar (a pointer click opens the player)?
pub fn hit(x: f32, y: f32) -> bool {
    let r = rect();
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar stands inside the safe frame, at the foot of the screen, and a click on it is its own.
    #[test]
    fn the_bar_stands_in_the_safe_frame_at_the_foot_and_owns_its_clicks() {
        let r = rect();
        assert!(r.y + r.h <= plx_ui::consts::SCR_H - 40.0, "clear of the bottom overscan");
        assert!(r.x >= 96.0 && r.x + r.w <= plx_ui::consts::SCR_W - 96.0, "clear of the side margins");
        assert!(hit(r.x + 1.0, r.y + 1.0) && !hit(r.x - 1.0, r.y) && !hit(r.x, r.y - 1.0));
    }
}
