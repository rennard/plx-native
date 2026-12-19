//! The Music store's request, as a value: what one read asks for ([`MusicReq`]), where its one
//! answer goes ([`MusicPort`]), the IO body a runner executes ([`finish_music_job`]) and what the
//! tape holds of both ([`MusicReq::admission`], [`validate_record`]).
//!
//! The store emits a request and never starts one (`stores/music.rs`, `data/src/AGENTS.md`). This
//! file is where its work meets the server: the body takes its client as an argument, reads
//! through `plx_plex::plex::music`, and parses what came back with the pure rows of `crate::music`.

use crate::music::{album_row, track_row, AlbumRow, TrackRow};
use crate::pms::clean;
use crate::stores::page_cache::PAGE;
use plx_machine::job::Port;
use plx_machine::machine::{Addr, MachineId, RequestId};
use plx_plex::plex::music::MusicOutcome;
use plx_plex::plex::{Client, ClientKey, Metadata, ServerId, Tag};
use std::panic::catch_unwind;
use std::sync::Arc;

/// How many rows one window of a listing asks the server for. An artist's albums, an album's tracks
/// and a playlist's are read whole, window after window (`stores/music.rs` says why), so this bounds one
/// response, never the listing.
pub const WINDOW: usize = PAGE;

/// The window of a PLAYLIST's items. A playlist is often thousands of tracks where an album is a dozen, and its
/// page shows each window as it lands (`stores/music.rs`, "A playlist grows"), so it reads in larger windows:
/// fewer round trips before the whole is there. It bounds one response, never the listing.
pub const PLAYLIST_WINDOW: usize = 300;

/// Which of the store's three pages. Each has its own mailbox, and the tape records which one an
/// admission and a landing belong to as this number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MusicSlot {
    Artist = 0,
    Album = 1,
    Playlist = 2,
}

impl MusicSlot {
    pub const ALL: [MusicSlot; 3] = [MusicSlot::Artist, MusicSlot::Album, MusicSlot::Playlist];

    /// The slot's number, as the tape records it.
    pub fn ord(self) -> u32 {
        self as u32
    }

    pub fn from_ord(slot: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.ord() == slot)
    }
}

/// What one request asks the server for. Serialized into the tape's admission record
/// ([`MusicReq::admission`]), where the externally tagged variant names are part of the recorded
/// bytes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Work {
    /// An artist's own record.
    Artist { rk: String },
    /// One window of an artist's albums, from server row `start`.
    Albums { rk: String, start: usize },
    /// An album's own record.
    Album { rk: String },
    /// One window of an album's tracks, from server row `start`.
    Tracks { rk: String, start: usize },
    /// A playlist's own record.
    Playlist { rk: String },
    /// One window of a playlist's tracks, from server row `start`.
    Items { rk: String, start: usize },
}

impl Work {
    /// The page this work is for.
    pub(crate) fn slot(&self) -> MusicSlot {
        match self {
            Self::Artist { .. } | Self::Albums { .. } => MusicSlot::Artist,
            Self::Album { .. } | Self::Tracks { .. } => MusicSlot::Album,
            Self::Playlist { .. } | Self::Items { .. } => MusicSlot::Playlist,
        }
    }
}

/// The one request a [`StoreJob::Music`](crate::stores::StoreJob::Music) carries: everything the
/// worker needs, captured by the step. `key` is the client the step decided on; a runner starts the
/// request only if the registry still holds that client at the launch.
#[derive(Clone, Debug, PartialEq)]
pub struct MusicReq {
    pub(crate) sid: ServerId,
    pub(crate) key: ClientKey,
    pub(crate) work: Work,
}

impl MusicReq {
    /// The server to ask and the client the step decided to ask it through.
    pub fn server(&self) -> (ServerId, ClientKey) {
        (self.sid, self.key)
    }

    /// The page the request is for.
    pub fn slot(&self) -> MusicSlot {
        self.work.slot()
    }

    /// The tape's admission record for this request, a pure function of the job: the shape a
    /// recording holds and a replay compares byte for byte (`stores::tape::admit`).
    pub fn admission(&self, addr: Addr) -> serde_json::Value {
        serde_json::json!({"store":"music","slot":self.slot().ord(),"gen":addr.req.0,
            "sid":self.sid.raw(),"client":self.key.instance,"job":self.work})
    }
}

/// Is `job` the work of an admission recorded for mailbox `slot`? What the tape's reader asks of a
/// recorded music admission (`stores::tape::validate_admission`).
pub fn admission_job_is_valid(slot: u64, job: &serde_json::Value) -> bool {
    let Ok(work) = serde_json::from_value::<Work>(job.clone()) else { return false };
    u64::from(work.slot().ord()) == slot && serde_json::to_value(&work).ok().as_ref() == Some(job)
}

/// A music request's address: its store and the request epoch its listing was opened under. The
/// three pages draw their epochs from one counter and each has one request out at a time, so no two
/// requests are in flight at one address.
pub(crate) fn music_addr(generation: u32) -> Addr {
    Addr { to: MachineId::Store(crate::stores::StoreId::Music.ord()), req: RequestId(generation) }
}

/// An artist's own record, as its page's header shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ArtistHead {
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) thumb: String,
    pub(crate) art: String,
    pub(crate) genres: Vec<String>,
    pub(crate) countries: Vec<String>,
}

/// An album's own record: its row, and what a listing's row does not carry.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AlbumHead {
    pub(crate) album: AlbumRow,
    pub(crate) summary: String,
    /// The label (`studio`).
    pub(crate) studio: String,
    pub(crate) art: String,
    pub(crate) genres: Vec<String>,
}

/// A playlist's own record. Its picture is its own when somebody gave it one, else the server's
/// composite of its covers.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PlaylistHead {
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) thumb: String,
}

fn tags(tags: &[Tag]) -> Vec<String> {
    tags.iter().map(|t| clean(&t.tag)).filter(|t| !t.is_empty()).collect()
}

impl ArtistHead {
    fn of(row: &Metadata) -> Self {
        Self { title: clean(&row.title), summary: row.summary.clone(), thumb: row.thumb.clone(),
            art: row.art.clone(), genres: tags(&row.genre), countries: tags(&row.country) }
    }
}

impl AlbumHead {
    fn of(row: &Metadata) -> Option<Self> {
        Some(Self { album: album_row(row)?, summary: row.summary.clone(), studio: clean(&row.studio),
            art: row.art.clone(), genres: tags(&row.genre) })
    }
}

impl PlaylistHead {
    fn of(row: &Metadata) -> Self {
        let thumb = if row.thumb.is_empty() { &row.composite } else { &row.thumb };
        Self { title: clean(&row.title), summary: row.summary.clone(), thumb: thumb.clone() }
    }
}

/// What one request came back with. Recorded on the tape inside [`Mail`], so the variant names are
/// part of the recorded bytes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Landing {
    Artist(ArtistHead),
    /// One window of an artist's albums. `start` is the server row it was asked from, `got` the
    /// server rows the response held (the next window starts `got` further on, whatever was kept),
    /// `rows` the albums among them and `total` the listing's size as the response stated it.
    Albums { start: usize, got: usize, rows: Vec<AlbumRow>, total: usize },
    Album(AlbumHead),
    /// One window of an album's tracks, as [`Landing::Albums`].
    Tracks { start: usize, got: usize, rows: Vec<TrackRow>, total: usize },
    Playlist(PlaylistHead),
    /// One window of a playlist's tracks, as [`Landing::Albums`].
    Items { start: usize, got: usize, rows: Vec<TrackRow>, total: usize },
    /// The account may not read the item.
    Denied,
    /// The server holds no such item, or the key names something that is not what the page is for.
    Missing,
    /// Anything else: retried.
    Transport,
}

impl Landing {
    /// The page a landing can belong to; a failure belongs to any.
    fn slot(&self) -> Option<MusicSlot> {
        match self {
            Self::Artist(..) | Self::Albums { .. } => Some(MusicSlot::Artist),
            Self::Album(..) | Self::Tracks { .. } => Some(MusicSlot::Album),
            Self::Playlist(..) | Self::Items { .. } => Some(MusicSlot::Playlist),
            Self::Denied | Self::Missing | Self::Transport => None,
        }
    }
}

/// A landing with the request epoch it answers: what a mailbox holds and the tape records.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Mail {
    pub(crate) gen: u32,
    pub(crate) what: Landing,
}

/// Is `value` a landing the tape may hold for mailbox `slot`? A recorded result is graded before
/// a replay supplies it (`stores::tape::validate_result`): its epoch is a real one, it is in the
/// one spelling this build writes, and it is of a kind the slot's page can take.
pub fn validate_record(slot: u32, value: &serde_json::Value) -> Result<(), &'static str> {
    let Some(slot) = MusicSlot::from_ord(slot) else { return Err("invalid music slot") };
    let mail: Mail = serde_json::from_value(value.clone()).map_err(|_| "invalid music reply")?;
    if mail.gen == 0 {
        return Err("invalid music reply generation");
    }
    if mail.what.slot().is_some_and(|of| of != slot) {
        return Err("music reply of another page's kind");
    }
    if serde_json::to_value(&mail).ok().as_ref() != Some(value) {
        return Err("noncanonical music reply");
    }
    Ok(())
}

/// The three mailboxes the store's requests answer into, one per page: each is a single-flight claim
/// and the slot its answer lands in (`stores::Fetch`). A store that is `Reset` takes a new adapter,
/// and a request still out answers into the retired one, which nobody pumps.
#[derive(Default)]
pub struct MusicAdapter {
    fetch: [crate::stores::Fetch<Mail>; 3],
}

impl MusicAdapter {
    pub(crate) fn fetch(&self, slot: MusicSlot) -> &crate::stores::Fetch<Mail> {
        &self.fetch[slot as usize]
    }

    pub(crate) fn land(&self, slot: MusicSlot, generation: u32, what: Landing) {
        self.fetch(slot).post(Mail { gen: generation, what }, |old| old.gen < generation);
    }

    /// Is a request's claim held? (A test's view of the single flight.)
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy_for_test(&self, slot: MusicSlot) -> bool {
        self.fetch(slot).busy()
    }

    /// Is an answer waiting to be taken? (A test's view of the mailbox, without taking it.)
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_mail_for_test(&self, slot: MusicSlot) -> bool {
        self.fetch(slot).has_mail()
    }
}

/// A request's answer, opaque to the runner: the landing the step applies. The runner never names
/// [`Landing`].
pub struct MusicAnswer(pub(crate) Landing);

/// Where a music request's ONE answer goes: its page's mailbox in the adapter the request was made
/// from, captured with the job when it was emitted. Two ports are equal when they reach the same
/// mailbox of the same adapter.
#[derive(Clone)]
pub struct MusicPort {
    adapter: Arc<MusicAdapter>,
    slot: MusicSlot,
}

impl MusicPort {
    pub(crate) fn of(adapter: &Arc<MusicAdapter>, slot: MusicSlot) -> Self {
        Self { adapter: Arc::clone(adapter), slot }
    }
}

impl PartialEq for MusicPort {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.adapter, &other.adapter) && self.slot == other.slot
    }
}

impl std::fmt::Debug for MusicPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MusicPort({:p}, {:?})", Arc::as_ptr(&self.adapter), self.slot)
    }
}

impl Port<MusicAnswer> for MusicPort {
    /// The request's answer (a failed read answers `Transport`). Stamped with the request's epoch,
    /// so the pump discards an answer for a listing it has since superseded.
    fn done(&self, addr: Addr, out: MusicAnswer) {
        self.adapter.land(self.slot, addr.req.0, out.0);
    }

    /// The request was never started, so nothing will land and nothing will release its claim:
    /// hand it back and let the pump see it ([`Fetch::refuse_for`](crate::stores::Fetch::refuse_for)),
    /// so the page backs off instead of asking again every frame. A refusal that comes after a
    /// newer request has claimed frees nothing and records nothing.
    fn refused(&self, addr: Addr) {
        self.adapter.fetch(self.slot).refuse_for(addr.req.0);
    }
}

/// The request's IO body and its completion: read the server through `client` and post the answer,
/// or its failure, to `port`. A read that unwinds still answers (`Transport`), so the claim is
/// always released by the take of its answer.
pub fn finish_music_job(port: &MusicPort, addr: Addr, client: &'static Client, req: MusicReq) {
    let work = req.work;
    let what = catch_unwind(|| run_job(work, |ask| match ask {
        Ask::Item(rk) => client.music_item(rk),
        Ask::Children(rk, start) => client.music_children(rk, start as i64, WINDOW as i64),
        Ask::Playlist(rk) => client.playlist_item(rk),
        Ask::Items(rk, start) => client.playlist_items(rk, start as i64, PLAYLIST_WINDOW as i64),
    })).unwrap_or(Landing::Transport);
    port.done(addr, MusicAnswer(what));
}

/// One call to the server, as [`run_job`] asks for it: the one place a test stands in for the
/// client (`data/src/AGENTS.md`, rule 5).
pub(crate) enum Ask<'a> {
    /// `Client::music_item`.
    Item(&'a str),
    /// `Client::music_children`, a [`WINDOW`] from this server row.
    Children(&'a str, usize),
    /// `Client::playlist_item`.
    Playlist(&'a str),
    /// `Client::playlist_items`, a [`PLAYLIST_WINDOW`] from this server row.
    Items(&'a str, usize),
}

/// A read's page, or the landing its failure is: the one mapping of the server's non-page answers.
fn answered(outcome: MusicOutcome) -> Result<plx_plex::plex::MediaContainer, Landing> {
    match outcome {
        MusicOutcome::Ok(page) => Ok(page),
        MusicOutcome::Denied => Err(Landing::Denied),
        MusicOutcome::Missing => Err(Landing::Missing),
        MusicOutcome::Transport => Err(Landing::Transport),
    }
}

/// One window of a listing: the rows `parse` keeps, the server rows the response held and the
/// listing's stated size. A response with no `totalSize` (a server that does not page the call)
/// states its own length.
fn window<R>(page: plx_plex::plex::MediaContainer, parse: fn(&Metadata) -> Option<R>) -> (usize, Vec<R>, usize) {
    let total = page.total_size.max(page.size).max(0) as usize;
    (page.metadata.len(), page.metadata.iter().filter_map(parse).collect(), total)
}

/// Do `work` through `ask` and say what it came to. An item's record of another kind than the
/// page is for (an album's key opened as an artist) is `Missing`: the page has nothing to show for
/// it, and its rows would not parse.
pub(crate) fn run_job(work: Work, ask: impl Fn(Ask<'_>) -> MusicOutcome) -> Landing {
    let run = || -> Result<Landing, Landing> {
        Ok(match work {
            Work::Artist { rk } => answered(ask(Ask::Item(&rk)))?.metadata.first()
                .filter(|row| row.kind == "artist")
                .map_or(Landing::Missing, |row| Landing::Artist(ArtistHead::of(row))),
            Work::Album { rk } => answered(ask(Ask::Item(&rk)))?.metadata.first()
                .and_then(AlbumHead::of)
                .map_or(Landing::Missing, Landing::Album),
            Work::Albums { rk, start } => {
                let (got, rows, total) = window(answered(ask(Ask::Children(&rk, start)))?, album_row);
                Landing::Albums { start, got, rows, total }
            }
            Work::Tracks { rk, start } => {
                let (got, rows, total) = window(answered(ask(Ask::Children(&rk, start)))?, track_row);
                Landing::Tracks { start, got, rows, total }
            }
            Work::Playlist { rk } => answered(ask(Ask::Playlist(&rk)))?.metadata.first()
                .filter(|row| row.kind == "playlist")
                .map_or(Landing::Missing, |row| Landing::Playlist(PlaylistHead::of(row))),
            Work::Items { rk, start } => {
                let (got, rows, total) = window(answered(ask(Ask::Items(&rk, start)))?, track_row);
                Landing::Items { start, got, rows, total }
            }
        })
    };
    run().unwrap_or_else(|failed| failed)
}

#[cfg(test)]
#[path = "music_job_tests.rs"]
mod tests;
