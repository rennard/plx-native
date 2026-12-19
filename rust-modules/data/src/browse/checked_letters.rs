//! The letters of a MUSIC listing's rail (albums, tracks, playlists), counted at runtime and
//! **checked against the listing before they are shown**.
//!
//! The A-Z rail jumps by the running sum of the counts before a letter, so the counts must be of the
//! order the grid is in. For the listings of a video library and a library's artists that is a
//! measured fact (`docs/pms-api.md`); for these it is not, and a server counts some listings by a
//! title that is not the row's own (an episode by its show's). So nothing is assumed: the server's
//! `firstCharacter` counts are taken as a PROPOSAL, and every letter's first row is read from the very
//! listing the grid shows (its sort, its terms) together with the row before it. Counts that put one
//! letter on the wrong row are dropped whole. A listing of at most [`SHORT_LISTING`] rows whose counts
//! are missing or wrong is counted here, from its own rows; a playlist listing always is, since a
//! section's letters are not its playlists'. Otherwise the answer is no letters, which hides the rail:
//! a missing rail, never a jump that lands on the wrong row.

use super::LibraryType;
use plx_plex::plex::{MediaContainer, Metadata};

/// The longest listing whose letters are counted from its own rows when the server's cannot be used.
/// Past it a listing without usable counts has no rail; nothing of the listing itself is cut.
const SHORT_LISTING: i64 = 2000;
/// Rows per read while counting them.
const READ: i64 = 500;

/// Whose title orders a listing, and so whose first letter its rail is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Titled {
    Own,
    /// The album of a track.
    Album,
    Artist,
}

/// Whose title `sort` orders a music `listing` by, going by its first term; `None` when it is not
/// a title order, and for every listing whose letters are not checked. No sort at all (a server that
/// declares none) is the server's own order, taken for the rows' titles: the check says whether it is.
pub(super) fn titled_by(listing: LibraryType, sort: &str) -> Option<Titled> {
    let first = sort.split(',').next().unwrap_or_default();
    match (listing, first) {
        (LibraryType::Albums | LibraryType::Tracks | LibraryType::Playlists, "titleSort" | "") => Some(Titled::Own),
        (LibraryType::Albums, "album.titleSort") | (LibraryType::Tracks, "track.titleSort") => Some(Titled::Own),
        (LibraryType::Albums | LibraryType::Tracks, "artist.titleSort") => Some(Titled::Artist),
        (LibraryType::Tracks, "album.titleSort") => Some(Titled::Album),
        _ => None,
    }
}

/// The sort title a row is filed under. Only a row's OWN sort title is on the wire; its album's and
/// artist's are their plain titles, less the English article a sort title leaves out.
fn filed_under(row: &Metadata, listing: LibraryType, titled: Titled) -> &str {
    let other = match (titled, listing) {
        (Titled::Own, _) => return if row.title_sort.is_empty() { &row.title } else { &row.title_sort },
        (Titled::Artist, LibraryType::Tracks) => &row.grandparent_title,
        (Titled::Artist | Titled::Album, _) => &row.parent_title,
    };
    ["The ", "A ", "An "].iter()
        .find(|article| other.get(..article.len()).is_some_and(|start| start.eq_ignore_ascii_case(article)))
        .map_or(other, |article| &other[article.len()..])
}

/// The rail letter a title is under: `#` for anything that does not begin with a letter. `None` for an
/// accented Latin letter (or an empty title), which a server files under its base letter: it is
/// evidence neither for nor against a letter.
fn letter_of(title: &str) -> Option<String> {
    let first = title.trim_start().chars().next()?;
    match first {
        'a'..='z' | 'A'..='Z' => Some(first.to_ascii_uppercase().to_string()),
        '\u{c0}'..='\u{24f}' => None,
        letter if letter.is_alphabetic() => Some(letter.to_uppercase().collect()),
        _ => Some("#".to_owned()),
    }
}

fn under(title: &str, label: &str) -> bool {
    letter_of(title).is_none_or(|letter| {
        letter == label.to_uppercase() || (letter == "#" && !label.chars().any(char::is_alphabetic))
    })
}

/// The letters of `listing`, or an empty list for one whose letters cannot be told; `None` when a read
/// did not answer. `counts` is the server's proposal (not asked for playlists), `page` reads
/// `(start, size)` of the listing in the grid's own order.
pub(super) fn read(listing: LibraryType, titled: Titled,
    counts: impl FnOnce() -> Option<Vec<(String, i64)>>,
    page: impl Fn(i64, i64) -> Option<MediaContainer>) -> Option<Vec<(String, i64)>> {
    let rows = |start: i64, size: i64| {
        let answer = page(start, size)?;
        let titles = answer.metadata.iter().take(size as usize).map(|row| filed_under(row, listing, titled).to_owned());
        Some((titles.collect::<Vec<_>>(), answer.total_size.max(answer.metadata.len() as i64)))
    };
    let (_, total) = rows(0, 1)?;
    if total == 0 {
        return Some(Vec::new());
    }
    if listing != LibraryType::Playlists {
        // A server with no answer here may still list the rows, so its silence is not a failed read.
        let counts = counts().unwrap_or_default();
        if stands(&counts, total, &rows)? {
            return Some(counts);
        }
    }
    if total > SHORT_LISTING {
        plx_base::eventlog::log(&format!("rail: {listing:?} letters not usable over {total} rows, no rail"));
        return Some(Vec::new());
    }
    let mut titles = Vec::with_capacity(total as usize);
    while (titles.len() as i64) < total {
        let (read, now) = rows(titles.len() as i64, READ)?;
        if read.is_empty() || now != total {
            return None; // the listing moved under the reads: asked again after the back-off
        }
        titles.extend(read);
    }
    let letters = count(&titles);
    if letters.is_none() {
        plx_base::eventlog::log(&format!("rail: {listing:?} is not in one run per letter, no rail"));
    }
    Some(letters.unwrap_or_default())
}

/// Do `counts` describe the listing: every row counted, and each letter's first row under that
/// letter with the row before it under the letter before? `None` when a read did not answer.
fn stands(counts: &[(String, i64)], total: i64, rows: &impl Fn(i64, i64) -> Option<(Vec<String>, i64)>) -> Option<bool> {
    if counts.is_empty() || counts.iter().map(|(_, n)| *n).sum::<i64>() != total {
        return Some(false);
    }
    let mut start = 0;
    let mut before: Option<&str> = None;
    for (label, n) in counts {
        let lead = i64::from(before.is_some());
        let (titles, _) = rows(start - lead, 1 + lead)?;
        let right = titles.len() as i64 == 1 + lead
            && before.is_none_or(|before| under(&titles[0], before))
            && under(&titles[lead as usize], label);
        if !right {
            return Some(false);
        }
        start += n;
        before = Some(label);
    }
    Some(true)
}

/// `titles`, in the listing's order, as letters and their counts; `None` when a letter comes back after
/// another (an order that is not these titles'). A title whose letter cannot be told stays in the run
/// it stands in, or joins the one after it at the very start.
fn count(titles: &[String]) -> Option<Vec<(String, i64)>> {
    let mut letters: Vec<(String, i64)> = Vec::new();
    let mut leading = 0;
    for title in titles {
        match (letter_of(title), letters.last_mut()) {
            (Some(letter), Some((last, n))) if letter == *last => *n += 1,
            (None, Some((_, n))) => *n += 1,
            (None, None) => leading += 1,
            (Some(letter), _) => {
                if letters.iter().any(|(seen, _)| *seen == letter) {
                    return None;
                }
                letters.push((letter, 1 + std::mem::take(&mut leading)));
            }
        }
    }
    Some(letters)
}

#[cfg(test)]
#[path = "checked_letters_tests.rs"]
mod tests;
