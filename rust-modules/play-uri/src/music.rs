//! Audio-only playback of one track over `com.webos.media`.
//!
//! The video driver beside this one ([`crate::backend::UriBackend`]) is bound to a display path and
//! to the common player's attempt contract. A music track has neither a picture nor a route to
//! plan, so this driver is the small remainder: it registers, sends one `load` with no window,
//! subscribes, plays, and reports what the service says. It shares the registration and request
//! machine ([`Lifecycle`]), the call builders and the event decoder with the video driver, and the
//! same transport effect executor (`session_io`).
//!
//! One track at a time. The transport has one registration slot, which the video URI engine uses
//! too: whoever composes both must stop this driver before a video Start.
//!
//! **Nothing here has been measured on a television.** Whether the service plays an audio-only URL
//! with no `windowId` on webOS 5 and newer is the open question `docs/music.md` records; the host
//! tests below prove only this driver's own logic against a scripted bus.
//!
//! The URL is a private locator (it carries the Plex token). It is kept only until the `load` that
//! needs it has been accepted, and it is never logged or printed.

use crate::backend::MonotonicClock;
use crate::register_ladder::{self, Outcome, Step};
use crate::session_io;
use crate::uri_lifecycle::{Event as LifeEvent, Fx as LifeFx, Lifecycle, Phase};
use crate::uri_protocol::{AbrBps, Ev, MediaId, Message, Method, UriCall};
use plx_os::tv::uri::{Shape, UriMedia};
use std::collections::VecDeque;

/// What the driver is composed with. The clock is the runner's; the driver only reads its value.
pub struct Config {
    pub transport: &'static dyn UriMedia,
    pub clock: Box<dyn MonotonicClock>,
    pub app_id: String,
    /// The transport asks this of the track's URL on its own thread before the Load is sent, so
    /// a credential never leaves over a connection the app would not send it on (the video
    /// driver's guard, `backend::Config::authorize_url`).
    pub authorize_url: fn(&str) -> bool,
    /// From `start` to the service's first `playing`. Past it the start fails as timed out.
    pub startup_timeout_ms: u64,
    /// How long a close may go unconfirmed before the registration is quarantined.
    pub release_allowance_ms: u64,
}

/// The caller's name for one start. Every notice carries it, so a notice for a track the caller
/// has already moved on from is recognisably old.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TrackToken(u64);
impl TrackToken {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No track is held: a `start` is accepted.
    Idle,
    /// Started, and the service has not reported `playing` yet.
    Starting,
    Playing,
    Paused,
    /// Closing, or quarantined: nothing more is sent, and the track is held until
    /// [`Notice::Released`].
    Stopping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A track is still held (playing, or its release is not confirmed yet).
    Busy,
    /// The service refused the registration, the load, the subscription or the first play.
    Refused,
    /// No `playing` within [`Config::startup_timeout_ms`].
    TimedOut,
    /// The service reported an error for the loaded media.
    Service,
    /// The close was not confirmed. The registration stays quarantined and no later start is
    /// accepted, as for the video driver.
    ReleaseUncertain,
}

/// What [`AudioDriver::poll`] reports, in the order it happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Loaded { track: TrackToken },
    Playing { track: TrackToken },
    Paused { track: TrackToken },
    /// The service's own clock report, in milliseconds from the start of the track.
    Position { track: TrackToken, ms: u64 },
    /// Reported only once the track has played: buffering before that is startup.
    Buffering { track: TrackToken, on: bool },
    /// The track played to its end. A [`Notice::Released`] follows.
    Ended { track: TrackToken },
    Failed { track: TrackToken, fault: Fault },
    /// The registration is confirmed released: the next `start` is accepted.
    Released { track: TrackToken },
}

pub struct AudioDriver {
    config: Config,
    lifecycle: Lifecycle,
    track: Option<TrackToken>,
    url: Option<String>,
    start_deadline_ms: Option<u64>,
    subscribed: bool,
    loaded: bool,
    play_sent: bool,
    played_once: bool,
    /// What the service last reported, never what was last asked for.
    paused: bool,
    closing: bool,
    failed: bool,
    /// One outcome per registration identity this start has had refused (`register_ladder`).
    ladder: Vec<Outcome>,
    /// The identity to register as once the refused one's release is confirmed.
    reopen: Option<Shape>,
    pending: VecDeque<Notice>,
}

impl AudioDriver {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            lifecycle: Lifecycle::new(),
            track: None,
            url: None,
            start_deadline_ms: None,
            subscribed: false,
            loaded: false,
            play_sent: false,
            played_once: false,
            paused: false,
            closing: false,
            failed: false,
            ladder: Vec::new(),
            reopen: None,
            pending: VecDeque::new(),
        }
    }

    pub fn state(&self) -> State {
        if self.track.is_none() {
            State::Idle
        } else if self.closing {
            State::Stopping
        } else if !self.played_once {
            State::Starting
        } else if self.paused {
            State::Paused
        } else {
            State::Playing
        }
    }

    /// The track held, from its `start` until its [`Notice::Released`].
    pub fn track(&self) -> Option<TrackToken> {
        self.track
    }

    /// Register, load `url` and play it. Refused while another track is held: stop that one and
    /// wait for its [`Notice::Released`] first.
    pub fn start(&mut self, track: TrackToken, url: &str) -> Result<(), Fault> {
        if self.track.is_some() || !self.lifecycle.released() {
            return Err(Fault::Busy);
        }
        if url.is_empty() {
            return Err(Fault::Refused);
        }
        let now_ms = self.config.clock.now_ms();
        self.reset();
        self.track = Some(track);
        self.url = Some(url.to_owned());
        self.start_deadline_ms = Some(now_ms.saturating_add(self.config.startup_timeout_ms));
        self.lifecycle = Lifecycle::new();
        plx_base::eventlog::log("music: start");
        self.feed(LifeEvent::Open(register_ladder::first()), now_ms);
        Ok(())
    }

    /// Ask the service to pause. False when the track is not playing; the state changes only when
    /// the service reports `paused`.
    pub fn pause(&mut self) -> bool {
        self.state() == State::Playing && self.call(|media_id| UriCall::Pause { media_id })
    }

    /// Ask the service to play a paused track on.
    pub fn resume(&mut self) -> bool {
        self.state() == State::Paused && self.call(|media_id| UriCall::Play { media_id })
    }

    /// Ask the service to jump to `position_ms`. False before the media has loaded.
    pub fn seek(&mut self, position_ms: u64) -> bool {
        let position = i64::try_from(position_ms).unwrap_or(i64::MAX);
        self.loaded && self.call(|media_id| UriCall::Seek { media_id, position })
    }

    /// Unload and release. [`Notice::Released`] follows from a later `poll`; no
    /// [`Notice::Ended`] does.
    pub fn stop(&mut self) {
        let now_ms = self.config.clock.now_ms();
        self.begin_close(now_ms);
    }

    /// Drain the service's replies and return what they amount to. Call once per frame while a
    /// track is held.
    pub fn poll(&mut self) -> Vec<Notice> {
        let now_ms = self.config.clock.now_ms();
        if let Some(session) = self.lifecycle.poll_session() {
            match self.config.transport.poll(session) {
                Ok(poll) => {
                    for reply in poll.replies {
                        self.feed(LifeEvent::Reply(reply), now_ms);
                    }
                    self.feed(LifeEvent::Status { session, status: poll.close }, now_ms);
                }
                Err(_) => self.feed(LifeEvent::PollFailed { session }, now_ms),
            }
        }
        self.feed(LifeEvent::Tick { now_ms }, now_ms);
        if self.start_deadline_ms.is_some_and(|deadline| now_ms >= deadline)
            && matches!(self.lifecycle.phase(), Phase::Opening | Phase::Open)
        {
            self.fail(Fault::TimedOut);
            self.begin_close(now_ms);
        }
        self.pending.drain(..).collect()
    }

    fn reset(&mut self) {
        self.url = None;
        self.start_deadline_ms = None;
        self.subscribed = false;
        self.loaded = false;
        self.play_sent = false;
        self.played_once = false;
        self.paused = false;
        self.closing = false;
        self.failed = false;
        self.ladder.clear();
        self.reopen = None;
    }

    fn note(&mut self, make: impl FnOnce(TrackToken) -> Notice) {
        if let Some(track) = self.track {
            self.pending.push_back(make(track));
        }
    }

    /// One failure per start: the first reason is the one the caller hears.
    fn fail(&mut self, fault: Fault) {
        if self.failed {
            return;
        }
        self.failed = true;
        plx_base::eventlog::log(&format!("music: failed ({fault:?})"));
        self.note(|track| Notice::Failed { track, fault });
    }

    /// Send a call that names the loaded media. False when there is none to name, or the
    /// registration is not open.
    fn call(&mut self, make: impl FnOnce(MediaId) -> UriCall) -> bool {
        if self.closing || self.lifecycle.phase() != Phase::Open {
            return false;
        }
        let Some(media_id) = self.lifecycle.media_id().cloned() else {
            return false;
        };
        let now_ms = self.config.clock.now_ms();
        self.feed(LifeEvent::Call(make(media_id)), now_ms);
        true
    }

    fn begin_close(&mut self, now_ms: u64) {
        // A close outranks the ladder's pending retry.
        self.reopen = None;
        self.url = None;
        self.start_deadline_ms = None;
        if self.track.is_none() || self.closing {
            return;
        }
        if let Some(media_id) = self.lifecycle.media_id().cloned() {
            self.feed(LifeEvent::Call(UriCall::Unload { media_id }), now_ms);
        }
        self.closing = true;
        self.feed(
            LifeEvent::Close { now_ms, allowance_ms: self.config.release_allowance_ms },
            now_ms,
        );
    }

    /// The identity just tried was refused. When the ladder has one left, release this
    /// registration quietly and register as the next once that release is confirmed. False when
    /// every identity is spent.
    fn climb_ladder(&mut self, now_ms: u64) -> bool {
        self.ladder.push(Outcome::Refused);
        let Step::Register(next) = register_ladder::decide(&self.ladder) else {
            return false;
        };
        plx_base::eventlog::log(&format!(
            "music: registration refused; retrying as {}",
            register_ladder::label(next)
        ));
        self.reopen = Some(next);
        self.feed(
            LifeEvent::Close { now_ms, allowance_ms: self.config.release_allowance_ms },
            now_ms,
        );
        true
    }

    fn released(&mut self) {
        let track = self.track.take();
        self.reset();
        if let Some(track) = track {
            self.pending.push_back(Notice::Released { track });
        }
    }

    fn delivered(&mut self, method: Method, ok: bool, message: &Message, now_ms: u64) {
        if !ok || message.accepted() == Some(false) {
            match method {
                // Before any media exists the refusal is of the identity itself.
                Method::Register | Method::Load if self.lifecycle.media_id().is_none() => {
                    if !self.climb_ladder(now_ms) {
                        self.fail(Fault::Refused);
                        self.begin_close(now_ms);
                    }
                }
                Method::Load | Method::Subscribe => {
                    self.fail(Fault::Refused);
                    self.begin_close(now_ms);
                }
                Method::Play if !self.played_once => {
                    self.fail(Fault::Refused);
                    self.begin_close(now_ms);
                }
                // A refused pause, resume or seek changes nothing: the state the service last
                // reported stands.
                _ => {}
            }
            return;
        }
        match method {
            Method::Register => {
                let load = UriCall::Load { window_id: None, bps: AbrBps::default() };
                self.feed(LifeEvent::Call(load), now_ms);
                return;
            }
            // The URL was needed only to build the one Load payload.
            Method::Load => self.url = None,
            _ => {}
        }
        let mut finished = false;
        for event in message.events() {
            match *event {
                Ev::LoadCompleted => {
                    if !self.loaded {
                        self.loaded = true;
                        self.note(|track| Notice::Loaded { track });
                    }
                }
                Ev::Playing => {
                    if !self.played_once {
                        plx_base::eventlog::log("music: service playing");
                    }
                    self.played_once = true;
                    self.paused = false;
                    self.start_deadline_ms = None;
                    self.note(|track| Notice::Playing { track });
                }
                Ev::Paused => {
                    self.paused = true;
                    self.note(|track| Notice::Paused { track });
                }
                Ev::EndOfStream => {
                    plx_base::eventlog::log("music: end of stream");
                    self.note(|track| Notice::Ended { track });
                    finished = true;
                }
                Ev::Error => {
                    self.fail(Fault::Service);
                    finished = true;
                }
                Ev::CurrentTime => {
                    if let Some(ms) = message.position_ms().and_then(|ms| u64::try_from(ms).ok()) {
                        self.note(|track| Notice::Position { track, ms });
                    }
                }
                Ev::BufferingStart | Ev::BufferingEnd => {
                    if self.played_once {
                        let on = *event == Ev::BufferingStart;
                        self.note(|track| Notice::Buffering { track, on });
                    }
                }
                _ => {}
            }
        }
        if finished {
            self.begin_close(now_ms);
            return;
        }
        if !self.subscribed && self.lifecycle.media_id().is_some() {
            self.subscribed = self.call(|media_id| UriCall::Subscribe { media_id });
        }
        if self.loaded && !self.play_sent {
            self.play_sent = self.call(|media_id| UriCall::Play { media_id });
        }
    }

    fn feed(&mut self, first: LifeEvent, now_ms: u64) {
        let mut queue = VecDeque::from([first]);
        while let Some(event) = queue.pop_front() {
            let mut effects = Vec::new();
            self.lifecycle.step(event, &mut effects);
            for effect in effects {
                if let Some(answer) = session_io::transport_answer(
                    &effect,
                    self.config.transport,
                    self.url.as_deref().unwrap_or(""),
                    &self.config.app_id,
                    self.config.authorize_url,
                ) {
                    queue.push_back(answer);
                    continue;
                }
                match effect {
                    LifeFx::Deliver { method, ok, message } => {
                        self.delivered(method, ok, &message, now_ms);
                    }
                    LifeFx::Released => match self.reopen.take() {
                        // The refused identity's registration is released: the next one registers.
                        Some(next) => queue.push_back(LifeEvent::Open(next)),
                        None => self.released(),
                    },
                    LifeFx::Fault => {
                        self.reopen = None;
                        self.closing = true;
                        plx_base::eventlog::log(
                            "music: the media service did not confirm its release; no later track can start",
                        );
                        self.note(|track| Notice::Failed { track, fault: Fault::ReleaseUncertain });
                    }
                    // This driver never touches the video plane, so the plane effects cannot occur;
                    // the transport effects were executed above.
                    LifeFx::UnloadAcb { .. }
                    | LifeFx::AcbReleased
                    | LifeFx::AcbQuarantined(_)
                    | LifeFx::Open { .. }
                    | LifeFx::Call { .. }
                    | LifeFx::Close { .. } => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plx_os::tv::uri::{CloseStatus, RequestId, SessionId, UriPoll, UriReply};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    const URL: &str = "https://private.invalid/library/parts/9/file.flac?X-Plex-Token=SECRET";
    const T: TrackToken = TrackToken::new(1);
    const NEXT: TrackToken = TrackToken::new(2);
    const LOADED: &str = r#"{"returnValue":true,"mediaId":"m1","loadCompleted":true}"#;
    const PLAYING: &str = r#"{"returnValue":true,"mediaId":"m1","playing":true,"currentTime":123}"#;
    const PAUSED: &str = r#"{"returnValue":true,"mediaId":"m1","paused":true}"#;

    struct Clock(Arc<AtomicU64>);
    impl MonotonicClock for Clock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    struct BusState {
        session: SessionId,
        serial: u64,
        calls: Vec<(&'static str, RequestId, String)>,
        replies: VecDeque<UriReply>,
        close: CloseStatus,
        shapes: Vec<Shape>,
    }
    /// A scripted `com.webos.media`: it records what the driver sends and answers only what a
    /// test says.
    struct Bus(Mutex<BusState>);
    impl Bus {
        fn new() -> Self {
            Self(Mutex::new(BusState {
                session: SessionId::new(0),
                serial: 0,
                calls: Vec::new(),
                replies: VecDeque::new(),
                close: CloseStatus::Released,
                shapes: Vec::new(),
            }))
        }
        /// The service answers the latest `method` call (or the registration) with `payload`.
        fn say(&self, method: &'static str, payload: &str) {
            let mut state = self.0.lock().unwrap();
            let request = if method == "register" {
                RequestId::new(0)
            } else {
                state
                    .calls
                    .iter()
                    .rev()
                    .find(|(name, _, _)| *name == method)
                    .map(|(_, request, _)| *request)
                    .expect("call was sent")
            };
            let session = state.session;
            state.replies.push_back(UriReply { session, request, method, payload: payload.into(), ok: true });
        }
        /// The hub refuses the registration, and the worker confirms the release of a handle that
        /// was never made.
        fn refuse_register(&self) {
            let mut state = self.0.lock().unwrap();
            let session = state.session;
            state.replies.push_back(UriReply {
                session,
                request: RequestId::new(0),
                method: "register",
                payload: "code -1027: Invalid permissions".into(),
                ok: false,
            });
            state.close = CloseStatus::Released;
        }
        fn calls(&self, method: &str) -> usize {
            self.0.lock().unwrap().calls.iter().filter(|(name, _, _)| *name == method).count()
        }
        /// The payload of the latest `method` call.
        fn payload(&self, method: &str) -> String {
            let state = self.0.lock().unwrap();
            state
                .calls
                .iter()
                .rev()
                .find(|(name, _, _)| *name == method)
                .map(|(_, _, payload)| payload.clone())
                .expect("call was sent")
        }
        fn shapes(&self) -> Vec<Shape> {
            self.0.lock().unwrap().shapes.clone()
        }
    }
    impl UriMedia for Bus {
        fn open(&self, shape: Shape) -> Result<SessionId, String> {
            let mut state = self.0.lock().unwrap();
            state.shapes.push(shape);
            state.serial += 1;
            state.session = SessionId::new(state.serial);
            state.close = CloseStatus::Open;
            Ok(state.session)
        }
        fn call(&self, session: SessionId, request: RequestId, method: &'static str, payload: &str) -> Result<(), String> {
            let mut state = self.0.lock().unwrap();
            assert_eq!(session, state.session);
            state.calls.push((method, request, payload.into()));
            Ok(())
        }
        fn poll(&self, session: SessionId) -> Result<UriPoll, String> {
            let mut state = self.0.lock().unwrap();
            assert_eq!(session, state.session);
            let close = state.close;
            Ok(UriPoll { replies: state.replies.drain(..).collect(), close })
        }
        fn close(&self, session: SessionId) -> Result<(), String> {
            let mut state = self.0.lock().unwrap();
            assert_eq!(session, state.session);
            state.close = CloseStatus::Released;
            Ok(())
        }
    }

    struct Rig {
        driver: AudioDriver,
        clock: Arc<AtomicU64>,
        bus: &'static Bus,
    }
    impl Rig {
        fn new() -> Self {
            let clock = Arc::new(AtomicU64::new(0));
            let bus: &'static Bus = Box::leak(Box::new(Bus::new()));
            let driver = AudioDriver::new(Config {
                transport: bus,
                clock: Box::new(Clock(clock.clone())),
                app_id: "app.test".into(),
                authorize_url: |_| true,
                startup_timeout_ms: 500,
                release_allowance_ms: 100,
            });
            Self { driver, clock, bus }
        }
        /// Start `T` and take it to the service's first `playing`.
        fn playing() -> Self {
            let mut rig = Self::new();
            assert_eq!(rig.driver.start(T, URL), Ok(()));
            rig.bus.say("register", "");
            rig.driver.poll();
            rig.bus.say("load", LOADED);
            rig.driver.poll();
            rig.bus.say("play", PLAYING);
            rig.driver.poll();
            assert_eq!(rig.driver.state(), State::Playing);
            rig
        }
    }

    #[test]
    fn a_track_registers_loads_with_no_window_subscribes_and_plays() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.state(), State::Idle);
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        assert_eq!((rig.driver.state(), rig.driver.track()), (State::Starting, Some(T)));
        assert_eq!(rig.bus.shapes(), [Shape::Named]);
        assert_eq!(rig.bus.calls("load"), 0, "nothing is loaded before the registration answers");

        rig.bus.say("register", "");
        assert!(rig.driver.poll().is_empty());
        let load = rig.bus.payload("load");
        assert!(load.contains(URL), "the load carries the track's URL");
        assert!(!load.contains("windowId"), "an audio load names no window: {load}");

        rig.bus.say("load", LOADED);
        assert_eq!(rig.driver.poll(), [Notice::Loaded { track: T }]);
        assert!(rig.driver.url.is_none(), "the load consumed the private locator");
        assert_eq!((rig.bus.calls("subscribe"), rig.bus.calls("play")), (1, 1));
        assert_eq!(rig.driver.state(), State::Starting, "a sent play is not a playing track");

        rig.bus.say("play", PLAYING);
        let notices = rig.driver.poll();
        assert!(notices.contains(&Notice::Playing { track: T }), "{notices:?}");
        assert!(notices.contains(&Notice::Position { track: T, ms: 123 }), "{notices:?}");
        assert_eq!(rig.driver.state(), State::Playing);
    }

    #[test]
    fn pause_resume_and_seek_are_sent_and_the_state_follows_what_the_service_reports() {
        let mut rig = Rig::playing();
        assert!(!rig.driver.resume(), "a playing track has nothing to resume");
        assert!(rig.driver.pause());
        assert_eq!(rig.driver.state(), State::Playing, "asked is not paused");
        rig.bus.say("pause", PAUSED);
        assert_eq!(rig.driver.poll(), [Notice::Paused { track: T }]);
        assert_eq!(rig.driver.state(), State::Paused);

        assert!(!rig.driver.pause(), "a paused track cannot be paused again");
        assert!(rig.driver.resume());
        assert_eq!(rig.bus.calls("play"), 2);
        rig.bus.say("play", PLAYING);
        rig.driver.poll();
        assert_eq!(rig.driver.state(), State::Playing);

        assert!(rig.driver.seek(42_000));
        assert!(rig.bus.payload("seek").contains(r#""position":42000"#), "{}", rig.bus.payload("seek"));
        rig.bus.say("subscribe", r#"{"mediaId":"m1","currentTime":42000}"#);
        assert_eq!(rig.driver.poll(), [Notice::Position { track: T, ms: 42_000 }]);
    }

    #[test]
    fn the_end_of_the_stream_ends_the_track_releases_it_and_the_next_one_starts() {
        let mut rig = Rig::playing();
        rig.bus.say("subscribe", r#"{"mediaId":"m1","endOfStream":true}"#);
        assert_eq!(rig.driver.poll(), [Notice::Ended { track: T }]);
        assert_eq!(rig.bus.calls("unload"), 1);
        assert_eq!(rig.driver.state(), State::Stopping);
        assert_eq!(rig.driver.start(NEXT, URL), Err(Fault::Busy), "not before the release is confirmed");

        assert_eq!(rig.driver.poll(), [Notice::Released { track: T }]);
        assert_eq!((rig.driver.state(), rig.driver.track()), (State::Idle, None));
        assert_eq!(rig.driver.start(NEXT, URL), Ok(()));
        assert_eq!(rig.bus.shapes(), [Shape::Named, Shape::Named]);
        assert_eq!(rig.driver.track(), Some(NEXT));
    }

    #[test]
    fn a_stop_unloads_and_releases_without_reporting_an_end() {
        let mut rig = Rig::playing();
        rig.driver.stop();
        assert_eq!(rig.bus.calls("unload"), 1);
        assert_eq!(rig.driver.state(), State::Stopping);
        assert!(!rig.driver.pause() && !rig.driver.seek(1), "nothing is sent to a closing track");
        assert_eq!(rig.driver.poll(), [Notice::Released { track: T }]);
        assert_eq!(rig.driver.state(), State::Idle);
        rig.driver.stop();
        assert!(rig.driver.poll().is_empty(), "a stop with nothing held does nothing");
    }

    #[test]
    fn a_refused_named_registration_goes_on_as_the_anonymous_client_with_the_same_url() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        rig.bus.refuse_register();
        assert!(rig.driver.poll().is_empty(), "a retry is not a failure");
        assert_eq!(rig.bus.shapes(), [Shape::Named, Shape::Anon]);
        rig.bus.say("register", "");
        rig.driver.poll();
        assert!(rig.bus.payload("load").contains(URL));
        assert_eq!(rig.driver.state(), State::Starting);
    }

    #[test]
    fn a_refusal_of_both_identities_is_one_failure_and_a_release_and_no_third_registration() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        rig.bus.refuse_register();
        rig.driver.poll();
        rig.bus.refuse_register();
        assert_eq!(
            rig.driver.poll(),
            [Notice::Failed { track: T, fault: Fault::Refused }, Notice::Released { track: T }]
        );
        assert_eq!(rig.bus.shapes(), [Shape::Named, Shape::Anon]);
        assert_eq!(rig.driver.state(), State::Idle);
        assert!(rig.driver.url.is_none(), "a failed start does not keep the locator");
    }

    #[test]
    fn a_start_the_service_never_answers_times_out_and_releases() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        rig.clock.store(499, Ordering::Relaxed);
        assert!(rig.driver.poll().is_empty());
        rig.clock.store(500, Ordering::Relaxed);
        assert_eq!(rig.driver.poll(), [Notice::Failed { track: T, fault: Fault::TimedOut }]);
        assert_eq!(rig.driver.state(), State::Stopping);
        assert_eq!(rig.driver.poll(), [Notice::Released { track: T }]);
    }

    #[test]
    fn a_service_error_fails_the_track_once_and_releases_it() {
        let mut rig = Rig::playing();
        rig.bus.say("subscribe", r#"{"mediaId":"m1","error":{"errorCode":200,"errorText":"Audio Codec Not Supported"}}"#);
        assert_eq!(rig.driver.poll(), [Notice::Failed { track: T, fault: Fault::Service }]);
        assert_eq!(rig.driver.poll(), [Notice::Released { track: T }]);
    }

    #[test]
    fn a_second_start_is_refused_while_a_track_is_held_and_an_empty_url_is_never_opened() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.start(T, ""), Err(Fault::Refused));
        assert!(rig.bus.shapes().is_empty());
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        assert_eq!(rig.driver.start(NEXT, URL), Err(Fault::Busy));
        assert_eq!(rig.driver.track(), Some(T));
    }

    #[test]
    fn buffering_is_reported_only_once_the_track_has_played() {
        let mut rig = Rig::new();
        assert_eq!(rig.driver.start(T, URL), Ok(()));
        rig.bus.say("register", "");
        rig.driver.poll();
        rig.bus.say("load", LOADED);
        rig.driver.poll();
        rig.bus.say("subscribe", r#"{"mediaId":"m1","bufferingStart":true}"#);
        assert!(rig.driver.poll().is_empty(), "buffering before the first playing is startup");
        rig.bus.say("play", PLAYING);
        rig.driver.poll();
        rig.bus.say("subscribe", r#"{"mediaId":"m1","bufferingStart":true}"#);
        assert_eq!(rig.driver.poll(), [Notice::Buffering { track: T, on: true }]);
    }
}
