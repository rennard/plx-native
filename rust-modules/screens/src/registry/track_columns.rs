//! **A list of tracks as columns**: the track, its album's artist, the album, the person's rating and
//! the length, under a line of column headings. The Library's Tracks listing and a playlist's page draw
//! their rows here, so the two are one object. (An album's page lists its own tracks by number: the
//! artist and the album are the page's head there.)
//!
//! Pure geometry and paint over plain values. Who owns the rows, their focus and their scroll is the
//! page's business. The row is the shared table's ([`plx_ui::table`]): its height, its insets and its focus
//! pill.

use plx_machine::machine::Measure;
use plx_ui::icons::{self, Icon};
use plx_ui::label::{HAlign, Label};
use plx_ui::marquee;
use plx_ui::table::{CONTENT_X, HDR_H, PILL_INSET, PILL_RAD, ROW_H, SIDE};
use plx_ui::{theme, Painter, Rect};

/// One star of a rating, and the air between two.
const STAR_D: f32 = 22.0;
const STAR_GAP: f32 = 4.0;
const STARS: usize = 5;
/// A star the rating does not reach, in its row's own ink.
const STAR_EMPTY_A: f32 = 0.28;
/// The rating's column: the five stars' width, which the column's heading has to fit as well.
const RATING_W: f32 = STARS as f32 * STAR_D + (STARS - 1) as f32 * STAR_GAP;
/// The length's column, right-aligned at the row's content edge.
const LENGTH_W: f32 = 120.0;
/// The air between two columns.
const GAP: f32 = theme::space::LG;
/// The shares of what the fixed columns leave: the title's, then the album artist's; the album has the rest.
const TITLE_SHARE: f32 = 0.40;
const ARTIST_SHARE: f32 = 0.28;

thread_local! {
    /// The focused row's marquee: one row has focus, so one clock, shared by its columns.
    static ROW_CLOCK: marquee::Clock = const { marquee::Clock::new() };
}

/// One track, as its row shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackLine<'a> {
    pub title: &'a str,
    pub album_artist: &'a str,
    pub album: &'a str,
    /// Half stars, 1 to 10; 0 is a track the person has not rated, whose column stays empty.
    pub rating: u8,
    pub dur_ms: i64,
    /// Whether the track has a file. One that has none is listed and reads as unavailable.
    pub playable: bool,
}

impl<'a> TrackLine<'a> {
    /// A library listing's row.
    pub fn of_item(item: &'a plx_data::pms::PmsMovie) -> Self {
        let facts = item.track.as_ref();
        Self {
            title: &item.title,
            album_artist: facts.map_or("", |f| f.album_artist.as_str()),
            album: facts.map_or("", |f| f.album.as_str()),
            rating: facts.map_or(0, |f| f.rating),
            dur_ms: item.dur_ns / 1_000_000,
            playable: !item.part.is_empty(),
        }
    }

    /// A music page's row.
    pub fn of_track(track: &'a plx_data::music::TrackRow) -> Self {
        Self { title: &track.title, album_artist: &track.artist, album: &track.album, rating: track.rating,
            dur_ms: track.dur_ms, playable: track.playable() }
    }
}

/// A track's length as a row shows it: minutes and seconds, `3:07`. A track the server gave no
/// length shows none.
pub fn track_length(dur_ms: i64) -> String {
    if dur_ms <= 0 { return String::new(); }
    let secs = (dur_ms + 500) / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Where the columns of a row stand, left to right: the track, the album artist, the album, the rating
/// and the length, each as tall as the row.
pub fn columns(row: Rect) -> [Rect; 5] {
    let (left, right) = (row.x + CONTENT_X, row.x + row.w - CONTENT_X);
    let words = (right - left - RATING_W - LENGTH_W - 4.0 * GAP).max(0.0);
    let widths = [words * TITLE_SHARE, words * ARTIST_SHARE, words * (1.0 - TITLE_SHARE - ARTIST_SHARE), RATING_W, LENGTH_W];
    let mut x = left;
    widths.map(|w| {
        let col = Rect::new(x, row.y, w, row.h);
        x += w + GAP;
        col
    })
}

/// The column headings, in the band over the first row. Its height is the table's section-header height.
pub const HEAD_H: f32 = HDR_H;

pub fn draw_heads(p: Painter, band: Rect) {
    use plx_os::i18n::msg;
    if !plx_ui::on_axis(band.y, band.h, plx_ui::consts::SCR_H, 0.0) { return; }
    let heads = [msg::browse_music_column_track_c(), msg::browse_music_column_album_artist_c(),
        msg::browse_music_column_album_c(), msg::browse_music_column_rating_c(), msg::browse_music_column_length_c()];
    for (i, (col, text)) in columns(band).into_iter().zip(heads).enumerate() {
        let h = if i == 4 { HAlign::Right } else { HAlign::Left };
        Label::new(text.as_ptr(), theme::size::CAPTION, theme::TEXT_TERTIARY).h(h).draw(p, col);
    }
}

/// The focused row's pill, the table's own.
pub fn draw_pill(p: Painter, row: Rect) {
    p.rrect(Rect::new(row.x + SIDE, row.y + PILL_INSET, row.w - 2.0 * SIDE, row.h - 2.0 * PILL_INSET),
        PILL_RAD, PILL_RAD, theme::ACCENT);
}

/// One row of the list: its pill when focused, then the columns. A word too long for its column ends in an
/// ellipsis at rest and glides under the focus, the row's columns together on one clock.
pub fn draw_row(p: Painter, row: Rect, line: &TrackLine<'_>, focused: bool, measure: &dyn Measure) {
    if focused { draw_pill(p, row); }
    let (ink, quiet) = match (focused, line.playable) {
        (true, _) => (theme::ACCENT_INK, theme::ACCENT_INK),
        (false, true) => (theme::TEXT_PRIMARY, theme::TEXT_SECONDARY),
        (false, false) => (theme::TEXT_TERTIARY, theme::TEXT_TERTIARY),
    };
    let cols = columns(row);
    let size = theme::size::BODY;
    let words = [(line.title, ink), (line.album_artist, quiet), (line.album, quiet)];
    let mut over = [None; 3];
    if focused {
        for ((over, (text, _)), col) in over.iter_mut().zip(words).zip(cols) {
            *over = Some(measure.width_str(text, size, false)).filter(|&w| w > col.w);
        }
    }
    let block = marquee::Block::of_runs(&[(line.title, over[0]), (line.album_artist, over[1]), (line.album, over[2])]);
    if focused && block.is_none() { ROW_CLOCK.with(marquee::Clock::release); }
    for (((text, ink), col), over) in words.into_iter().zip(cols).zip(over) {
        if text.is_empty() { continue; }
        if let (Some(run_w), Some(block)) = (over, block.as_ref()) {
            let run = measure.fit_line(text, f32::INFINITY, size, false);
            let label = Label::new(run.as_ptr(), size, ink);
            ROW_CLOCK.with(|clock| marquee::ROW.glide_in(clock, p, &block.key, run_w, block.cycle_w, col,
                plx_gfx::text::is_rtl_paragraph(text), |dx| { label.draw(p, Rect::new(col.x + dx, col.y, 0.0, col.h)); }));
        } else {
            let run = measure.fit_line(text, col.w, size, false);
            Label::new(run.as_ptr(), size, ink).draw(p, Rect::new(col.x, col.y, 0.0, col.h));
        }
    }
    draw_stars(p, cols[3], line.rating, quiet);
    let length = measure.fit_line(&track_length(line.dur_ms), LENGTH_W, size, false);
    Label::new(length.as_ptr(), size, quiet).h(HAlign::Right).draw(p, cols[4]);
}

/// What star `n` of a rating in half stars shows over its faint whole one.
fn star(rating: u8, n: usize) -> Option<Icon> {
    match usize::from(rating).saturating_sub(2 * n) {
        0 => None,
        1 => Some(Icon::StarHalf),
        _ => Some(Icon::Star),
    }
}

/// A rating as five stars, the ones it does not reach faint. No rating draws none: an empty column says
/// "not rated", where five faint stars on every row would say "rated nothing".
fn draw_stars(p: Painter, col: Rect, rating: u8, ink: [f32; 4]) {
    if rating == 0 { return; }
    for n in 0..STARS {
        let at = Rect::new(col.x + n as f32 * (STAR_D + STAR_GAP), col.cy() - STAR_D * 0.5, STAR_D, STAR_D);
        let face = star(rating, n);
        if face != Some(Icon::Star) { icons::draw(p.alpha(STAR_EMPTY_A), Icon::Star, at, ink); }
        if let Some(face) = face { icons::draw(p, face, at, ink); }
    }
}

/// A row whose track has not landed: the bars of its title, artist and album, at about the share of a column
/// a name takes. The listing's length says the track exists, and a hole would read as "nothing there".
pub fn draw_waiting(p: Painter, row: Rect, focused: bool) {
    if focused { draw_pill(p, row); }
    let h = theme::space::SM;
    for (col, share) in columns(row).into_iter().zip([0.6, 0.5, 0.5]) {
        plx_ui::placeholder::flat(p, plx_ui::placeholder::Reason::SkeletonBar, "",
            Rect::new(col.x, col.cy() - h * 0.5, col.w * share, h), h * 0.5);
    }
}

/// The height of a row, for the page that lays the list out.
pub const LINE_H: f32 = ROW_H;

#[cfg(test)]
mod tests {
    use super::*;
    use plx_data::pms::{PmsMovie, TrackFacts, KIND_TRACK};

    #[test]
    fn the_columns_stand_in_order_inside_the_rows_insets() {
        for w in [1640.0, 1792.0] {
            let row = Rect::new(64.0, 244.0, w, LINE_H);
            let cols = columns(row);
            assert!((cols[0].x - (row.x + CONTENT_X)).abs() < 0.01);
            assert!((cols[4].x + cols[4].w - (row.x + row.w - CONTENT_X)).abs() < 0.01, "the length ends at the content edge");
            for pair in cols.windows(2) { assert!((pair[1].x - (pair[0].x + pair[0].w) - GAP).abs() < 0.01, "{pair:?}"); }
            assert!(cols[0].w > cols[2].w && cols[2].w > cols[1].w, "the title has the most room: {cols:?}");
        }
    }

    #[test]
    fn a_line_carries_the_five_facts_of_a_listing_row_and_of_a_pages_row() {
        let item = PmsMovie { kind: KIND_TRACK, title: "Song".into(), dur_ns: 187_000 * 1_000_000, part: "/p".into(), byline: Some("Performer".into()),
            track: Some(TrackFacts { album_artist: "Various Artists".into(), album: "Album".into(), rating: 7 }), ..Default::default() };
        let line = TrackLine { title: "Song", album_artist: "Various Artists", album: "Album", rating: 7, dur_ms: 187_000, playable: true };
        assert_eq!(TrackLine::of_item(&item), line, "the album's artist, not the performer");
        assert_eq!(TrackLine::of_item(&PmsMovie { kind: KIND_TRACK, title: "Song".into(), ..Default::default() }),
            TrackLine { title: "Song", ..Default::default() }, "a row that names nothing has empty columns");
    }

    #[test]
    fn a_rating_is_whole_stars_then_a_half() {
        let faces = |rating| (0..STARS).map(|n| star(rating, n)).collect::<Vec<_>>();
        assert_eq!(faces(7), [Some(Icon::Star), Some(Icon::Star), Some(Icon::Star), Some(Icon::StarHalf), None]);
        assert_eq!(faces(10), [Some(Icon::Star); 5]);
        assert_eq!(faces(1), [Some(Icon::StarHalf), None, None, None, None]);
        assert_eq!(faces(0), [None; 5]);
    }

    /// The headings are the app's words, so they are never cut: each fits its column in every language, in the
    /// narrower of the two lists.
    #[test]
    fn the_headings_fit_their_columns_in_every_language() {
        use plx_os::i18n::{msg, LocaleContext, SHIPPED};
        let measure = plx_base::fontcov::advances::ShippedMeasure;
        let cols = columns(Rect::new(64.0, 204.0, 1640.0, HEAD_H));
        for preference in SHIPPED {
            let l = LocaleContext::resolve(preference, None, None, None, None);
            let heads = [msg::browse_music_column_track_in(&l), msg::browse_music_column_album_artist_in(&l),
                msg::browse_music_column_album_in(&l), msg::browse_music_column_rating_in(&l), msg::browse_music_column_length_in(&l)];
            for (head, col) in heads.iter().zip(cols) {
                let w = measure.width_str(head, theme::size::CAPTION, false);
                assert!(w <= col.w, "{preference:?} {head:?}: {w} in {}", col.w);
            }
        }
    }
}
