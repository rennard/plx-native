//! Music as data: the rows an artist's page and an album's page are made of, read from what a
//! server sends for an `album` and a `track` (`docs/pms-api.md` §11).
//!
//! This module is pure. It parses rows, names an album's kind, and orders and groups what it
//! parsed. It asks no server, holds no state and starts nothing: the store that reads a server
//! through it is `stores::music` (its request's body is `stores::music_job`), and the pages that
//! draw it are stage 2 of `docs/music-plan.md`.
//!
//! Two things §11 does not know decide the shapes here. An album row may or may not carry its
//! `Format` and `Subformat` tags depending on the listing it came from, so a row with neither is a
//! plain album ([`AlbumKind::of`]). And the order of an artist's `/children` is not known, so
//! nothing here trusts it ([`group_albums`] sorts).

use crate::pms::clean;
use plx_plex::plex::{Metadata, Tag};

/// What an album is, in the order an artist's page lists the groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum AlbumKind {
    Album,
    /// A single or an EP: one group, as the official clients show them.
    SingleEp,
    Live,
    Compilation,
}

impl AlbumKind {
    /// The kind a row's `Format` and `Subformat` tags name. `Subformat` wins (a live EP is listed
    /// with the live albums). A tag this does not know, and a row with no tags at all, is an album.
    pub fn of(format: &[Tag], subformat: &[Tag]) -> Self {
        let has = |tags: &[Tag], name: &str| tags.iter().any(|t| t.tag.eq_ignore_ascii_case(name));
        if has(subformat, "Live") {
            Self::Live
        } else if has(subformat, "Compilation") {
            Self::Compilation
        } else if has(format, "Single") || has(format, "EP") {
            Self::SingleEp
        } else {
            Self::Album
        }
    }
}

/// One album as an artist's page (or an album listing) shows it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AlbumRow {
    pub rk: String,
    pub title: String,
    /// The release year, 0 when the server gave neither `year` nor a dated `originallyAvailableAt`.
    pub year: i32,
    pub thumb: String,
    /// The album's artist: `parentRatingKey` and `parentTitle`.
    pub artist_rk: String,
    pub artist: String,
    pub kind: AlbumKind,
    /// `leafCount`: how many tracks the album has.
    pub tracks: u32,
    /// `viewedLeafCount`: how many of them have been played at least once.
    pub played: u32,
    /// `addedAt`, unix seconds, 0 when the server sent none.
    pub added_at: i64,
}

/// One track as an album's page shows it, with what playing it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TrackRow {
    pub rk: String,
    pub title: String,
    /// The track's number on its disc, 0 when the server sent none.
    pub index: u32,
    /// The disc it is on. A track the server gave no `parentIndex` is on disc 1.
    pub disc: u32,
    pub dur_ms: i64,
    /// The track's own performer where it differs from the album's artist (`originalTitle`);
    /// empty otherwise.
    pub performer: String,
    pub album_rk: String,
    pub album: String,
    /// The album's artist: `grandparentRatingKey` and `grandparentTitle`.
    pub artist_rk: String,
    pub artist: String,
    /// The cover to draw beside it: the track's own `thumb`, else its album's.
    pub thumb: String,
    /// `viewCount`: how many times it has been played.
    pub plays: u32,
    /// The person's own rating in half stars ([`crate::pms::half_stars`]), 0 for none.
    #[serde(default)]
    pub rating: u8,
    /// The default version's first `Part.key`, empty when the row carries no file. A track with no
    /// part is listed and cannot be played.
    pub part: String,
    /// The file's container and audio codec as the row states them (`flac`, `mp3`, `aac`, ...).
    pub container: String,
    pub codec: String,
}

impl TrackRow {
    /// Can this row be played: does it name a file?
    pub fn playable(&self) -> bool {
        !self.part.is_empty()
    }
    /// This track as a row of the player's queue, on the server `sid` its page was read from. The
    /// queue's `show_title` is the track's artist, its own performer where it has one, and its
    /// `parent_title` the album, which is what the player's music mode draws.
    pub fn queue_row(&self, sid: plx_plex::plex::ServerId) -> plx_plex::plex::QueueRow {
        plx_plex::plex::QueueRow {
            sid,
            rk: self.rk.clone(),
            kind: "track".to_owned(),
            title: self.title.clone(),
            show_title: if self.performer.is_empty() { self.artist.clone() } else { self.performer.clone() },
            show_rk: self.artist_rk.clone(),
            parent_title: self.album.clone(),
            watched: self.plays > 0,
            season: i64::from(self.disc),
            index: i64::from(self.index),
            thumb: self.thumb.clone(),
            dur_ms: self.dur_ms,
            part: self.part.clone(),
            acodec: self.codec.clone(),
            ..Default::default()
        }
    }
}

fn count(n: i64) -> u32 {
    u32::try_from(n.max(0)).unwrap_or(u32::MAX)
}

/// A row's year: its `year`, else the year its release date starts with, else 0.
fn year_of(year: i64, released: &str) -> i32 {
    if year > 0 {
        return i32::try_from(year).unwrap_or(0);
    }
    released.get(..4).and_then(|y| y.parse::<i32>().ok()).filter(|y| *y > 0).unwrap_or(0)
}

/// An `album` row, or `None` for any other kind and for a row with no key to open it by.
pub fn album_row(it: &Metadata) -> Option<AlbumRow> {
    if it.kind != "album" || it.rating_key.is_empty() {
        return None;
    }
    Some(AlbumRow {
        rk: it.rating_key.clone(),
        title: clean(&it.title),
        year: year_of(it.year, &it.originally_available_at),
        thumb: it.thumb.clone(),
        artist_rk: it.parent_rating_key.clone(),
        artist: clean(&it.parent_title),
        kind: AlbumKind::of(&it.format, &it.subformat),
        tracks: count(it.leaf_count),
        played: count(it.viewed_leaf_count),
        added_at: it.added_at,
    })
}

/// A `track` row, or `None` for any other kind and for a row with no key.
pub fn track_row(it: &Metadata) -> Option<TrackRow> {
    if it.kind != "track" || it.rating_key.is_empty() {
        return None;
    }
    let media = it.media.first();
    let part = it.default_part();
    let container = part.map(|p| p.container.as_str()).filter(|c| !c.is_empty())
        .or_else(|| media.map(|m| m.container.as_str()))
        .unwrap_or("");
    Some(TrackRow {
        rk: it.rating_key.clone(),
        title: clean(&it.title),
        index: count(it.index),
        disc: it.parent_index.map_or(1, count).max(1),
        dur_ms: it.duration.max(0),
        performer: clean(&it.original_title),
        album_rk: it.parent_rating_key.clone(),
        album: clean(&it.parent_title),
        artist_rk: it.grandparent_rating_key.clone(),
        artist: clean(&it.grandparent_title),
        thumb: if it.thumb.is_empty() { it.parent_thumb.clone() } else { it.thumb.clone() },
        plays: count(it.view_count),
        rating: crate::pms::half_stars(it.user_rating),
        part: part.map(|p| p.key.clone()).unwrap_or_default(),
        container: container.to_string(),
        codec: media.map(|m| m.audio_codec.clone()).unwrap_or_default(),
    })
}

/// **A listing row's hold menu, when it has one**: the track a Tracks listing row is ([`listing_track`]), when it has a
/// file to queue. A screen asks it to know a hold opens the track's menu (Play next, Add to queue), which the item
/// menu's `has_actions` refuses for every music kind.
pub fn listing_track_to_queue(m: &crate::pms::PmsMovie) -> Option<TrackRow> {
    listing_track(m).filter(TrackRow::playable)
}

/// A track of the library's Tracks LISTING as a [`TrackRow`], for a queue started from the list: the row the
/// listing parsed ([`crate::pms::parse_item`]), which carries the track's file, its codec, its album and its
/// performer but not its disc, number or artist's key. `None` for any other kind and a row with no key.
pub fn listing_track(m: &crate::pms::PmsMovie) -> Option<TrackRow> {
    if m.kind != crate::pms::KIND_TRACK || m.rk.is_empty() {
        return None;
    }
    let facts = m.track.clone().unwrap_or_default();
    let byline = m.byline.clone().unwrap_or_default();
    Some(TrackRow {
        rk: m.rk.clone(),
        title: m.title.clone(),
        index: 0,
        disc: 1,
        dur_ms: m.dur_ns / 1_000_000,
        performer: if byline == facts.album_artist { String::new() } else { byline },
        album_rk: m.show_rk.clone(),
        album: facts.album,
        artist_rk: String::new(),
        artist: facts.album_artist,
        thumb: m.thumb.clone(),
        plays: 0,
        rating: facts.rating,
        part: m.part.clone(),
        container: String::new(),
        codec: m.acodec.clone(),
    })
}

/// The albums of one kind, in the order the page lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumGroup {
    pub kind: AlbumKind,
    pub albums: Vec<AlbumRow>,
}

/// An artist's albums as the page lists them: one group per kind that has any, in [`AlbumKind`]'s
/// order, and inside a group newest first. Albums of one year keep a fixed order (by title, then
/// by key), so the listing does not depend on the order the server answered in.
pub fn group_albums(mut albums: Vec<AlbumRow>) -> Vec<AlbumGroup> {
    albums.sort_by(|a, b| {
        a.kind.cmp(&b.kind)
            .then_with(|| b.year.cmp(&a.year))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.rk.cmp(&b.rk))
    });
    let mut groups: Vec<AlbumGroup> = Vec::new();
    for album in albums {
        match groups.last_mut() {
            Some(group) if group.kind == album.kind => group.albums.push(album),
            _ => groups.push(AlbumGroup { kind: album.kind, albums: vec![album] }),
        }
    }
    groups
}

/// An album's tracks in playing order: by disc, then by number, a track with no number after the
/// numbered ones of its disc, and ties in the order the server sent them.
pub fn order_tracks(mut tracks: Vec<TrackRow>) -> Vec<TrackRow> {
    tracks.sort_by_key(|t| (t.disc, t.index == 0, t.index));
    tracks
}

/// One disc of an album: its number and the positions its tracks hold in the ordered list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disc {
    pub number: u32,
    pub tracks: std::ops::Range<usize>,
}

/// The discs of a list [`order_tracks`] ordered. An album on one disc has one entry, and its page
/// draws no disc heading.
pub fn discs(tracks: &[TrackRow]) -> Vec<Disc> {
    let mut out: Vec<Disc> = Vec::new();
    for (i, track) in tracks.iter().enumerate() {
        match out.last_mut() {
            Some(disc) if disc.number == track.disc => disc.tracks.end = i + 1,
            _ => out.push(Disc { number: track.disc, tracks: i..i + 1 }),
        }
    }
    out
}

/// A list in an order of its own (a playlist's): one run of every track, so its page draws no disc
/// heading whatever discs the tracks come from. No tracks, no run.
pub fn one_run(tracks: &[TrackRow]) -> Vec<Disc> {
    if tracks.is_empty() { return Vec::new(); }
    vec![Disc { number: 1, tracks: 0..tracks.len() }]
}

/// The length of a list of tracks, in milliseconds.
pub fn total_ms(tracks: &[TrackRow]) -> i64 {
    tracks.iter().map(|t| t.dur_ms).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(json: &str) -> Vec<Metadata> {
        let json = format!(r#"{{"MediaContainer":{{"Metadata":[{json}]}}}}"#);
        serde_json::from_str::<plx_plex::plex::Envelope>(&json).expect("parses").media_container.metadata
    }

    fn album(rk: &str, title: &str, year: i32, kind: AlbumKind) -> AlbumRow {
        AlbumRow { rk: rk.into(), title: title.into(), year, thumb: String::new(), artist_rk: "1".into(),
            artist: "a".into(), kind, tracks: 1, played: 0, added_at: 0 }
    }

    fn track(rk: &str, disc: u32, index: u32, dur_ms: i64) -> TrackRow {
        TrackRow { rk: rk.into(), title: rk.into(), index, disc, dur_ms, performer: String::new(),
            album_rk: "2".into(), album: "b".into(), artist_rk: "1".into(), artist: "a".into(),
            thumb: String::new(), plays: 0, rating: 0, part: format!("/library/parts/{rk}/1/file.flac"),
            container: "flac".into(), codec: "flac".into() }
    }

    #[test]
    fn the_kind_is_read_from_the_tags_and_subformat_wins() {
        let tagged = rows(r#"{"type":"album","ratingKey":"1","Format":[{"tag":"Album"}]},
            {"type":"album","ratingKey":"2","Format":[{"tag":"EP"}]},
            {"type":"album","ratingKey":"3","Format":[{"tag":"single"}]},
            {"type":"album","ratingKey":"4","Format":[{"tag":"EP"}],"Subformat":[{"tag":"Live"}]},
            {"type":"album","ratingKey":"5","Format":[{"tag":"Album"}],"Subformat":[{"tag":"Compilation"}]},
            {"type":"album","ratingKey":"6","Format":[{"tag":"Album"}],"Subformat":[{"tag":"Soundtrack"}]},
            {"type":"album","ratingKey":"7"}"#);
        let kinds: Vec<AlbumKind> = tagged.iter().map(|it| album_row(it).expect("an album").kind).collect();
        assert_eq!(kinds, [AlbumKind::Album, AlbumKind::SingleEp, AlbumKind::SingleEp, AlbumKind::Live,
            AlbumKind::Compilation, AlbumKind::Album, AlbumKind::Album]);
    }

    #[test]
    fn an_album_row_reads_its_artist_counts_and_year() {
        let it = &rows(r#"{"type":"album","ratingKey":"931101","title":"s00000001","parentRatingKey":"930001",
            "parentTitle":"s00000002","thumb":"/library/metadata/931101/thumb/1","year":2004,
            "originallyAvailableAt":"2004-05-17","leafCount":"14","viewedLeafCount":3,"addedAt":1694890000}"#)[0];
        let row = album_row(it).expect("an album");
        assert_eq!((row.rk.as_str(), row.title.as_str(), row.year), ("931101", "s00000001", 2004));
        assert_eq!((row.artist_rk.as_str(), row.artist.as_str()), ("930001", "s00000002"));
        assert_eq!((row.tracks, row.played, row.added_at), (14, 3, 1_694_890_000));
        assert_eq!(row.thumb, "/library/metadata/931101/thumb/1");
    }

    #[test]
    fn a_year_falls_back_to_the_release_date_and_then_to_none() {
        let dated = &rows(r#"{"type":"album","ratingKey":"1","originallyAvailableAt":"1997-06-16"}"#)[0];
        let bare = &rows(r#"{"type":"album","ratingKey":"2"}"#)[0];
        let odd = &rows(r#"{"type":"album","ratingKey":"3","originallyAvailableAt":"n/a"}"#)[0];
        assert_eq!(album_row(dated).unwrap().year, 1997);
        assert_eq!(album_row(bare).unwrap().year, 0);
        assert_eq!(album_row(odd).unwrap().year, 0);
    }

    #[test]
    fn only_an_album_with_a_key_is_an_album_row_and_only_a_track_a_track_row() {
        let mixed = rows(r#"{"type":"artist","ratingKey":"1"},{"type":"album","ratingKey":""},
            {"type":"album","ratingKey":"2"},{"type":"track","ratingKey":"3"},{"type":"track"}"#);
        assert_eq!(mixed.iter().filter_map(album_row).map(|a| a.rk).collect::<Vec<_>>(), ["2"]);
        assert_eq!(mixed.iter().filter_map(track_row).map(|t| t.rk).collect::<Vec<_>>(), ["3"]);
    }

    #[test]
    fn a_track_row_reads_its_place_its_chain_and_its_file() {
        let it = &rows(r#"{"type":"track","ratingKey":"935123","title":"s00000003","index":7,"parentIndex":2,
            "duration":245000,"originalTitle":"s00000004","parentRatingKey":"931101","parentTitle":"s00000001",
            "parentThumb":"/library/metadata/931101/thumb/1","grandparentRatingKey":"930001",
            "grandparentTitle":"s00000002","viewCount":5,"userRating":7.0,
            "Media":[{"id":935123,"audioCodec":"flac","container":"flac","Part":[
                {"id":932007,"key":"/library/parts/932007/1700932007/file.flac","container":"flac"}]}]}"#)[0];
        let row = track_row(it).expect("a track");
        assert_eq!((row.disc, row.index, row.dur_ms, row.plays, row.rating), (2, 7, 245_000, 5, 7));
        assert_eq!((row.album_rk.as_str(), row.album.as_str()), ("931101", "s00000001"));
        assert_eq!((row.artist_rk.as_str(), row.artist.as_str()), ("930001", "s00000002"));
        assert_eq!(row.performer, "s00000004");
        assert_eq!(row.thumb, "/library/metadata/931101/thumb/1", "no thumb of its own: the album's");
        assert_eq!(row.part, "/library/parts/932007/1700932007/file.flac");
        assert_eq!((row.container.as_str(), row.codec.as_str()), ("flac", "flac"));
        assert!(row.playable());
    }

    /// **A track of the Tracks listing becomes a queue row from what the listing parsed**: its file and codec, its
    /// album, its own performer where it is not the album's artist, its cover; a row of another kind none.
    #[test]
    fn a_listing_row_becomes_a_track_row_with_its_file_album_and_performer() {
        let wire = r#"{"type":"track","ratingKey":"935123","title":"s00000003","duration":245000,
            "originalTitle":"s00000004","parentRatingKey":"931101","parentTitle":"s00000001",
            "parentThumb":"/library/metadata/931101/thumb/1","grandparentRatingKey":"930001",
            "grandparentTitle":"s00000002","userRating":7.0,
            "Media":[{"id":935123,"audioCodec":"flac","container":"flac","Part":[
                {"id":932007,"key":"/library/parts/932007/1700932007/file.flac","container":"flac"}]}]}"#;
        let listed = crate::pms::parse_item(&rows(wire)[0], plx_plex::plex::ServerId::UNSET);
        let row = listing_track(&listed).expect("a track");
        assert_eq!((row.rk.as_str(), row.title.as_str(), row.dur_ms), ("935123", "s00000003", 245_000));
        assert_eq!((row.album_rk.as_str(), row.album.as_str(), row.artist.as_str()), ("931101", "s00000001", "s00000002"));
        assert_eq!((row.performer.as_str(), row.rating), ("s00000004", 7));
        assert_eq!((row.part.as_str(), row.codec.as_str()), ("/library/parts/932007/1700932007/file.flac", "flac"));
        assert_eq!(row.thumb, "/library/metadata/931101/thumb/1");
        assert!(row.playable());
        let by_album_artist = crate::pms::parse_item(&rows(&wire.replace(r#""originalTitle":"s00000004","#, ""))[0],
            plx_plex::plex::ServerId::UNSET);
        assert!(listing_track(&by_album_artist).expect("a track").performer.is_empty(), "the album's artist is no performer");
        let album = crate::pms::parse_item(&rows(r#"{"type":"album","ratingKey":"2"}"#)[0], plx_plex::plex::ServerId::UNSET);
        assert!(listing_track(&album).is_none());
    }

    #[test]
    fn a_track_with_no_disc_is_on_disc_one_and_one_with_no_file_cannot_be_played() {
        let it = &rows(r#"{"type":"track","ratingKey":"9","title":"s00000005","thumb":"/own"}"#)[0];
        let row = track_row(it).expect("a track");
        assert_eq!((row.disc, row.index), (1, 0));
        assert_eq!(row.thumb, "/own");
        assert!(row.part.is_empty() && !row.playable());
        assert!(row.performer.is_empty() && row.codec.is_empty() && row.container.is_empty());
    }

    #[test]
    fn albums_group_by_kind_in_page_order_newest_first_whatever_order_they_arrived_in() {
        let arrived = vec![
            album("5", "e", 2001, AlbumKind::Compilation),
            album("1", "a", 1999, AlbumKind::Album),
            album("3", "c", 2010, AlbumKind::Live),
            album("2", "b", 2005, AlbumKind::Album),
            album("4", "d", 2003, AlbumKind::SingleEp),
        ];
        let mut reversed = arrived.clone();
        reversed.reverse();
        let groups = group_albums(arrived);
        assert_eq!(groups, group_albums(reversed));
        let shape: Vec<(AlbumKind, Vec<&str>)> = groups.iter()
            .map(|g| (g.kind, g.albums.iter().map(|a| a.rk.as_str()).collect())).collect();
        assert_eq!(shape, [
            (AlbumKind::Album, vec!["2", "1"]),
            (AlbumKind::SingleEp, vec!["4"]),
            (AlbumKind::Live, vec!["3"]),
            (AlbumKind::Compilation, vec!["5"]),
        ]);
    }

    #[test]
    fn albums_of_one_year_are_ordered_by_title_then_key_and_an_empty_kind_has_no_group() {
        let groups = group_albums(vec![
            album("9", "b", 2000, AlbumKind::Album),
            album("8", "a", 2000, AlbumKind::Album),
            album("7", "a", 2000, AlbumKind::Album),
            album("6", "z", 0, AlbumKind::Album),
        ]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].albums.iter().map(|a| a.rk.as_str()).collect::<Vec<_>>(), ["7", "8", "9", "6"]);
        assert!(group_albums(Vec::new()).is_empty());
    }

    #[test]
    fn tracks_play_by_disc_then_number_with_the_unnumbered_last_on_their_disc() {
        let ordered = order_tracks(vec![
            track("d2n1", 2, 1, 1000), track("d1n2", 1, 2, 2000), track("d1x", 1, 0, 500),
            track("d1n1", 1, 1, 3000), track("d1y", 1, 0, 700),
        ]);
        assert_eq!(ordered.iter().map(|t| t.rk.as_str()).collect::<Vec<_>>(),
            ["d1n1", "d1n2", "d1x", "d1y", "d2n1"]);
        assert_eq!(discs(&ordered), [Disc { number: 1, tracks: 0..4 }, Disc { number: 2, tracks: 4..5 }]);
        assert_eq!(total_ms(&ordered), 7200);
    }

    #[test]
    fn one_disc_is_one_entry_and_no_tracks_are_no_discs() {
        let one = order_tracks(vec![track("b", 1, 2, 1), track("a", 1, 1, 1)]);
        assert_eq!(discs(&one), [Disc { number: 1, tracks: 0..2 }]);
        assert!(discs(&[]).is_empty());
        assert_eq!(total_ms(&[]), 0);
    }
}
