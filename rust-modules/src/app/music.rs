//! Music for the app: the play request that names a track, the one audio driver it reaches, and
//! that driver's per-frame pump. `docs/music.md`, stage 2.
//!
//! A track is recognised from the Detail the page is showing, never from the play intent alone:
//! an intent carries no item type, and an episode whose streams have not landed yet has an empty
//! video codec just as a track does.
//!
//! One track plays at a time and nothing draws it yet: Play on a track starts it, Play on the
//! track that is playing stops it, Play on another replaces it, and a video start stops it. The
//! event log's `music:` lines are the only read-out.
//!
//! **Not measured on a television.** Whether the media service plays an audio-only URL at all is
//! what this wiring exists to find out.

use plx_screens::registry::PlayIntent;

/// A track the page asked to play. The locator carries the Plex token: it is handed to the driver
/// and never logged.
pub(super) struct TrackRequest {
    rk: String,
    url: String,
}

/// The track `play` names, when the page it came from is a track's own page or the album or
/// artist page that lists it. `None` for everything the video player plays.
pub(super) fn track_request(
    meta: &plx_data::stores::metadata::MetadataStore,
    play: &PlayIntent,
) -> Option<TrackRequest> {
    let rk: &str = match play {
        PlayIntent::Item { rk, .. } => &rk[..],
        PlayIntent::Movie { item, .. } => &item.rk[..],
        PlayIntent::Live { .. } => return None,
    };
    let detail = meta.view().current()?.clone();
    let part = match detail.kind.as_str() {
        "track" if detail.rk == rk => detail.part.clone(),
        "album" | "artist" => {
            let track = detail.episodes.position(rk).and_then(|i| detail.episodes.get(i))?;
            track.part.clone()
        }
        _ => return None,
    };
    // A track with no part, or on a server with no client, is still a track: it must not fall
    // through to the video route. The empty locator is refused by the driver and logged there.
    let url = match plx_plex::plex::client_for(detail.sid) {
        Some(client) if !part.is_empty() => {
            client.direct_play_url(&part, &format!("music-{rk}")).to_url()
        }
        _ => String::new(),
    };
    Some(TrackRequest { rk: rk.to_owned(), url })
}

/// Start `request`, or stop it when it is the track already playing.
pub(super) fn toggle(request: TrackRequest) {
    #[cfg(feature = "play-uri")]
    engine::toggle(request);
    #[cfg(not(feature = "play-uri"))]
    plx_base::eventlog::log(&format!(
        "music: rk={} not played: this build has no URI engine ({} byte locator dropped)",
        request.rk,
        request.url.len()
    ));
}

/// Stop whatever is playing. A video start calls this: the media service has one registration.
pub(super) fn stop() {
    #[cfg(feature = "play-uri")]
    engine::stop();
}

/// Once per frame: drain the driver's notices.
pub(super) fn pump() {
    #[cfg(feature = "play-uri")]
    engine::pump();
}

#[cfg(feature = "play-uri")]
mod engine {
    use super::TrackRequest;
    use plx_play_uri::backend::MonotonicClock;
    use plx_play_uri::music::{AudioDriver, Config, Notice, State, TrackToken};

    /// The player's IO-boundary monotonic clock behind the driver's trait, as the video URI driver
    /// takes it (the `wall` gate keeps raw clock reads out of `app/`).
    struct Clock(plx_media::player::adapter::MonotonicMs);
    impl MonotonicClock for Clock {
        fn now_ms(&self) -> u64 {
            self.0.now_ms()
        }
    }

    struct Engine {
        driver: AudioDriver,
        serial: u64,
        /// The rating key of the track the driver holds.
        current: Option<String>,
        /// The track to start once the held one's release is confirmed.
        queued: Option<TrackRequest>,
    }

    thread_local! {
        /// Main thread only, like the held feature in `content`: made on the first track, so a
        /// session that never plays music never registers with the media service for it.
        static ENGINE: std::cell::RefCell<Option<Engine>> = const { std::cell::RefCell::new(None) };
    }

    fn new_engine() -> Engine {
        Engine {
            driver: AudioDriver::new(Config {
                transport: plx_os::tv::uri::installed(),
                clock: Box::new(Clock(plx_media::player::adapter::MonotonicMs::start())),
                app_id: plx_base::paths::app_id().to_owned(),
                startup_timeout_ms: 15_000,
                release_allowance_ms: 10_000,
            }),
            serial: 0,
            current: None,
            queued: None,
        }
    }

    impl Engine {
        fn start(&mut self, request: TrackRequest) {
            self.serial += 1;
            match self.driver.start(TrackToken::new(self.serial), &request.url) {
                Ok(()) => {
                    plx_base::eventlog::log(&format!("music: rk={} requested", request.rk));
                    self.current = Some(request.rk);
                }
                Err(fault) => {
                    plx_base::eventlog::log(&format!(
                        "music: rk={} not started ({fault:?})",
                        request.rk
                    ));
                }
            }
        }

        fn toggle(&mut self, request: TrackRequest) {
            if self.driver.state() == State::Idle {
                self.start(request);
            } else if self.current.as_deref() == Some(request.rk.as_str()) && self.queued.is_none() {
                plx_base::eventlog::log(&format!("music: rk={} stopped from its page", request.rk));
                self.driver.stop();
            } else {
                // The driver holds its track until the release is confirmed: the pump starts this
                // one then.
                self.driver.stop();
                self.queued = Some(request);
            }
        }

        fn pump(&mut self) {
            for notice in self.driver.poll() {
                match notice {
                    // One line a second would drown the log: the position is not recorded.
                    Notice::Position { .. } => {}
                    Notice::Released { .. } => {
                        self.current = None;
                        plx_base::eventlog::log("music: released");
                    }
                    other => plx_base::eventlog::log(&format!("music: {other:?}")),
                }
            }
            if self.driver.state() == State::Idle {
                if let Some(next) = self.queued.take() {
                    self.start(next);
                }
            }
        }
    }

    pub(super) fn toggle(request: TrackRequest) {
        ENGINE.with(|slot| slot.borrow_mut().get_or_insert_with(new_engine).toggle(request));
    }

    pub(super) fn stop() {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow_mut().as_mut() {
                engine.queued = None;
                if engine.driver.state() != State::Idle {
                    plx_base::eventlog::log("music: stopped for a video start");
                    engine.driver.stop();
                }
            }
        });
    }

    pub(super) fn pump() {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow_mut().as_mut() {
                engine.pump();
            }
        });
    }
}
