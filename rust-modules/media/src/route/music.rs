//! A music track through the common route: the request's track form ([`TrackQueue`]) and the plan
//! branch that resolves it ([`plan`]), beside the Live TV branch in `plan::build_stream`.
//!
//! A track plays its original file through the URI engine as a source with no picture, which the
//! driver plays on no display path. The composition's qualifier says which files that covers
//! ([`OriginalQualifier::qualify_track`](super::uri_preflight::OriginalQualifier::qualify_track)).
//! No other recipe carries a track: the Feed engine has no audio-only Load, and the server's music
//! transcode waits on a read of a real server (`docs/music-plan.md`, stage 3). So a track the
//! qualifier declines, or one whose URI play has already been spent, is refused with the typed
//! reason, and a Feed handoff of it resolves to that refusal.
//!
//! **The server decides the track before its file is asked for** ([`admitted_session`]), on the session the file is asked
//! for with, as every original film the Feed engine plays is: PMS may refuse a Part nothing decided, and the TV's
//! player says no more of that than "network error".
//!
//! **A track plays from a server play queue** (`docs/music-plan.md`, stage 4): the album, artist or playlist it was
//! started from ([`TrackQueue::container`]) is asked for an audio queue (`Client::create_audio_play_queue`), in the
//! server's shuffled order when [`TrackQueue::shuffle`], and the queue's rows are the session's, so Previous, Next
//! and the end of a track step through them with the shared queue transport, and a step continues the same queue
//! (`queue_navigation::QueueContinuation`). A queue the server refuses leaves the rows the track was started among
//! as the queue, as before stage 4. An artist's Play and a Shuffle name no track: the server's queue says which
//! plays first, and the landing settles the request on it ([`super::decision`]'s `settle_track_request`).
//!
//! **Repeat is the player's, not the server's** ([`Repeat`]): the spec's `repeat` only fills a short window with
//! wraparound rows. What follows a track ([`successor`]) is decided at its end: the same track again under
//! [`Repeat::One`], the next row, and past the last row under [`Repeat::All`] the container's queue afresh.

use std::sync::Arc;

use plx_plex::plex::{QueueOf, QueueRow, ServerId};

use super::plan::{new_sess, Plan, PlayVerdict, ResolveEnv, SourceSelection};
use super::uri_preflight::{TrackRequest, UriDecline, Verdict};

/// **What the player does at the end of a track**: stop after the queue's last row, start the queue again, or
/// play the same track again. The music HUD's repeat control cycles it ([`Repeat::cycled`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    /// The next mode of the cycle a press steps through: Off, All, One, Off.
    pub fn cycled(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// The tracks a play was started among, in playing order (an album's, or the server queue's once one has landed),
/// with the album, artist or playlist they were started from and the queue's two modes. Cheap to clone, so a retry and each
/// Previous or Next carries the same rows.
#[derive(Clone)]
pub struct TrackQueue {
    rows: Arc<Vec<QueueRow>>,
    /// What the server queue is asked of; empty for none, and then the rows alone are the queue.
    container: Arc<QueueOf>,
    shuffle: bool,
    repeat: Repeat,
}

impl TrackQueue {
    /// `rows` as a queue, keeping only the music tracks with a file to play.
    pub fn new(rows: Vec<QueueRow>) -> Self {
        Self { rows: Arc::new(rows.into_iter()
            .filter(|row| row.kind == "track" && !row.rk.is_empty() && !row.part.is_empty())
            .collect()), container: Arc::new(QueueOf::Nothing), shuffle: false, repeat: Repeat::Off }
    }

    /// `rows` as the queue of the album, artist or playlist `container`, whose server queue the play asks for.
    pub fn of_container(container: QueueOf, rows: Vec<QueueRow>) -> Self {
        Self { container: Arc::new(container), ..Self::new(rows) }
    }

    /// This queue, its order shuffled or not.
    pub fn shuffled(self, shuffle: bool) -> Self {
        Self { shuffle, ..self }
    }

    /// This queue with `rows` (the server queue's window) in place of its own, its container and modes kept.
    pub(super) fn with_rows(&self, rows: &[QueueRow]) -> Self {
        let fresh = Self::new(rows.to_vec());
        if fresh.rows.is_empty() { return self.clone(); }
        Self { rows: fresh.rows, ..self.clone() }
    }

    pub fn rows(&self) -> &[QueueRow] { &self.rows }
    pub fn container(&self) -> &QueueOf { &self.container }
    pub fn shuffle(&self) -> bool { self.shuffle }
    pub fn repeat(&self) -> Repeat { self.repeat }
    pub(super) fn set_shuffle(&mut self, shuffle: bool) { self.shuffle = shuffle; }
    pub(super) fn set_repeat(&mut self, repeat: Repeat) { self.repeat = repeat; }

    /// The row of the track `(sid, rk)`, if it is one of these.
    pub fn row(&self, sid: ServerId, rk: &str) -> Option<&QueueRow> {
        self.rows.iter().find(|row| plx_plex::plex::same_item((row.sid, &row.rk), (sid, rk)))
    }
}

/// **What plays when a track ends**, from the queue's rows (the session's, in queue order), the row playing among
/// them and the queue's repeat. `None` stops: the last row with repeat off, or a playing row the rows do not hold.
#[derive(Clone)]
pub enum Successor {
    /// A row of the queue: the next one, or under [`Repeat::One`] the same one.
    Row(QueueRow),
    /// Past the last row under [`Repeat::All`]: the container's queue afresh, from where the server starts it.
    Again(TrackQueue),
}

/// See [`Successor`]. `queue` carries the modes; `rows` and `current` locate the playing row.
pub(super) fn successor(queue: &TrackQueue, rows: &[QueueRow], current: Option<usize>) -> Option<Successor> {
    let at = current?;
    if queue.repeat == Repeat::One {
        return rows.get(at).cloned().map(Successor::Row);
    }
    if let Some(next) = rows.get(at + 1) {
        return Some(Successor::Row(next.clone()));
    }
    match queue.repeat {
        Repeat::All if !queue.container.is_empty() => Some(Successor::Again(queue.clone())),
        Repeat::All => rows.first().cloned().map(Successor::Row),
        Repeat::Off | Repeat::One => None,
    }
}

impl std::fmt::Debug for Successor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Successor::Row(row) => write!(f, "Row(rk={})", row.rk),
            Successor::Again(queue) => write!(f, "Again({queue:?})"),
        }
    }
}

/// **The line above a track's title in the player**, its artist and album (`Artist · Album`): the request's
/// context, which the HUD draws as `title.kicker` (`route::ctxline_cptr`). Either alone where the other is empty.
pub(super) fn kicker(row: &QueueRow) -> String {
    [row.show_title.as_str(), row.parent_title.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{00b7} ")
}

/// Two queues are the same when they hold the same tracks in the same order, from the same container, in the same
/// modes.
impl PartialEq for TrackQueue {
    fn eq(&self, other: &Self) -> bool {
        self.container == other.container && self.shuffle == other.shuffle && self.repeat == other.repeat
            && (Arc::ptr_eq(&self.rows, &other.rows)
                || (self.rows.len() == other.rows.len()
                    && self.rows.iter().zip(other.rows.iter())
                        .all(|(a, b)| a.sid == b.sid && a.rk == b.rk && a.item_id == b.item_id)))
    }
}

impl Eq for TrackQueue {}

/// The count and modes only: a row's key and file stay out of a Debug value.
impl std::fmt::Debug for TrackQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TrackQueue({} rows", self.rows.len())?;
        if !self.container.is_empty() { write!(f, ", container")?; }
        if self.shuffle { write!(f, ", shuffle")?; }
        if self.repeat != Repeat::Off { write!(f, ", repeat {:?}", self.repeat)?; }
        write!(f, ")")
    }
}

/// The plan for the track `rk` (its file `part`, its codec `acodec`) among `queue`, from `plan`, the request's base
/// plan. A worker-side body, like the rest of `build_stream`: the server queue and the qualifier make bounded IO
/// with `off`.
///
/// **The queue first.** A step inside a queue continues it (`env.queue_continuation`, read again around the
/// track); any other play with a container asks the server for the container's audio queue ([`TrackQueue`]). The
/// track that plays is the one the server queue selects, which is `rk` whenever `rk` is named (the server's answer
/// is believed only then); an empty `rk` takes the server's choice. With no server queue the rows `queue` holds
/// are the queue and `rk` must be one of them.
pub(super) fn plan(off: &plx_base::task::OffFrame, rk: &str, part: &str, acodec: &str,
    env: &ResolveEnv, mut plan: Plan, queue: &TrackQueue) -> Plan {
    let session = new_sess(if rk.is_empty() { queue.container().key() } else { rk });
    let server = plan.client.and_then(|client| server_queue(client, env, rk, queue, &session));
    let track = match &server {
        Some(info) => info.rows.iter()
            .find(|row| row.item_id.to_string() == info.item_id)
            .filter(|row| row.kind == "track" && !row.part.is_empty())
            .cloned(),
        // No server queue: the named track among the queue's own rows, and with none named (a Shuffle the server
        // refused) the first of them, so the album's own button plays where Play would.
        None if rk.is_empty() => queue.rows().first().cloned(),
        None => queue.row(env.sid, rk).cloned(),
    };
    match server {
        Some(info) => super::plan::land_queue(&mut plan, info),
        None => plan.queue = queue.rows().to_vec(),
    }
    // The file the caller named, unless the server chose the track; an unknown track plans nothing.
    let (rk, part, acodec) = match &track {
        Some(row) if row.rk != rk || rk.is_empty() => (row.rk.as_str(), row.part.as_str(), row.acodec.as_str()),
        Some(_) => (rk, part, acodec),
        None if rk.is_empty() => return plan,
        None => (rk, part, acodec),
    };
    plan.part_id = plx_plex::plex::part_id_of(part);
    let duration_ms = track.as_ref()
        .and_then(|row| u64::try_from(row.dur_ms).ok())
        .filter(|ms| *ms > 0);
    plan.playing = Some(plx_data::metadata::PlayingItem::track(env.sid, rk, duration_ms));
    let selection = SourceSelection { server: env.sid, part_id: plan.part_id, audio_sid: 0,
        subtitle_sid: 0, audio_contract: plx_plex::plex::AudioEnhancements::NONE };
    plan.source_selection = Some(selection);
    plan.acodec = acodec.to_owned();
    let Some(client) = plan.client else { return plan };
    let refused = |mut plan: Plan, why: UriDecline| {
        plan.uri_decline = Some(why);
        plan.verdict = Some(PlayVerdict::NoQualifiedBackend);
        plan
    };
    if !env.uri_offers.original {
        // This track's one way to play failed or was refused, and nothing it left says why (the TV's player names no
        // status), so the server is asked for the file here and the event log gets its answer.
        log_the_servers_answer(client, rk, part);
        let mut plan = refused(plan, UriDecline::NotOffered);
        plan.verdict = Some(PlayVerdict::TrackUnopened);
        return plan;
    }
    let Some(port) = env.uri_preflight_port.as_ref() else {
        return refused(plan, UriDecline::NoPort);
    };
    // The queue's own session, so the queue, the decision and the file are one play to the server.
    let session = admitted_session(client, rk, session);
    let request = TrackRequest {
        selection,
        source_url: client.direct_play_url(part, &session).to_url(),
        duration_ms,
        audio_codec: acodec.to_ascii_lowercase(),
        requested_rate_permille: env.requested_rate_permille,
    };
    match port.qualify_track(off, request) {
        Verdict::Known(known) => {
            plan.sess = session;
            plan.uri_original = Some(known);
            plan.uri_source_ready = true;
            plan
        }
        Verdict::Unknown(why) | Verdict::Refused(why) => {
            close_session(client, &session);
            refused(plan, why)
        }
    }
}

/// Ask the server to direct-play `rk` on `session` ([`plx_plex::plex::Client::track_decision`]) and return the session
/// its file is to be asked for with: `session` when the server admits it, else a fresh one. A server that would convert
/// it, or gives no decision, leaves the play a session nothing was decided on, which PMS may still serve by a decision
/// of its own: this can only admit a play, never end one.
fn admitted_session(client: &plx_plex::plex::Client, rk: &str, session: String) -> String {
    let answer = client.track_decision(rk, &session, std::time::Instant::now() + DECISION_BUDGET);
    let verdict = answer.as_ref()
        .and_then(|mc| mc.metadata.first()?.media.first()?.part.first())
        .map(|part| part.decision.as_str());
    if verdict == Some("directplay") {
        return session;
    }
    // The server's own word is not quoted: only which of the three cases it was.
    crate::player::log(&format!("music: no direct-play decision for the track ({})", match (&answer, verdict) {
        (None, _) => "no answer",
        (Some(_), None | Some("")) => "none stated",
        (Some(_), Some(_)) => "it would convert",
    }));
    close_session(client, &session);
    new_sess(rk)
}

/// Close the stream slot a decision or a read of the file may have opened on a session no play will use. It is asked
/// for whatever came back, since a request whose answer was lost or late can still have opened one, and closing a
/// session the server does not hold is a 404.
fn close_session(client: &plx_plex::plex::Client, session: &str) {
    let _ = client.transcode_resource_reconciled_until(session, std::time::Instant::now() + CLOSE_BUDGET);
}

/// Read the first bytes of the track's file as its play would have, and log what the server answered by its status.
/// The plan this is asked for holds no session, so the one the file was read on is closed here: the read itself
/// opens a stream slot.
fn log_the_servers_answer(client: &plx_plex::plex::Client, rk: &str, part: &str) {
    use crate::curlio::{OpenErr, ThroughputFailure};
    let session = admitted_session(client, rk, new_sess(rk));
    let url = client.direct_play_url(part, &session).to_url();
    let read = crate::curlio::sample_throughput_result(&url, PROBE_BYTES, PROBE_BUDGET, PROBE_BUDGET);
    let answer = match read {
        Ok(_) => "it serves the file".to_owned(),
        Err(ThroughputFailure::Open(OpenErr::Status(status))) => format!("HTTP {status}"),
        Err(failure) => format!("{failure:?}"),
    };
    close_session(client, &session);
    crate::player::log(&format!("music: the track's play is spent; asked for its file, the server answers: {answer}"));
}

/// How long a play waits for the server's decision before it goes ahead without one.
const DECISION_BUDGET: std::time::Duration = std::time::Duration::from_secs(3);
/// How long closing an unused session may hold up what follows it.
const CLOSE_BUDGET: std::time::Duration = std::time::Duration::from_secs(1);
/// What [`log_the_servers_answer`] reads, and its budget for the headers and for the body, each.
const PROBE_BYTES: usize = 4 * 1024;
const PROBE_BUDGET: std::time::Duration = std::time::Duration::from_millis(1500);

/// The server queue a track plays from: the queue a step continues, else the container's audio queue. `None` when
/// the play names no container or the server refused, and the rows the track was started among stand.
fn server_queue(client: &plx_plex::plex::Client, env: &ResolveEnv, rk: &str, queue: &TrackQueue, session: &str)
    -> Option<super::decision::QueueInfo> {
    if let Some(continued) = env.queue_continuation.as_ref().filter(|c| !rk.is_empty() && c.matches(env.sid, rk)) {
        return Some(continued.refreshed(client).resolve());
    }
    if queue.container().is_empty() {
        return None;
    }
    super::decision::resolve_audio_playqueue(client, queue.container(), rk, queue.shuffle(), session, &env.machine_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::uri_preflight::{
        KnownSource, OriginalQualifier, OriginalRequest, ProductEvidence, ResolvePort, SOURCE_VERDICT_TTL,
    };
    use plx_playback_contract::uri::DisplayEvidence;

    /// The line over a track's title is its artist and album, either alone when the other is unknown.
    #[test]
    fn the_kicker_is_the_artist_and_the_album() {
        let sid = ServerId::from_raw(1);
        let with = |artist: &str, album: &str| super::kicker(&QueueRow {
            show_title: artist.into(), parent_title: album.into(), ..row(sid, "1", "track") });
        assert_eq!(with("Artist", "Album"), "Artist \u{00b7} Album");
        assert_eq!(with("Artist", ""), "Artist");
        assert_eq!(with("", "Album"), "Album");
        assert_eq!(with("", ""), "");
    }

    fn row(sid: ServerId, rk: &str, kind: &str) -> QueueRow {
        QueueRow { sid, rk: rk.into(), kind: kind.into(), title: format!("Track {rk}"),
            show_title: "Artist".into(), parent_title: "Album".into(), dur_ms: 241_000,
            part: format!("/library/parts/{rk}/1/file.flac"), acodec: "flac".into(),
            ..Default::default() }
    }

    /// A qualifier that answers every track with `verdict`, and every film with nothing.
    struct Answers(fn(&TrackRequest) -> Verdict);
    impl OriginalQualifier for Answers {
        fn qualify(&self, _: &plx_base::task::OffFrame, _: OriginalRequest) -> Verdict {
            Verdict::Unknown(UriDecline::NotCertified)
        }
        fn qualify_track(&self, _: &plx_base::task::OffFrame, request: TrackRequest) -> Verdict {
            (self.0)(&request)
        }
    }

    fn carrier(request: &TrackRequest) -> Verdict {
        Verdict::Known(KnownSource::track_carrier(request, request.source_url.clone(), SOURCE_VERDICT_TTL))
    }

    /// A port whose driver reports NO display path: a track needs none.
    fn port_without_display(answer: fn(&TrackRequest) -> Verdict) -> ResolvePort {
        ResolvePort::new(ProductEvidence::unqualified_on(DisplayEvidence::unavailable("test")),
            std::sync::Arc::new(Answers(answer)))
    }

    /// Plan the second of three tracks (and one video row the queue drops) on a registered server.
    /// The address answers no one, so the server admits nothing and the play goes ahead undecided.
    fn plan_second(tweak: impl FnOnce(&mut ResolveEnv)) -> Plan {
        let _g = plx_base::testlock::serial();
        let sid = plx_plex::plex::register_for_test("music", "127.0.0.1", 9, "token", "music");
        let queue = TrackQueue::new(vec![row(sid, "11", "track"), row(sid, "12", "track"),
            row(sid, "99", "movie"), row(sid, "13", "track")]);
        let ps = crate::route::PlaybackSession::IDLE;
        let mut env = ResolveEnv::snapshot(&ps, plx_data::stores::metadata::MetadataStore::default().view(), sid, "12");
        env.track = Some(queue);
        env.uri_preflight_port = Some(port_without_display(carrier));
        tweak(&mut env);
        let plan = super::super::plan::build_stream(&plx_base::task::OffFrame::for_test(), "12",
            "/library/parts/12/1/file.flac", "", "FLAC", &env);
        plx_plex::plex::reset_servers_for_test();
        plan
    }

    #[test]
    fn a_track_plans_its_original_file_with_no_picture_on_a_driver_with_no_display() {
        let plan = plan_second(|_| {});
        let known = plan.uri_original.as_ref().expect("the track is carried by the URI engine");
        assert!(!known.source.has_picture(), "a track's source has no picture");
        assert_eq!(known.requirements, TrackRequest::REQUIREMENTS);
        assert!(plan.uri_source_ready && plan.verdict.is_none() && plan.uri_decline.is_none());
        assert!(plan.url.is_empty(), "no Feed source is planned for a track");
        assert!(!plan.sess.is_empty(), "the direct-play URL's session is the plan's");
        let item = plan.playing.as_ref().expect("the playing item is the track's row");
        assert_eq!((item.kind.as_str(), item.rk.as_str(), item.duration_ms), ("track", "12", Some(241_000)));
        assert_eq!(plan.acodec, "FLAC");
        let selection = plan.source_selection.expect("the selection the offer is checked against");
        assert_eq!((selection.audio_sid, selection.subtitle_sid), (0, 0));
        let rows: Vec<&str> = plan.queue.iter().map(|row| row.rk.as_str()).collect();
        assert_eq!(rows, ["11", "12", "13"], "the album's tracks are the queue, the video row dropped");
        assert!(plan.pq_id.is_empty(), "a queue with no container asks the server for none");
    }

    /// A loopback server that answers each request with `answer` (a status and a body), for as long as the plan runs.
    /// Returns what `tweaked` planned for track 12 and every request line, in order.
    fn plan_against(answer: fn(&str) -> (u16, &'static str), tweak: impl FnOnce(&mut ResolveEnv)) -> (Plan, Vec<String>) {
        use std::io::{BufRead, BufReader, Write};
        let _g = plx_base::testlock::serial();
        assert!(plx_net::net::global_init());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = i32::from(listener.local_addr().unwrap().port());
        let (done, stop) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let mut lines = Vec::new();
            while matches!(stop.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                let Ok((mut socket, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                };
                socket.set_nonblocking(false).unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|n| n > 2) { header.clear(); }
                let (status, body) = answer(&line);
                let _ = write!(socket, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                lines.push(line);
            }
            lines
        });
        let sid = plx_plex::plex::register_for_test("music-ask", "127.0.0.1", port, "token", "music-ask");
        let ps = crate::route::PlaybackSession::IDLE;
        let mut env = ResolveEnv::snapshot(&ps, plx_data::stores::metadata::MetadataStore::default().view(), sid, "12");
        env.track = Some(TrackQueue::new(vec![row(sid, "11", "track"), row(sid, "12", "track")]));
        env.uri_preflight_port = Some(port_without_display(carrier));
        tweak(&mut env);
        let plan = super::super::plan::build_stream(&plx_base::task::OffFrame::for_test(), "12",
            "/library/parts/12/1/file.flac", "", "flac", &env);
        done.send(()).unwrap();
        let lines = server.join().unwrap();
        plx_plex::plex::reset_servers_for_test();
        (plan, lines)
    }

    const DIRECT: &str = r#"{"MediaContainer":{"Metadata":[{"Media":[{"Part":[{"decision":"directplay"}]}]}]}}"#;
    const CONVERT: &str = r#"{"MediaContainer":{"Metadata":[{"Media":[{"Part":[{"decision":"transcode"}]}]}]}}"#;

    fn session_of(text: &str) -> String {
        text.split("X-Plex-Session-Identifier=").nth(1)
            .map(|rest| rest.split(['&', ' ']).next().unwrap_or_default().to_owned()).unwrap_or_default()
    }

    /// **The server decides a track's direct play before its file is asked for, on the session the file is asked
    /// for with.** PMS may answer 503 to a Part nothing decided (`docs/plex-api-catalog.md` section 11), which the
    /// TV's player reports only as a network error.
    #[test]
    fn a_track_is_decided_on_the_session_its_file_is_asked_for_with() {
        let (plan, lines) = plan_against(|_| (200, DIRECT), |_| {});
        let asked: Vec<&String> = lines.iter().filter(|l| l.starts_with("GET /music/:/transcode/universal/decision?")).collect();
        assert_eq!(asked.len(), 1, "one decision: {lines:?}");
        assert!(asked[0].contains("hasMDE=1") && asked[0].contains("directPlay=1")
            && asked[0].contains("path=%2Flibrary%2Fmetadata%2F12"), "{asked:?}");
        assert_eq!(session_of(asked[0]), plan.sess, "the decided session is the plan's");
        let known = plan.uri_original.expect("the track is carried");
        let (url, _) = known.source.into_parts();
        assert_eq!(session_of(&url), plan.sess, "and the one its file is asked for with");
    }

    /// The server queue of the album a track is started from is asked for on the session the track is then decided and
    /// played on, so the three are one play to the server.
    #[test]
    fn the_queue_the_decision_and_the_file_share_a_session() {
        let (plan, lines) = plan_against(|line| if line.contains("/playQueues") { (404, "") } else { (200, DIRECT) }, |env| {
            env.machine_id = "machine".into();
            let rows = env.track.as_ref().expect("the queue").rows().to_vec();
            env.track = Some(TrackQueue::of_container(QueueOf::Item("10".into()), rows));
        });
        let queue = lines.iter().find(|l| l.contains("/playQueues")).expect("the container's queue is asked for");
        let decision = lines.iter().find(|l| l.contains("/decision?")).expect("the decision is asked");
        assert!(!plan.sess.is_empty() && plan.uri_original.is_some());
        assert_eq!(session_of(queue), plan.sess, "{lines:?}");
        assert_eq!(session_of(decision), plan.sess, "{lines:?}");
    }

    /// A server that would convert the track, or gives no decision, leaves the play as it was before it was asked:
    /// the file on a session nothing was decided on, and the undecided one's resource closed.
    #[test]
    fn a_track_the_server_does_not_admit_plays_on_a_session_of_its_own() {
        let (plan, lines) = plan_against(|_| (200, CONVERT), |_| {});
        let asked = lines.iter().find(|l| l.contains("/decision?")).expect("the decision is asked");
        assert!(plan.uri_original.is_some() && !plan.sess.is_empty());
        assert_ne!(session_of(asked), plan.sess);
        assert!(lines.iter().any(|l| l.contains("/status/sessions/close") && session_of(l) == session_of(asked)), "{lines:?}");
        let (plan, lines) = plan_against(|_| (404, ""), |_| {});
        let asked = lines.iter().find(|l| l.contains("/decision?")).expect("the decision is asked");
        assert!(lines.iter().any(|l| l.contains("/status/sessions/close") && session_of(l) == session_of(asked)),
            "a decision with no usable answer may still have opened a slot: {lines:?}");
        assert!(plan.uri_original.is_some(), "an older server with no such endpoint still plays the track");
    }

    /// A track whose URI play is spent is a file that could not be opened, whatever the server says of it now, and
    /// the server is asked for the file so the log has its answer. The session it was asked on is closed.
    #[test]
    fn a_spent_track_is_unopened_and_the_server_is_asked_why() {
        let spent = |env: &mut ResolveEnv| env.uri_offers.original = false;
        let refuse = |line: &str| if line.contains("/library/parts/") { (503, "") } else { (200, DIRECT) };
        let (plan, lines) = plan_against(refuse, spent);
        assert_eq!((plan.verdict, plan.uri_decline), (Some(PlayVerdict::TrackUnopened), Some(UriDecline::NotOffered)));
        let read = lines.iter().find(|l| l.contains("/library/parts/")).expect("the file is asked for");
        assert!(lines.iter().any(|l| l.contains("/status/sessions/close") && session_of(l) == session_of(read)), "{lines:?}");
        assert!(plan.sess.is_empty() && plan.url.is_empty());
        let serve = |line: &str| if line.contains("/library/parts/") { (200, "fLaC") } else { (200, DIRECT) };
        let (plan, _) = plan_against(serve, spent);
        assert_eq!(plan.verdict, Some(PlayVerdict::TrackUnopened));
        // A server that never decides: the file is still read, on a session that is closed all the same.
        let older = |line: &str| if line.contains("/decision") { (404, "") } else { (503, "") };
        let (_, lines) = plan_against(older, spent);
        let read = lines.iter().find(|l| l.contains("/library/parts/")).expect("the file is asked for");
        assert!(lines.iter().any(|l| l.contains("/status/sessions/close") && session_of(l) == session_of(read)), "{lines:?}");
    }

    #[test]
    fn a_track_the_qualifier_declines_is_refused_with_its_reason() {
        let plan = plan_second(|env| env.uri_preflight_port =
            Some(port_without_display(|_| Verdict::Refused(UriDecline::TrackCodec))));
        assert!(plan.uri_original.is_none() && !plan.uri_source_ready);
        assert_eq!(plan.uri_decline, Some(UriDecline::TrackCodec));
        assert_eq!(plan.verdict, Some(PlayVerdict::NoQualifiedBackend));
        assert!(plan.sess.is_empty() && plan.url.is_empty(), "a refused track holds nothing at the server");
        assert_eq!(plan.queue.len(), 3, "the queue still lands, so the next track can be chosen");
    }

    #[test]
    fn a_track_whose_uri_play_was_spent_or_has_no_port_is_refused_and_never_handed_to_feed() {
        let spent = plan_second(|env| env.uri_offers.original = false);
        assert_eq!((spent.uri_decline, spent.verdict),
            (Some(UriDecline::NotOffered), Some(PlayVerdict::TrackUnopened)));
        assert!(spent.url.is_empty(), "a Feed handoff of a track resolves to the refusal");
        let portless = plan_second(|env| env.uri_preflight_port = None);
        assert_eq!((portless.uri_decline, portless.verdict),
            (Some(UriDecline::NoPort), Some(PlayVerdict::NoQualifiedBackend)));
    }

    #[test]
    fn a_certificate_that_would_show_a_picture_is_not_a_tracks() {
        let plan = plan_second(|env| env.uri_preflight_port = Some(port_without_display(|request| {
            let mut known = KnownSource::track_carrier(request, request.source_url.clone(), SOURCE_VERDICT_TTL);
            known.source = plx_playback_contract::uri::UriSource::new(request.source_url.clone(), Vec::new());
            Verdict::Known(known)
        })));
        assert_eq!(plan.uri_decline, Some(UriDecline::CertificateMismatch));
        assert!(plan.uri_original.is_none());
    }

    #[test]
    fn a_track_at_another_speed_is_refused_before_the_qualifier() {
        let plan = plan_second(|env| env.requested_rate_permille = 1500);
        assert_eq!(plan.uri_decline, Some(UriDecline::Rate));
    }

    fn three(sid: ServerId) -> Vec<QueueRow> {
        ["1", "2", "3"].iter().map(|rk| row(sid, rk, "track")).collect()
    }

    fn after(queue: &TrackQueue, at: usize) -> Option<String> {
        match successor(queue, queue.rows(), Some(at))? {
            Successor::Row(row) => Some(row.rk),
            Successor::Again(again) => Some(format!("again {}", again.container().key())),
        }
    }

    /// **What follows a track** under each repeat: the next row; the same row under repeat one; past the last row,
    /// nothing with repeat off, the container's queue afresh under repeat all (the first row when there is no
    /// container to ask again).
    #[test]
    fn what_follows_a_track_under_each_repeat() {
        let sid = ServerId::from_raw(1);
        let mut queue = TrackQueue::of_container(QueueOf::Item("900".into()), three(sid));
        assert_eq!(after(&queue, 0).as_deref(), Some("2"));
        assert_eq!(after(&queue, 2), None, "the end of the queue with repeat off");
        queue.set_repeat(Repeat::All);
        assert_eq!(after(&queue, 1).as_deref(), Some("3"));
        assert_eq!(after(&queue, 2).as_deref(), Some("again 900"), "the container's queue afresh");
        queue.set_repeat(Repeat::One);
        assert_eq!(after(&queue, 1).as_deref(), Some("2"), "the same track again");
        assert_eq!(after(&queue, 2).as_deref(), Some("3"));
        let mut bare = TrackQueue::new(three(sid));
        bare.set_repeat(Repeat::All);
        assert_eq!(after(&bare, 2).as_deref(), Some("1"), "no container: the first row again");
        assert!(successor(&queue, queue.rows(), None).is_none(), "a playing row the rows do not hold stops");
    }

    #[test]
    fn repeat_cycles_off_all_one() {
        assert_eq!(Repeat::default(), Repeat::Off);
        assert_eq!(Repeat::Off.cycled(), Repeat::All);
        assert_eq!(Repeat::All.cycled(), Repeat::One);
        assert_eq!(Repeat::One.cycled(), Repeat::Off);
    }

    /// The server's rows replace a queue's, its container and modes kept; rows with no track to play leave it.
    #[test]
    fn a_queue_takes_the_servers_rows_and_keeps_its_modes() {
        let sid = ServerId::from_raw(1);
        let mut queue = TrackQueue::of_container(QueueOf::Item("900".into()), three(sid)).shuffled(true);
        queue.set_repeat(Repeat::All);
        let server: Vec<QueueRow> = ["3", "1"].iter().map(|rk| row(sid, rk, "track")).collect();
        let taken = queue.with_rows(&server);
        assert_eq!(taken.rows().iter().map(|r| r.rk.as_str()).collect::<Vec<_>>(), ["3", "1"]);
        assert_eq!((taken.container().key(), taken.shuffle(), taken.repeat()), ("900", true, Repeat::All));
        assert_eq!(queue.with_rows(&[]), queue, "no rows: the queue as it was");
        assert_ne!(queue.clone().shuffled(false), queue, "the modes are part of a queue's identity");
        assert_eq!(format!("{taken:?}"), "TrackQueue(2 rows, container, shuffle, repeat All)");
    }

    #[test]
    fn a_queue_keeps_only_tracks_with_a_file_and_compares_by_its_tracks() {
        let sid = ServerId::from_raw(3);
        let mut no_file = row(sid, "2", "track");
        no_file.part.clear();
        let queue = TrackQueue::new(vec![row(sid, "1", "track"), no_file, row(sid, "3", "episode")]);
        assert_eq!(queue.rows().len(), 1);
        assert!(queue.row(sid, "1").is_some() && queue.row(sid, "2").is_none());
        assert_eq!(queue, TrackQueue::new(vec![row(sid, "1", "track")]));
        assert_ne!(queue, TrackQueue::new(vec![row(sid, "1", "track"), row(sid, "4", "track")]));
        assert_eq!(format!("{queue:?}"), "TrackQueue(1 rows)", "no key or file in a Debug value");
    }
}
