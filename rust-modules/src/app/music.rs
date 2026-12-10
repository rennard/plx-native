//! Music for the app: the play request that names a track, the queue it starts, the one audio
//! driver that plays it, and that driver's per-frame pump. `docs/music.md`, stages 2 and 4.
//!
//! A track is recognised from the Detail the page is showing, never from the play intent alone:
//! an intent carries no item type, and an episode whose streams have not landed yet has an empty
//! video codec just as a track does.
//!
//! **The queue.** Play on a track of an album or artist page queues every track that page has
//! loaded, in the page's order, and starts at the pressed one; a track's own page queues that one
//! track. A track that plays to its end is followed by the next. Play on another track replaces
//! the queue, Play on the track that is playing changes nothing, and a video start stops it.
//!
//! **Now Playing.** Every accepted request presents the Now Playing sheet
//! (`screens::now_playing`), which reads the track from the Metadata store: the engine publishes
//! what it holds there whenever that changes, and the sheet's rows come back as [`command`].
//!
//! **The remote.** While a track is held and no video player is mounted, the transport keys are
//! the music's: PAUSE, PLAY and PLAY/PAUSE, STOP, and REWIND / FAST-FORWARD for the previous / next
//! track of the queue (REWIND on the first track restarts it).
//!
//! **Not measured on a television.** Whether the media service plays an audio-only URL at all is
//! what this wiring exists to find out.

use plx_screens::registry::PlayIntent;

/// One queued track. The locator carries the Plex token: it is handed to the driver and never
/// logged.
pub(super) struct Track {
    rk: String,
    url: String,
    #[cfg(feature = "play-uri")]
    title: String,
    #[cfg(feature = "play-uri")]
    dur_ms: i64,
}

/// The queue a page asked to play, and where in it to start.
pub(super) struct TrackRequest {
    tracks: Vec<Track>,
    start: usize,
}

/// The queue `play` asks for, when the page it came from is a track's own page or the album or
/// artist page that lists it. `None` for everything the video player plays.
pub(super) fn track_request(
    meta: &plx_data::stores::metadata::MetadataStore,
    play: &PlayIntent,
) -> Option<TrackRequest> {
    let rk: &str = match play {
        PlayIntent::Item { rk, .. } => &rk[..],
        PlayIntent::Movie { item, .. } => &item.rk[..],
        PlayIntent::Live { .. } => return None,
        // The album page's request names its tracks itself: nothing is read off a Detail.
        PlayIntent::Tracks { sid, tracks, start } => {
            let client = plx_plex::plex::client_for(*sid);
            let queue: Vec<Track> = tracks
                .iter()
                .map(|row| Track {
                    #[cfg(feature = "play-uri")]
                    title: row.title.clone(),
                    #[cfg(feature = "play-uri")]
                    dur_ms: row.dur_ms,
                    rk: row.rk.clone(),
                    url: match client {
                        Some(client) if !row.part.is_empty() => {
                            client.direct_play_url(&row.part, &format!("music-{}", row.rk)).to_url()
                        }
                        _ => String::new(),
                    },
                })
                .collect();
            return (*start < queue.len()).then_some(TrackRequest { tracks: queue, start: *start });
        }
    };
    let detail = meta.view().current()?.clone();
    let client = plx_plex::plex::client_for(detail.sid);
    // A track with no part, or on a server with no client, is still a track: it must not fall
    // through to the video route. Its empty locator is refused by the driver and the queue moves on.
    #[cfg_attr(not(feature = "play-uri"), allow(unused_variables))]
    let track = |rk: &str, part: &str, title: &str, dur_ms: i64| Track {
        #[cfg(feature = "play-uri")]
        title: title.to_owned(),
        #[cfg(feature = "play-uri")]
        dur_ms,
        rk: rk.to_owned(),
        url: match client {
            Some(client) if !part.is_empty() => {
                client.direct_play_url(part, &format!("music-{rk}")).to_url()
            }
            _ => String::new(),
        },
    };
    let tracks: Vec<Track> = match detail.kind.as_str() {
        "track" if detail.rk == rk => {
            vec![track(&detail.rk, &detail.part, &detail.title, detail.dur_ms)]
        }
        "album" | "artist" => detail
            .episodes
            .iter_loaded()
            .map(|(_, row)| track(&row.rk, &row.part, &row.title, row.dur_ms))
            .collect(),
        _ => return None,
    };
    let start = tracks.iter().position(|queued| queued.rk == rk)?;
    Some(TrackRequest { tracks, start })
}

/// Start `request`'s queue (or leave the queue alone when its pressed track is the one already
/// playing) and publish what is held to `meta`. True when a track is held afterwards, which is
/// when there is something for the Now Playing sheet to show.
#[cfg(feature = "play-uri")]
pub(super) fn play(
    request: TrackRequest,
    meta: &mut plx_data::stores::metadata::MetadataStore,
) -> bool {
    engine::play(request, meta)
}
#[cfg(not(feature = "play-uri"))]
pub(super) fn play(
    request: TrackRequest,
    _meta: &mut plx_data::stores::metadata::MetadataStore,
) -> bool {
    let pressed = request.tracks.get(request.start);
    plx_base::eventlog::log(&format!(
        "music: rk={} not played: this build has no URI engine ({} byte locator dropped)",
        pressed.map_or("", |track| track.rk.as_str()),
        pressed.map_or(0, |track| track.url.len())
    ));
    false
}

/// A transport row of the Now Playing sheet.
#[cfg(feature = "play-uri")]
pub(super) fn command(cmd: plx_screens::registry::MusicCmd) {
    engine::command(cmd);
}
#[cfg(not(feature = "play-uri"))]
pub(super) fn command(_cmd: plx_screens::registry::MusicCmd) {}

/// Stop whatever is playing and forget the queue. A video start calls this: the media service has
/// one registration.
pub(super) fn stop() {
    #[cfg(feature = "play-uri")]
    engine::stop();
}

/// A classified key press, offered to the music before the loop's own transport arms. True when
/// a track is held and the key was one of its transport keys, so the loop does nothing more.
#[cfg(feature = "play-uri")]
pub(super) fn transport_key(key: plx_ui::consts::Key) -> bool {
    engine::transport_key(key)
}
#[cfg(not(feature = "play-uri"))]
pub(super) fn transport_key(_key: plx_ui::consts::Key) -> bool {
    false
}

/// Once per frame: drain the driver's notices, move the queue on, and publish what is held to
/// `meta` when it changed.
#[cfg(feature = "play-uri")]
pub(super) fn pump(meta: &mut plx_data::stores::metadata::MetadataStore) {
    engine::pump(meta);
}
#[cfg(not(feature = "play-uri"))]
pub(super) fn pump(_meta: &mut plx_data::stores::metadata::MetadataStore) {}

#[cfg(feature = "play-uri")]
mod engine {
    use super::{Track, TrackRequest};
    use plx_data::metadata::MusicNow;
    use plx_data::stores::metadata::{MetadataCmd, MetadataStore};
    use plx_play_uri::backend::MonotonicClock;
    use plx_screens::registry::MusicCmd;
    use plx_play_uri::music::{AudioDriver, Config, Fault, Notice, State, TrackToken};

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
        queue: Vec<Track>,
        /// The queue position the driver holds, while it holds one.
        at: Option<usize>,
        /// The held track played to its end: its release starts the next.
        ended: bool,
        /// The queue to start once the held track's release is confirmed.
        replacement: Option<TrackRequest>,
        /// The queue position a skip asked for, started once the held track's release is confirmed.
        jump: Option<usize>,
        /// What the Metadata store was last told, so it is told only of a change.
        published: Option<MusicNow>,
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
                authorize_url: plx_media::curlio::native_credential_url_allowed,
                startup_timeout_ms: 15_000,
                release_allowance_ms: 10_000,
            }),
            serial: 0,
            queue: Vec::new(),
            at: None,
            ended: false,
            replacement: None,
            jump: None,
            published: None,
        }
    }

    impl Engine {
        /// Start the first track at or after `from` that the driver accepts. A track it refuses
        /// (no locator) is skipped; a busy driver ends the walk, and the queue with it.
        fn start_from(&mut self, from: usize) {
            self.at = None;
            self.ended = false;
            for at in from..self.queue.len() {
                self.serial += 1;
                let track = &self.queue[at];
                match self.driver.start(TrackToken::new(self.serial), &track.url) {
                    Ok(()) => {
                        plx_base::eventlog::log(&format!(
                            "music: rk={} requested ({} of {})",
                            track.rk,
                            at + 1,
                            self.queue.len()
                        ));
                        self.at = Some(at);
                        return;
                    }
                    Err(Fault::Busy) => {
                        plx_base::eventlog::log(&format!(
                            "music: rk={} not started: the driver still holds a track",
                            track.rk
                        ));
                        break;
                    }
                    Err(fault) => {
                        plx_base::eventlog::log(&format!(
                            "music: rk={} skipped ({fault:?})",
                            track.rk
                        ));
                    }
                }
            }
            self.queue.clear();
        }

        fn load(&mut self, request: TrackRequest) {
            self.queue = request.tracks;
            self.start_from(request.start);
        }

        fn play(&mut self, request: TrackRequest) {
            if self.driver.state() == State::Idle {
                self.load(request);
                return;
            }
            let pressed = request.tracks.get(request.start).map(|track| track.rk.as_str());
            let held = self.at.and_then(|at| self.queue.get(at)).map(|track| track.rk.as_str());
            if pressed == held && self.replacement.is_none() && self.jump.is_none() {
                // The playing track was pressed again: it plays on, and the caller shows the sheet.
                return;
            }
            // The driver holds its track until the release is confirmed: the pump starts this
            // queue then.
            self.replacement = Some(request);
            self.ended = false;
            self.jump = None;
            self.driver.stop();
        }

        fn stop_all(&mut self) {
            self.queue.clear();
            self.replacement = None;
            self.jump = None;
            self.ended = false;
            self.driver.stop();
        }

        fn toggle_pause(&mut self) {
            if self.driver.state() == State::Paused {
                self.driver.resume();
            } else {
                self.driver.pause();
            }
        }

        fn command(&mut self, cmd: MusicCmd) {
            match cmd {
                MusicCmd::Toggle => self.toggle_pause(),
                MusicCmd::Next => self.skip(true),
                MusicCmd::Previous => self.skip(false),
                MusicCmd::Stop => {
                    plx_base::eventlog::log("music: stopped from the Now Playing sheet");
                    self.stop_all();
                }
            }
        }

        /// What the engine holds, as the Now Playing sheet reads it.
        fn now(&self) -> Option<MusicNow> {
            let at = self.at?;
            let track = self.queue.get(at)?;
            Some(MusicNow {
                title: track.title.clone(),
                paused: self.driver.state() == State::Paused,
                at: u32::try_from(at + 1).unwrap_or(u32::MAX),
                of: u32::try_from(self.queue.len()).unwrap_or(u32::MAX),
                dur_ms: track.dur_ms,
            })
        }

        /// Tell the store what is held, when that differs from what it was last told.
        fn publish(&mut self, meta: &mut MetadataStore) {
            let now = self.now();
            if now != self.published {
                self.published = now.clone();
                meta.run(MetadataCmd::SetMusic(now));
            }
        }

        /// Move to the next or the previous track of the queue. Past the last track nothing
        /// happens; before the first, the track restarts.
        fn skip(&mut self, forward: bool) {
            let Some(at) = self.at else { return };
            if forward && at + 1 < self.queue.len() {
                self.jump = Some(at + 1);
            } else if !forward && at > 0 {
                self.jump = Some(at - 1);
            } else {
                if !forward {
                    self.driver.seek(0);
                }
                return;
            }
            self.ended = false;
            self.driver.stop();
        }

        fn transport_key(&mut self, key: plx_ui::consts::Key) -> bool {
            use plx_ui::consts::Key;
            let state = self.driver.state();
            if state == State::Idle || self.at.is_none() {
                return false;
            }
            match key {
                Key::Pause => {
                    self.driver.pause();
                }
                Key::Play => {
                    self.driver.resume();
                }
                Key::PlayPause => self.toggle_pause(),
                Key::Stop => {
                    plx_base::eventlog::log("music: stopped by the STOP key");
                    self.stop_all();
                }
                Key::Right { alt: true } => self.skip(true),
                Key::Left { alt: true } => self.skip(false),
                _ => return false,
            }
            true
        }

        fn pump(&mut self) {
            for notice in self.driver.poll() {
                match notice {
                    // One line a second would drown the log: the position is not recorded.
                    Notice::Position { .. } => {}
                    Notice::Ended { .. } => {
                        self.ended = true;
                        plx_base::eventlog::log("music: track ended");
                    }
                    Notice::Released { .. } => plx_base::eventlog::log("music: released"),
                    other => plx_base::eventlog::log(&format!("music: {other:?}")),
                }
            }
            if self.driver.state() != State::Idle {
                return;
            }
            if let Some(next) = self.replacement.take() {
                self.load(next);
            } else if let Some(target) = self.jump.take() {
                self.start_from(target);
            } else if let Some(at) = self.at.take() {
                // Only a track that played to its end is followed: a failed one ends the queue,
                // so a fault every track would meet is not walked through the whole album.
                if self.ended {
                    self.start_from(at + 1);
                } else {
                    self.queue.clear();
                }
            }
        }
    }

    pub(super) fn play(request: TrackRequest, meta: &mut MetadataStore) -> bool {
        ENGINE.with(|slot| {
            let mut slot = slot.borrow_mut();
            let engine = slot.get_or_insert_with(new_engine);
            engine.play(request);
            engine.publish(meta);
            engine.at.is_some()
        })
    }

    pub(super) fn command(cmd: MusicCmd) {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow_mut().as_mut() {
                engine.command(cmd);
            }
        });
    }

    pub(super) fn stop() {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow_mut().as_mut() {
                engine.replacement = None;
                engine.jump = None;
                engine.queue.clear();
                engine.ended = false;
                if engine.driver.state() != State::Idle {
                    plx_base::eventlog::log("music: stopped for a video start");
                    engine.driver.stop();
                }
            }
        });
    }

    pub(super) fn transport_key(key: plx_ui::consts::Key) -> bool {
        ENGINE.with(|slot| slot.borrow_mut().as_mut().is_some_and(|engine| engine.transport_key(key)))
    }

    pub(super) fn pump(meta: &mut MetadataStore) {
        ENGINE.with(|slot| {
            if let Some(engine) = slot.borrow_mut().as_mut() {
                engine.pump();
                engine.publish(meta);
            }
        });
    }
}
