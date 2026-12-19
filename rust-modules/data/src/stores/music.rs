//! The Music store: an artist's page, an album's page and a playlist's page, read from a server
//! (`docs/music-plan.md`, stages 1 and 6; the calls are `docs/pms-api.md` §11).
//!
//! It holds three pages at once, one of each kind, because an album is opened from its artist's page
//! and Back returns to it: the artist's listing is still there, unread again. Each page is one
//! item's own record and then its whole child listing (an artist's albums, an album's or a playlist's tracks), one
//! request at a time: the record, then the listing window by window ([`WINDOW`] rows each) until
//! the server has no more.
//!
//! **An artist's and an album's listing is read whole before any of it is shown.** Their rows are not in
//! the order the server sends them: an artist's albums are grouped by kind and sorted by year
//! (`music::group_albums`), an album's tracks are ordered by disc (`music::order_tracks`), and
//! §11 does not know the order of `/children`. Rows published window by window would move under
//! the viewer as later windows sorted in among them, so the rows of a window are kept aside and
//! the page publishes once, when the last window has landed. [`ArtistPage::progress`] says how far
//! that has got. Nothing bounds the listing: every album and every track is read.
//!
//! **A playlist grows** (the owner's report, 2026-12-19: "large playlists are slow to load"). Its order is
//! its own, so a later window only adds rows after the ones shown: each window is shown as it lands, the
//! page is [`MusicStatus::Ready`] from its first rows while the rest are still read, and its windows are
//! larger ([`super::music_job::PLAYLIST_WINDOW`]). A read that fails after rows are shown keeps them and
//! asks again after the hold-off, without marking the page Failed.
//!
//! The store is a machine (`data/src/AGENTS.md`). Its step starts nothing: it emits the next
//! request as a [`StoreJob::Music`](super::StoreJob::Music) with the [`ClientKey`] it decided on,
//! and the application's runner starts it. It reads no registry: which client a server holds is an
//! argument ([`ClientKeys`]), filled by the host right before the call. An answer returns through
//! the job's port into the page's own mailbox and is applied by the next pump, on the tape like
//! the Collection page's (`stores::tape`).
//!
//! A music row wears no watched mark (`docs/music-plan.md`, "What the card kinds changed"), so the
//! store takes no view-state edit and stamps no read against the view ledger. A track's plays reach
//! the server through the player's timeline (stage 5); no page here draws a count, so nothing joins.

use super::music_job::{
    music_addr, AlbumHead, ArtistHead, Landing, Mail, MusicAdapter, MusicPort, MusicReq, PlaylistHead, Work,
};
use super::Fetch;
use crate::music::{discs, group_albums, one_run, order_tracks, total_ms, AlbumGroup, AlbumKind, AlbumRow, Disc, TrackRow};
use plx_machine::job::Job;
use plx_plex::plex::{ClientKey, ClientKeys, ServerId};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

pub use super::music_job::{MusicSlot, WINDOW};

/// Frames a page waits before it asks again: after a failed read, after a launch the runner
/// refused, and while its server holds no client.
const RETRY_FRAMES: u32 = 120;

/// The item a music page is about: an artist, an album or a playlist of one server. `name` is the title shown
/// until the item's own record lands; it is never identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicRef {
    pub sid: ServerId,
    pub rk: String,
    pub name: String,
}

impl MusicRef {
    pub fn new(sid: ServerId, rk: &str, name: &str) -> Self {
        Self { sid, rk: rk.to_owned(), name: name.to_owned() }
    }

    /// The same item of the same server, whatever either side calls it.
    pub fn same_item(&self, other: &Self) -> bool {
        plx_plex::plex::same_item((self.sid, &self.rk), (other.sid, &other.rk))
    }
}

#[derive(Clone, Debug)]
pub enum MusicCmd {
    /// Open `id` as the artist's, the album's or the playlist's page. A page already open on that item is left as
    /// it is, with what it has read; one that failed asks again at once. Any other item replaces
    /// the page that slot held.
    Open { slot: MusicSlot, id: MusicRef },
    /// The page for `id` is gone. A slot that has since been opened on another item is left alone,
    /// so a page closing late cannot take a newer page's listing with it.
    Close { slot: MusicSlot, id: MusicRef },
    Reset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicStatus {
    /// Something is still to be read, and nothing has failed.
    #[default]
    Loading,
    /// The whole listing is read and has rows; for a playlist, which grows, it has rows and may still be reading.
    Ready,
    /// The whole listing is read and has none: an artist with no albums, an album or a playlist with no tracks.
    Empty,
    /// The server refused the item or does not hold it. Nothing more is asked.
    Unavailable,
    /// A read failed, or the server holds no client. The page asks again after a hold-off.
    Failed,
}

/// What the store's pages share: whose page it is and how far it has been read.
struct Reading {
    id: MusicRef,
    status: MusicStatus,
    /// The item's own record has landed.
    head_ready: bool,
    /// Server rows of the listing consumed so far, which is the next window's offset. It counts
    /// rows the server sent, kept or not, so a row that did not parse is not asked for again.
    read: usize,
    /// The listing's size as the last window stated it.
    total: usize,
    /// The whole listing has been read and published.
    complete: bool,
    /// The client the page is read through, `None` when its server held none.
    client_key: Option<ClientKey>,
    /// The store's request epoch this page was opened under: the address of its requests.
    generation: u32,
}

impl Reading {
    /// A page opened with nothing landed yet. An item with no key names nothing a server could be
    /// asked for, so its page is unavailable from the start.
    fn new(id: MusicRef, client_key: Option<ClientKey>, generation: u32) -> Self {
        let status = if id.rk.is_empty() { MusicStatus::Unavailable } else { MusicStatus::Loading };
        Self { id, status, head_ready: false, read: 0, total: 0, complete: false, client_key, generation }
    }
}

/// One piece of a page, as a landing of that page's kind carries it.
enum Piece<H, R> {
    Head(H),
    Rows { start: usize, got: usize, rows: Vec<R>, total: usize },
}

/// One of the store's page shapes, as the shared step ([`Slot`]) drives it.
trait Page: Sized {
    type Head;
    type Row;
    const SLOT: MusicSlot;

    fn loading(at: Reading) -> Self;
    fn at(&self) -> &Reading;
    fn at_mut(&mut self) -> &mut Reading;
    /// The request for the item's own record, and for the window of its listing from `start`.
    fn head_work(rk: String) -> Work;
    fn rows_work(rk: String, start: usize) -> Work;
    /// A landing of this page's kind, taken apart; `None` for another page's.
    fn piece(landing: Landing) -> Option<Piece<Self::Head, Self::Row>>;
    fn set_head(&mut self, head: Self::Head);
    /// Keep a window's rows aside until the listing is whole.
    fn keep(&mut self, rows: Vec<Self::Row>);
    /// The listing is whole: publish it in page order, and say how many rows it shows.
    fn publish(&mut self) -> usize;
    /// A page whose rows are in the server's order shows each window as it lands ([`Page::keep`] publishes),
    /// and is Ready from its first rows (the module doc, "A playlist grows").
    const GROWS: bool = false;
    /// How many rows the page shows now.
    fn shown(&self) -> usize;
}

/// An artist's page: the artist's own record and every album, grouped as the page lists them.
pub struct ArtistPage {
    at: Reading,
    /// The artist's name: the link's until the record lands.
    pub title: String,
    pub summary: String,
    pub thumb: String,
    pub art: String,
    pub genres: Vec<String>,
    pub countries: Vec<String>,
    /// The albums read so far, in the order the server sent them (see the module doc).
    pending: Vec<AlbumRow>,
    /// The artist's albums by kind, newest first. Empty until the whole listing has been read.
    pub groups: Vec<AlbumGroup>,
}

/// An album's page: the album's own record and every track, in playing order.
pub struct AlbumPage {
    at: Reading,
    /// The album's title: the link's until the record lands.
    pub title: String,
    /// The album's artist, to name and to open.
    pub artist: String,
    pub artist_rk: String,
    /// The release year, 0 when the server gave none.
    pub year: i32,
    pub kind: AlbumKind,
    pub thumb: String,
    pub art: String,
    pub summary: String,
    /// The label.
    pub studio: String,
    pub genres: Vec<String>,
    /// The tracks read so far, in the order the server sent them (see the module doc).
    pending: Vec<TrackRow>,
    /// The album's tracks in playing order. Empty until the whole listing has been read.
    pub tracks: Vec<TrackRow>,
    /// The discs of `tracks`; one entry for an album on one disc.
    pub discs: Vec<Disc>,
    /// The length of `tracks`, in milliseconds.
    pub total_ms: i64,
}

/// A playlist's page: the album's page filled another way, so a screen lists both alike. It has a title, a
/// picture and a summary; no artist, year, label or kind, and one run of tracks **in the playlist's own
/// order**, whatever album and disc each comes from.
struct PlaylistPage(AlbumPage);

/// What both pages answer about themselves.
macro_rules! page_facts {
    ($page:ty) => {
        impl $page {
            /// The item the page is about, as it was opened.
            pub fn id(&self) -> &MusicRef { &self.at.id }
            pub fn status(&self) -> MusicStatus { self.at.status }
            /// Whether the item's own record has landed: before it, an empty `thumb` or `summary`
            /// is not yet an answer.
            pub fn header_ready(&self) -> bool { self.at.head_ready }
            /// How far the listing has been read: server rows consumed, and the size the server
            /// last stated. `(0, 0)` before the first window.
            pub fn progress(&self) -> (usize, usize) { (self.at.read, self.at.total) }
        }
    };
}
page_facts!(ArtistPage);
page_facts!(AlbumPage);

impl ArtistPage {
    /// How many albums the page lists, over every group.
    pub fn album_count(&self) -> usize {
        self.groups.iter().map(|g| g.albums.len()).sum()
    }
}

impl Page for ArtistPage {
    type Head = ArtistHead;
    type Row = AlbumRow;
    const SLOT: MusicSlot = MusicSlot::Artist;

    fn loading(at: Reading) -> Self {
        Self { title: at.id.name.clone(), at, summary: String::new(), thumb: String::new(), art: String::new(),
            genres: Vec::new(), countries: Vec::new(), pending: Vec::new(), groups: Vec::new() }
    }
    fn at(&self) -> &Reading { &self.at }
    fn at_mut(&mut self) -> &mut Reading { &mut self.at }
    fn head_work(rk: String) -> Work { Work::Artist { rk } }
    fn rows_work(rk: String, start: usize) -> Work { Work::Albums { rk, start } }
    fn piece(landing: Landing) -> Option<Piece<ArtistHead, AlbumRow>> {
        match landing {
            Landing::Artist(head) => Some(Piece::Head(head)),
            Landing::Albums { start, got, rows, total } => Some(Piece::Rows { start, got, rows, total }),
            _ => None,
        }
    }
    fn set_head(&mut self, head: ArtistHead) {
        if !head.title.is_empty() { self.title = head.title; }
        (self.summary, self.thumb, self.art) = (head.summary, head.thumb, head.art);
        (self.genres, self.countries) = (head.genres, head.countries);
    }
    fn keep(&mut self, rows: Vec<AlbumRow>) { self.pending.extend(rows); }
    fn publish(&mut self) -> usize {
        self.groups = group_albums(std::mem::take(&mut self.pending));
        self.album_count()
    }
    fn shown(&self) -> usize { self.album_count() }
}

impl Page for AlbumPage {
    type Head = AlbumHead;
    type Row = TrackRow;
    const SLOT: MusicSlot = MusicSlot::Album;

    fn loading(at: Reading) -> Self {
        Self { title: at.id.name.clone(), at, artist: String::new(), artist_rk: String::new(), year: 0,
            kind: AlbumKind::Album, thumb: String::new(), art: String::new(), summary: String::new(),
            studio: String::new(), genres: Vec::new(), pending: Vec::new(), tracks: Vec::new(),
            discs: Vec::new(), total_ms: 0 }
    }
    fn at(&self) -> &Reading { &self.at }
    fn at_mut(&mut self) -> &mut Reading { &mut self.at }
    fn head_work(rk: String) -> Work { Work::Album { rk } }
    fn rows_work(rk: String, start: usize) -> Work { Work::Tracks { rk, start } }
    fn piece(landing: Landing) -> Option<Piece<AlbumHead, TrackRow>> {
        match landing {
            Landing::Album(head) => Some(Piece::Head(head)),
            Landing::Tracks { start, got, rows, total } => Some(Piece::Rows { start, got, rows, total }),
            _ => None,
        }
    }
    fn set_head(&mut self, head: AlbumHead) {
        let AlbumHead { album, summary, studio, art, genres } = head;
        if !album.title.is_empty() { self.title = album.title; }
        (self.artist, self.artist_rk, self.year, self.kind) = (album.artist, album.artist_rk, album.year, album.kind);
        (self.thumb, self.art, self.summary, self.studio, self.genres) = (album.thumb, art, summary, studio, genres);
    }
    fn keep(&mut self, rows: Vec<TrackRow>) { self.pending.extend(rows); }
    fn publish(&mut self) -> usize {
        self.tracks = order_tracks(std::mem::take(&mut self.pending));
        self.discs = discs(&self.tracks);
        self.total_ms = total_ms(&self.tracks);
        self.tracks.len()
    }
    fn shown(&self) -> usize { self.tracks.len() }
}

impl Page for PlaylistPage {
    type Head = PlaylistHead;
    type Row = TrackRow;
    const SLOT: MusicSlot = MusicSlot::Playlist;

    fn loading(at: Reading) -> Self { Self(AlbumPage::loading(at)) }
    fn at(&self) -> &Reading { &self.0.at }
    fn at_mut(&mut self) -> &mut Reading { &mut self.0.at }
    fn head_work(rk: String) -> Work { Work::Playlist { rk } }
    fn rows_work(rk: String, start: usize) -> Work { Work::Items { rk, start } }
    fn piece(landing: Landing) -> Option<Piece<PlaylistHead, TrackRow>> {
        match landing {
            Landing::Playlist(head) => Some(Piece::Head(head)),
            Landing::Items { start, got, rows, total } => Some(Piece::Rows { start, got, rows, total }),
            _ => None,
        }
    }
    fn set_head(&mut self, head: PlaylistHead) {
        if !head.title.is_empty() { self.0.title = head.title; }
        (self.0.summary, self.0.thumb) = (head.summary, head.thumb);
    }
    const GROWS: bool = true;
    /// A window's rows go straight after the ones shown: a playlist's order is the server's.
    fn keep(&mut self, rows: Vec<TrackRow>) {
        let page = &mut self.0;
        page.tracks.extend(rows);
        page.discs = one_run(&page.tracks);
        page.total_ms = total_ms(&page.tracks);
    }
    fn publish(&mut self) -> usize { self.0.tracks.len() }
    fn shown(&self) -> usize { self.0.tracks.len() }
}

/// One page's place in the store and its step: the same for every shape.
struct Slot<P> {
    current: Option<P>,
    /// Frames left before the page asks again ([`RETRY_FRAMES`]).
    retry_cd: u32,
}

impl<P> Default for Slot<P> {
    fn default() -> Self {
        Self { current: None, retry_cd: 0 }
    }
}

impl<P: Page> Slot<P> {
    /// Retire whatever this slot's page had out: the next request epoch, an empty mailbox with its
    /// claim released, and no hold-off. An answer still on its way carries the old epoch and is
    /// dropped by the take.
    fn supersede(&mut self, epoch: &mut u32, fetch: &Fetch<Mail>) {
        *epoch = epoch.checked_add(1).expect("music request epoch exhausted");
        fetch.clear();
        self.retry_cd = 0;
    }

    fn open(&mut self, id: MusicRef, keys: &ClientKeys, epoch: &mut u32, fetch: &Fetch<Mail>) -> bool {
        if let Some(page) = self.current.as_mut().filter(|page| page.at().id.same_item(&id)) {
            let at = page.at_mut();
            if at.status != MusicStatus::Failed {
                return false;
            }
            at.status = MusicStatus::Loading;
            self.retry_cd = 0;
            return true;
        }
        self.supersede(epoch, fetch);
        let client_key = keys.key(id.sid);
        self.current = Some(P::loading(Reading::new(id, client_key, *epoch)));
        true
    }

    fn close(&mut self, id: &MusicRef, epoch: &mut u32, fetch: &Fetch<Mail>) -> bool {
        if !self.current.as_ref().is_some_and(|page| page.at().id.same_item(id)) {
            return false;
        }
        self.supersede(epoch, fetch);
        self.current = None;
        true
    }

    fn reset(&mut self, epoch: &mut u32, fetch: &Fetch<Mail>) -> bool {
        self.supersede(epoch, fetch);
        self.current.take().is_some()
    }

    /// A page read through one client is read again when the registry answers with another (a
    /// retoken, a re-registration, a server that came up or went away): what one credential was
    /// shown is not what another is.
    fn refresh_if_client_changed(&mut self, keys: &ClientKeys, epoch: &mut u32, fetch: &Fetch<Mail>) -> bool {
        let Some(page) = self.current.as_ref() else { return false };
        let now = keys.key(page.at().id.sid);
        if now == page.at().client_key {
            return false;
        }
        let id = page.at().id.clone();
        self.supersede(epoch, fetch);
        self.current = Some(P::loading(Reading::new(id, now, *epoch)));
        true
    }

    /// The next request the page needs, if any: its record, then its listing from where the last
    /// window ended.
    fn work(&self) -> Option<Work> {
        let at = self.current.as_ref()?.at();
        if at.status == MusicStatus::Unavailable || at.complete {
            return None;
        }
        Some(if at.head_ready { P::rows_work(at.id.rk.clone(), at.read) } else { P::head_work(at.id.rk.clone()) })
    }

    /// One pump of this page: rebuild for a changed client, take the landing, and emit the next
    /// request as a job. `#[track_caller]` so each page's take is a call site of its own, as the
    /// landing gate's paced dump needs of a store with two mailboxes
    /// (`plx_machine::landgate::Gate::take_owed`).
    #[track_caller]
    fn pump(&mut self, adapter: &Arc<MusicAdapter>, gate: &plx_machine::landgate::Gate, keys: &ClientKeys,
            epoch: &mut u32, jobs: &mut Vec<super::StoreJob>) -> bool {
        let fetch = adapter.fetch(P::SLOT);
        let mut changed = self.refresh_if_client_changed(keys, epoch, fetch);
        if self.retry_cd > 0 {
            self.retry_cd -= 1;
        }
        let generation = self.current.as_ref().map(|page| page.at().generation);
        // A launch the runner refused never answers: back off instead of asking every frame.
        if generation.is_some_and(|generation| fetch.take_refused(generation)) {
            self.retry_cd = RETRY_FRAMES;
        }
        let reply = super::tape::take_store_landing(
            gate, super::StoreId::Music, "music", P::SLOT.ord(), fetch, |mail| mail.gen);
        if let Some(reply) = reply.filter(|reply| Some(reply.gen) == generation) {
            // A live take released the claim with the mail it took. A replay's answer comes from
            // the recording and never touched the mailbox, so the claim its request made is still
            // held: without this the page would never ask for its next window under replay.
            fetch.release_for(reply.gen);
            changed |= self.apply(reply.what);
        }
        changed | self.maybe_spawn(adapter, keys, jobs)
    }

    /// Emit the next request, if the page needs one and nothing is out: claim the mailbox and push
    /// the job. A server that holds no client has nothing to ask, so the page reads Failed and the
    /// next attempt is held off. Returns whether the page changed (only that last case does).
    fn maybe_spawn(&mut self, adapter: &Arc<MusicAdapter>, keys: &ClientKeys, jobs: &mut Vec<super::StoreJob>) -> bool {
        let fetch = adapter.fetch(P::SLOT);
        if fetch.busy() || self.retry_cd > 0 {
            return false;
        }
        let Some(work) = self.work() else { return false };
        let Some(page) = self.current.as_mut() else { return false };
        let at = page.at_mut();
        let Some(key) = keys.key(at.id.sid) else {
            self.retry_cd = RETRY_FRAMES;
            let failed = at.status != MusicStatus::Failed;
            at.status = MusicStatus::Failed;
            return failed;
        };
        fetch.claim(at.generation);
        jobs.push(super::StoreJob::Music(
            Job { addr: music_addr(at.generation), req: MusicReq { sid: at.id.sid, key, work } },
            MusicPort::of(adapter, P::SLOT),
        ));
        false
    }

    fn apply(&mut self, landing: Landing) -> bool {
        let Some(page) = self.current.as_mut() else { return false };
        match landing {
            Landing::Denied | Landing::Missing => {
                page.at_mut().status = MusicStatus::Unavailable;
                true
            }
            Landing::Transport => {
                self.retry_cd = RETRY_FRAMES;
                // A growing page keeps the rows it shows and reads on after the hold-off.
                if P::GROWS && page.shown() > 0 {
                    return false;
                }
                page.at_mut().status = MusicStatus::Failed;
                true
            }
            other => match P::piece(other) {
                // Another page's kind of answer: not something this page asked for.
                None => false,
                Some(Piece::Head(head)) => {
                    if page.at().head_ready {
                        return false;
                    }
                    page.set_head(head);
                    let at = page.at_mut();
                    at.head_ready = true;
                    at.status = MusicStatus::Loading;
                    true
                }
                Some(Piece::Rows { start, got, rows, total }) => {
                    // Windows are asked for in order, one at a time, after the record: an answer
                    // for any other offset is not the one the page is waiting for.
                    let at = page.at();
                    if !at.head_ready || at.complete || start != at.read {
                        return false;
                    }
                    page.keep(rows);
                    let at = page.at_mut();
                    at.read += got;
                    // A window of zero rows ends the listing whatever `totalSize` claimed, or a
                    // server that over-reports would be asked for the same empty offset forever.
                    at.complete = got == 0 || at.read >= total;
                    at.total = if at.complete { at.read } else { total };
                    at.status = MusicStatus::Loading;
                    if P::GROWS && page.shown() > 0 {
                        page.at_mut().status = MusicStatus::Ready;
                    }
                    if page.at().complete {
                        let shown = page.publish();
                        page.at_mut().status = if shown > 0 { MusicStatus::Ready } else { MusicStatus::Empty };
                    }
                    true
                }
            },
        }
    }
}

/// What a screen reads: the three pages, and a counter that moves when any changes.
#[derive(Clone, Copy, Default)]
pub struct MusicView<'a> {
    artist: Option<&'a ArtistPage>,
    album: Option<&'a AlbumPage>,
    playlist: Option<&'a AlbumPage>,
    revision: u64,
}

impl<'a> MusicView<'a> {
    pub fn artist(self) -> Option<&'a ArtistPage> { self.artist }
    pub fn album(self) -> Option<&'a AlbumPage> { self.album }
    /// The playlist's page, in the album's shape: its tracks in the playlist's order as one run, and no
    /// artist or year.
    pub fn playlist(self) -> Option<&'a AlbumPage> { self.playlist }
    /// The content counter: bumped whenever any page's record, rows, progress or status
    /// changes, or a page is opened, closed or rebuilt. A reader derives what it shows again when
    /// this moves.
    pub fn revision(self) -> u64 { self.revision }
}

#[derive(Default)]
struct MusicState {
    artist: Slot<ArtistPage>,
    album: Slot<AlbumPage>,
    playlist: Slot<PlaylistPage>,
    /// The request epoch. Every page opened, closed, reset or rebuilt takes the next one, across
    /// every slot, so a request's address ([`music_addr`]) names one page's one listing.
    epoch: u32,
    /// The content counter [`MusicView::revision`] reads.
    revision: u64,
    /// The requests the step asked the application to start, in order, until the owner takes them
    /// ([`MusicStore::take_jobs`]).
    jobs: Vec<super::StoreJob>,
}

impl MusicState {
    fn view(&self) -> MusicView<'_> {
        MusicView { artist: self.artist.current.as_ref(), album: self.album.current.as_ref(),
            playlist: self.playlist.current.as_ref().map(|page| &page.0), revision: self.revision }
    }

    fn run(&mut self, adapter: &MusicAdapter, cmd: MusicCmd, keys: &ClientKeys) -> bool {
        let (artist, album, playlist) =
            (adapter.fetch(MusicSlot::Artist), adapter.fetch(MusicSlot::Album), adapter.fetch(MusicSlot::Playlist));
        let epoch = &mut self.epoch;
        let changed = match cmd {
            MusicCmd::Open { slot: MusicSlot::Artist, id } => self.artist.open(id, keys, epoch, artist),
            MusicCmd::Open { slot: MusicSlot::Album, id } => self.album.open(id, keys, epoch, album),
            MusicCmd::Open { slot: MusicSlot::Playlist, id } => self.playlist.open(id, keys, epoch, playlist),
            MusicCmd::Close { slot: MusicSlot::Artist, id } => self.artist.close(&id, epoch, artist),
            MusicCmd::Close { slot: MusicSlot::Album, id } => self.album.close(&id, epoch, album),
            MusicCmd::Close { slot: MusicSlot::Playlist, id } => self.playlist.close(&id, epoch, playlist),
            // Every page, whether or not the first held one.
            MusicCmd::Reset => self.artist.reset(epoch, artist) | self.album.reset(epoch, album)
                | self.playlist.reset(epoch, playlist),
        };
        self.revision += u64::from(changed);
        changed
    }

    fn pump(&mut self, adapter: &Arc<MusicAdapter>, gate: &plx_machine::landgate::Gate, keys: &ClientKeys) -> bool {
        // Three takes, three call sites, in slot order: the order a replay supplies landings in.
        let artist = self.artist.pump(adapter, gate, keys, &mut self.epoch, &mut self.jobs);
        let album = self.album.pump(adapter, gate, keys, &mut self.epoch, &mut self.jobs);
        let playlist = self.playlist.pump(adapter, gate, keys, &mut self.epoch, &mut self.jobs);
        let changed = artist || album || playlist;
        self.revision += u64::from(changed);
        changed
    }

    #[cfg(any(test, feature = "test-support"))]
    fn generation(&self, slot: MusicSlot) -> Option<u32> {
        match slot {
            MusicSlot::Artist => self.artist.current.as_ref().map(|page| page.at.generation),
            MusicSlot::Album => self.album.current.as_ref().map(|page| page.at.generation),
            MusicSlot::Playlist => self.playlist.current.as_ref().map(|page| page.0.at.generation),
        }
    }
}

/// The physical owner of the music pages and their landing adapter. It starts no worker: its pump
/// emits the next requests as [`StoreJob`](super::StoreJob)s that its owner takes and owes to a
/// runner (`Stores::music_pump`'s caller, `Bridge::music_pump`).
pub struct MusicStore {
    state: MusicState,
    adapter: Arc<MusicAdapter>,
    notice_gen: AtomicU32,
    notice_dirty: AtomicBool,
}

impl Default for MusicStore {
    fn default() -> Self {
        Self { state: Default::default(), adapter: Arc::new(Default::default()),
            notice_gen: AtomicU32::new(0), notice_dirty: AtomicBool::new(false) }
    }
}

impl MusicStore {
    fn bump(&self) {
        self.notice_dirty.store(true, Ordering::Relaxed);
        self.notice_gen.fetch_add(1, Ordering::Relaxed);
    }
    pub fn gen(&self) -> u32 { self.notice_gen.load(Ordering::Relaxed) }
    pub fn take_notice(&self) -> Option<u32> {
        self.notice_dirty.swap(false, Ordering::Relaxed).then(|| self.gen())
    }
    pub fn view(&self) -> MusicView<'_> { self.state.view() }

    /// Run one command. `keys` is the registry's answer as of this call: an `Open` records the
    /// client its page is read through. A command emits no job (a page's request is the pump's).
    pub fn run(&mut self, cmd: MusicCmd, keys: &ClientKeys) -> bool {
        // A request still out answers into the adapter it was made from, which nobody pumps now.
        if matches!(cmd, MusicCmd::Reset) { self.adapter = Arc::new(Default::default()); }
        let changed = self.state.run(&self.adapter, cmd, keys);
        if changed { self.bump(); }
        changed
    }

    /// One pump: take each page's landing and emit the request each needs next. `keys` is the
    /// registry's answer as of this call. It does NOT start the requests it emitted: the caller
    /// takes them with [`MusicStore::take_jobs`] and hands them to a runner in the same turn (the
    /// one production caller is `Bridge::music_pump`; the application's test rigs fail a frame that
    /// ends with a job still here, `Bridge::assert_no_store_jobs_left_for_test`).
    pub fn pump(&mut self, gate: &plx_machine::landgate::Gate, keys: &ClientKeys) -> bool {
        let changed = self.state.pump(&self.adapter, gate, keys);
        if changed { self.bump(); }
        changed
    }

    /// Take the jobs the pump has emitted since the last take, in slot order.
    /// The caller OWES each one to a runner: a job dropped here is a request whose claim is never
    /// released.
    #[must_use]
    pub fn take_jobs(&mut self) -> Vec<super::StoreJob> {
        std::mem::take(&mut self.state.jobs)
    }

    /// Does the outbox hold a job nobody has taken yet?
    pub fn has_jobs(&self) -> bool {
        !self.state.jobs.is_empty()
    }

    /// The port that lands an answer into `slot`'s mailbox of THIS store's current adapter: what a
    /// job emitted now carries (`assert_fx!` compares it by adapter identity).
    pub fn music_port(&self, slot: MusicSlot) -> MusicPort {
        MusicPort::of(&self.adapter, slot)
    }

    /// The request epoch `slot`'s page was opened under, `None` when the slot is empty.
    #[cfg(any(test, feature = "test-support"))]
    pub fn generation_for_test(&self, slot: MusicSlot) -> Option<u32> { self.state.generation(slot) }
    /// Stand an artist's page as if its record and its whole listing had landed: `albums` grouped
    /// and ordered as a real landing's are. For the screens' tests, which draw a page without a
    /// runner to answer its requests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_artist_for_test(&mut self, id: MusicRef, albums: Vec<AlbumRow>) {
        self.state.artist.current = Some(installed::<ArtistPage>(id, albums));
        self.state.revision += 1;
        self.bump();
    }
    /// [`Self::install_artist_for_test`] for an album's page and its tracks. `artist` is the
    /// album's artist as its record names it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_album_for_test(&mut self, id: MusicRef, artist: &str, year: i32, tracks: Vec<TrackRow>) {
        let mut page = installed::<AlbumPage>(id, tracks);
        (page.artist, page.year) = (artist.to_owned(), year);
        self.state.album.current = Some(page);
        self.state.revision += 1;
        self.bump();
    }
    /// [`Self::install_artist_for_test`] for a playlist's page and its tracks, in the playlist's order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_playlist_for_test(&mut self, id: MusicRef, tracks: Vec<TrackRow>) {
        self.state.playlist.current = Some(installed::<PlaylistPage>(id, tracks));
        self.state.revision += 1;
        self.bump();
    }
    /// Give `slot`'s page `status`, as a failed or refused read would.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_status_for_test(&mut self, slot: MusicSlot, status: MusicStatus) {
        match slot {
            MusicSlot::Artist => if let Some(page) = &mut self.state.artist.current { page.at.status = status; },
            MusicSlot::Album => if let Some(page) = &mut self.state.album.current { page.at.status = status; },
            MusicSlot::Playlist => if let Some(page) = &mut self.state.playlist.current { page.0.at.status = status; },
        }
        self.state.revision += 1;
        self.bump();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn adapter_for_test(&self) -> Arc<MusicAdapter> { Arc::clone(&self.adapter) }
}

/// A page whose record and whole listing have landed, built the way a landing builds one.
#[cfg(any(test, feature = "test-support"))]
fn installed<P: Page>(id: MusicRef, rows: Vec<P::Row>) -> P {
    let mut page = P::loading(Reading::new(id, None, 0));
    page.keep(rows);
    let shown = page.publish();
    let at = page.at_mut();
    (at.head_ready, at.complete, at.read, at.total) = (true, true, shown, shown);
    at.status = if shown == 0 { MusicStatus::Empty } else { MusicStatus::Ready };
    page
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod tests;
