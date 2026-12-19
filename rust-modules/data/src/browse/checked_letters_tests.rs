//! Every list is compared with where the letters really stand in the rows the model serves.

use super::*;
use std::cell::{Cell, RefCell};

/// A listing of `titles` in the order given, and the reads made of it.
struct Listing { titles: Vec<String>, artists: bool, reads: RefCell<Vec<(i64, i64)>>, fails_at: Cell<Option<usize>> }

impl Listing {
    fn of(titles: &[&str]) -> Self {
        Self { titles: titles.iter().map(|t| (*t).to_owned()).collect(), artists: false, reads: RefCell::default(), fails_at: Cell::new(None) }
    }
    fn page(&self, start: i64, size: i64) -> Option<MediaContainer> {
        self.reads.borrow_mut().push((start, size));
        if self.fails_at.get() == Some(self.reads.borrow().len() - 1) { return None; }
        let mut answer = MediaContainer::default();
        answer.total_size = self.titles.len() as i64;
        answer.metadata = self.titles.iter().skip(start as usize).take(size as usize).map(|title| {
            let mut row = Metadata::default();
            if self.artists {
                row.title = "Zebra".into();
                row.parent_title = title.clone();
            } else {
                row.title = format!("The {title}");
                row.title_sort = title.clone();
            }
            row
        }).collect();
        Some(answer)
    }
    fn read(&self, listing: LibraryType, titled: Titled, counts: Option<&[(&str, i64)]>) -> Option<Vec<(String, i64)>> {
        read(listing, titled, || counts.map(owned), |start, size| self.page(start, size))
    }
}

fn owned(counts: &[(&str, i64)]) -> Vec<(String, i64)> {
    counts.iter().map(|(l, n)| ((*l).to_owned(), *n)).collect()
}

const TITLES: [&str; 6] = ["1999", "Abbey", "Anthem", "Élan", "Evening", "Moon"];
const COUNTS: [(&str, i64); 4] = [("#", 1), ("A", 2), ("E", 2), ("M", 1)];

#[test]
fn counts_that_land_on_every_letter_are_the_rail_and_no_page_of_rows_is_read() {
    for listing in [LibraryType::Albums, LibraryType::Tracks] {
        let server = Listing::of(&TITLES);
        assert_eq!(server.read(listing, Titled::Own, Some(&COUNTS)), Some(owned(&COUNTS)));
        assert_eq!(*server.reads.borrow(), [(0, 1), (0, 1), (0, 2), (2, 2), (4, 2)], "each letter's first row and the one before");
    }
}

/// The fault this exists for: counts by another title than the order's. The sum agrees and the jumps do not.
#[test]
fn counts_of_another_order_are_dropped_and_a_short_listing_is_counted_from_its_rows() {
    let server = Listing::of(&["Abbey", "Anthem", "Moon"]);
    for counts in [Some(&[("A", 1), ("M", 2)][..]), Some(&[("B", 3)]), Some(&[("A", 2)]), Some(&[]), None] {
        assert_eq!(server.read(LibraryType::Albums, Titled::Own, counts), Some(owned(&[("A", 2), ("M", 1)])), "{counts:?}");
    }
}

/// **The owner's report (2026-12-19): no letters rail on Tracks.** A library's every track is past [`SHORT_LISTING`],
/// and counts that do not land on its letters left it with no rail. Each letter's first row is now found in the
/// listing by bisection, a few rows read at a time, never the listing read whole.
#[test]
fn a_long_listing_without_usable_counts_finds_its_letters_by_bisection() {
    let mut server = Listing::of(&[]);
    server.titles = (0..=SHORT_LISTING).map(|i| if i < 900 { "Aa".into() } else { "Bb".into() }).collect();
    let total = server.titles.len() as i64;
    assert_eq!(server.read(LibraryType::Tracks, Titled::Own, Some(&[("A", 5), ("B", total - 5)])),
        Some(owned(&[("A", 900), ("B", total - 900)])));
    assert!(server.reads.borrow().iter().all(|(_, size)| *size <= PROBE), "and is not read whole");
    assert_eq!(server.read(LibraryType::Tracks, Titled::Own, Some(&[("A", 900), ("B", total - 900)])).unwrap().len(), 2);
}

/// A listing of forty thousand tracks over every letter, digits first and accented titles among them, has its
/// letters where they stand, in a few hundred reads.
#[test]
fn a_very_long_listing_has_every_letter_where_it_stands_in_a_few_hundred_reads() {
    let mut server = Listing::of(&[]);
    let letters: Vec<char> = std::iter::once('1').chain('A'..='Z').collect();
    let per = 40_000 / letters.len();
    server.titles = letters.iter().flat_map(|letter| (0..per).map(move |i| match (letter, i % 97) {
        ('E', 5) => format!("Élan {i}"),
        _ => format!("{letter}{i:05}"),
    })).collect();
    let found = server.read(LibraryType::Tracks, Titled::Own, None).expect("answered");
    let want: Vec<(String, i64)> = letters.iter()
        .map(|l| (if l.is_ascii_digit() { "#".to_owned() } else { l.to_string() }, per as i64)).collect();
    assert_eq!(found, want);
    let reads = server.reads.borrow().len();
    assert!(reads < 600, "{reads} reads");
}

/// A letter that begins twice is an order that is not these titles': no rail rather than a jump to the wrong run.
#[test]
fn a_long_listing_whose_letter_comes_back_has_no_letters() {
    let mut server = Listing::of(&[]);
    server.titles = (0..3000).map(|i| match i { 0..1000 => "Aa", 1000..2000 => "Bb", _ => "Ab" }.to_owned()).collect();
    assert_eq!(server.read(LibraryType::Tracks, Titled::Own, None), Some(Vec::new()));
}

#[test]
fn playlists_are_counted_from_their_rows_and_the_sections_letters_are_not_asked() {
    let mut server = Listing::of(&[]);
    server.titles = (0..1200).map(|i| if i < 700 { "Aa".into() } else { "Bb".into() }).collect();
    let letters = read(LibraryType::Playlists, Titled::Own, || panic!("asked the section's letters"), |s, n| server.page(s, n));
    assert_eq!(letters, Some(owned(&[("A", 700), ("B", 500)])));
}

#[test]
fn an_order_that_is_not_the_titles_has_no_letters_and_an_empty_listing_none_either() {
    assert_eq!(Listing::of(&["Moon", "Abbey", "Midnight"]).read(LibraryType::Albums, Titled::Own, None), Some(Vec::new()));
    assert_eq!(Listing::of(&[]).read(LibraryType::Playlists, Titled::Own, None), Some(Vec::new()));
}

#[test]
fn a_read_that_does_not_answer_fails_the_whole_answer() {
    for at in 0..5 {
        let server = Listing::of(&TITLES);
        server.fails_at.set(Some(at));
        assert_eq!(server.read(LibraryType::Albums, Titled::Own, Some(&COUNTS)), None, "read {at}");
    }
}

#[test]
fn an_artist_order_is_read_by_the_artist_without_the_article() {
    let mut server = Listing::of(&["ABBA", "The Beatles", "Cher"]);
    server.artists = true;
    let letters = owned(&[("A", 1), ("B", 1), ("C", 1)]);
    assert_eq!(server.read(LibraryType::Albums, Titled::Artist, None), Some(letters));
}

#[test]
fn the_title_orders_of_the_music_listings() {
    use LibraryType::{Albums, Playlists, Primary, Tracks};
    for (listing, sort, want) in [
        (Albums, "titleSort", Some(Titled::Own)), (Tracks, "titleSort", Some(Titled::Own)), (Playlists, "titleSort", Some(Titled::Own)),
        (Albums, "artist.titleSort,album.titleSort", Some(Titled::Artist)), (Tracks, "album.titleSort,track.index", Some(Titled::Album)),
        (Playlists, "", Some(Titled::Own)), (Primary, "", None), (Albums, "year", None), (Tracks, "addedAt", None), (Playlists, "artist.titleSort", None), (Primary, "titleSort", None),
    ] {
        assert_eq!(titled_by(listing, sort), want, "{listing:?} {sort}");
    }
}
