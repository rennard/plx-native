# Music in this fork: design record

Status on 2026-12-09: **the first slices are written and one of them is proven: a track plays on a
television** ("Tried on a set"). Since then an artist and an album have pages of their own
(`screens/src/music/`, the plan's stage 2), which is what a music card opens now; both have
opened on a set (2026-12-18), where how they look and how fast they draw is still unchecked. Since 2026-12-10 (the plan's stage 3) a track plays on the player page through the
common route and the URI engine, drawn with `builtin:music`; the first slices' audio driver and Now
Playing sheet are gone, and nothing plays a track from another page. `docs/music-plan.md` is the plan
in force; where the stage list below and that plan disagree, the plan wins. The work is on this fork's `main` since
2026-12-09 (before that on `music-playback`, cut from upstream `main` at `f308863`). Upstream
PlxNative scopes music out (`README.md`, `docs/parity-gaps.md`); this fork adds it.

Everything under "What upstream has" was read from the source at that commit. Everything under
"Not verified" is device behaviour nobody has measured yet.

## What upstream has

**Library types.** `SecKind` in `rust-modules/data/src/browse/mod.rs` is `Movie | Show`.
`SecKind::from_wire` returns `None` for `artist`, which keeps a music library out of the strip,
the Sources panel and the grid. The type's own doc records why: a Music tab shipped once and was
removed, because an artist opened the movie detail page, which had nothing to play. It says to
re-add the variant "in the commit that builds its level".

**Two-valued assumptions.** A third `SecKind` is not a one-line change. These files index by
"movie is 0, show is 1" or list exactly two kinds:

- `data/src/browse/view.rs` (`kind_shelves`, `preferred`, several `[Movie, Show]` arrays)
- `data/src/browse/mod.rs` (`kind_offers_plays_sort` is an exhaustive match on purpose)
- `src/app/chrome.rs`, `src/app/bridge.rs`, `src/app/content.rs` (`SecKind` to pill to `HomeTab`)
- `screens/src/registry.rs` (`HomeTab`), `ui/src/widgets.rs` (`TAB_KEY_MOVIES`, `TAB_KEY_SHOWS`)
- `screens/src/library/menu.rs`, `screens/src/library/transactions.rs`,
  `screens/src/settings_library_order.rs`
- `src/dev/scenarios.rs`

**Item kinds.** `pms::listable` (`data/src/pms.rs`) admits `movie | show | season | episode`, so
albums and tracks are dropped from hub shelves. Search fetches the `music` kinds and does not
draw them (`data/src/search.rs`).

**Detail page.** The `Detail` model (`data/src/metadata.rs`) is show-shaped: `is_show` is
`kind == "show"`, `fetch_seasons` keeps `/children` rows whose kind is `season`, and
`fetch_episodes` pages a season's `/children`. PMS serves artist, album and track through the
same `/children` shape as show, season and episode.

**Playback, Standard engine.** The buffer-feed engine cannot play a track today:

- `play-feed/src/ff.rs` treats a part with no video stream as a fault
  (`DemuxFault::NoVideoStream`), and the rest of the feeder is keyed on the video stream.
- The bundled FFmpeg has only the `matroska`, `mov` and `mpegts` demuxers
  (`ci/build-ffmpeg.sh`). It has the `mp3`, `flac`, `aac`, `alac`, `opus` and `vorbis` decoders,
  but no demuxer for a bare `.mp3`, `.flac` or `.ogg` file.
- Nothing in the app opens an SDL audio device.

**Playback, URI transport.** `plx_os::tv::uri::UriMedia` is a small addressed transport to
`com.webos.media`: `open`, `call`, `poll`, `close`. `plx_play_uri::uri_protocol` already builds
the calls (`build_load`, `UriCall::{Play, Pause, Seek, Unload, Subscribe}`) and decodes the
service's events (`parse_event`: `loadCompleted`, `playing`, `paused`, `currentTime`,
`endOfStream`, `error`). `plx_play_uri::uri_lifecycle::Lifecycle` owns registration and request
correlation. The product driver on top, `UriBackend`, is bound to a video display path (ACB or
the exported window, the picture gate) and is offered a source only for a viewer who opted in.

## Engine decision

*As first made, for the slices. The plan keeps the transport and drops the separate driver: music
goes through the common player with an audio binding in `UriBackend` (`docs/music-plan.md`, stage 0
point 2 and stage 3).*

Play music through `com.webos.media`, with a **separate audio driver** beside `UriBackend` in
`plx_play_uri`, and keep it out of the video route planner.

| Option | Why not, or why |
|---|---|
| Audio-only through the Standard (feed) engine | Needs an audio-only Starfish Load, a feeder with no video clock, and new FFmpeg demuxers. All of it is device behaviour in the most delicate code in the tree. |
| Tracks through the route planner to `UriBackend` | Reuses the HUD, queue and timeline, but `route/decision.rs` and `route/plan.rs` assume a video facet throughout, and `UriBackend` presents only once a picture is shown. |
| **Separate audio driver over `UriMedia`** | Additive. The transport, the call builders, the event decoder and the registration machine already exist. The television's own pipeline demuxes and decodes, so no FFmpeg change. A fork that adds files merges upstream more easily than one that edits the planner. |

The transport has one session slot (`SessionSlot`). Music and the video URI engine therefore
cannot both hold it: starting a video stops music first.

### Tried on a set

One trial, on 2026-12-02: an LG OLED55BX6LB on webOS 5.6.2-21, rooted, running the debug package
from CI run 46271203088 of this branch, installed over SSH with `dev/install`. The evidence is the
owner's report from the sofa. No event log was pulled, so nothing here says which container or codec
the tracks were, or which rung of the registration ladder answered.

| Step | Result |
|---|---|
| Music tab lists the library's artists | Yes. Every tile reads "Movie" underneath. |
| Artist page | Opens, as the show page: albums are listed as episodes. Play on the artist responds badly. |
| OK on a track | **Plays, with sound.** |
| Now Playing sheet | Never appeared. |

So `com.webos.media/load` plays an audio-only URL with no `windowId` on webOS 5.6: the Load that
fails with error 104 for video does not fail for audio. That was the question the approach rested
on. The rest of the table is the borrowed show page and the side-engine sheet behaving as
`docs/music-plan.md` says they would, and that plan removes both; none of it is fixed in place.

### Not verified

1. Whether the same Load works on webOS 4.5, 6 and newer. One set on 5.6 is one data point.
2. Whether a Developer Mode install (not rooted) may register with `com.webos.media`.
3. Which containers and codecs each firmware's pipeline plays from a URL. The fallback for
   anything it refuses is PMS's universal music transcode to MP3.
4. Whether the television keeps playing audio while the app draws other pages.

## Stages

*Stages 1, 2 and 4 below were the first slices. All three were removed in the plan's stage 3
(2026-12-10): a track now plays through the common player. `PlayIntent::Tracks` goes to
`plx_media::route::request_track`, the route's music branch (`media/src/route/music.rs`) qualifies
the track's own file for the URI engine (`OriginalQualifier::qualify_track`; the product carries FLAC,
MP3 and AAC, `TRACK_CODECS` in `app/adapters/backends.rs`), and `UriBackend` plays a source with no
picture on no display path (`UriSource::without_picture`). The player page draws a track in its music
mode (`screens/src/player/music.rs`) with the embedded HUD package `builtin:music`.*

1. **Audio driver.** Removed. It was `play-uri/src/music.rs`'s `AudioDriver`, a second driver over
   the same `Lifecycle` and transport executor as the video driver.
2. **App wiring.** Removed. It was `src/app/music.rs`, which held the one `AudioDriver`, pumped it
   from `content::content_requests` and took a track's play ahead of the player. The Detail fetch's
   show shape for an artist and an album went with it: an artist and an album are their own kinds
   in `data/src/metadata.rs` again.
3. **Reach.** Written. `SecKind::Artist` is a library type again: a music library gets a pill
   after TV Shows (`TAB_KEY_MUSIC`, `HomeTab::Music`), its grid lists artists (`type=8`), and an
   artist opened the show-shaped page above until 2026-12-09, and its own page since. The per-type tables in `browse/view.rs` are indexed
   by `SecKind::slot`. An artist listing is refused the Plays sort, has no rail band family and
   shows no sort value. Since the plan's stage 1 the library also lists its albums (`type=9`) and
   its tracks (`type=10`) from the type menu, and each count has its own noun ("31 artists"). Since
   2026-12-18 that menu also opens from the library's header, and lists the server's audio playlists too.
4. **Now Playing.** Removed. The sheet (`screens/src/now_playing.rs`, `AppArg::NowPlaying`), its
   remote arm and the `MusicNow` value it read are gone; the player's music mode replaced them.
   What the side engine had and the common player still lacks: the remote acting on a track from
   another page. A track that ends is followed by the next since the plan's stage 4.
5. **Later.** Music in Search, playing in the background while browsing.

Stages 1 and 2 answered whether a track plays at all. Stage 3 made it reachable, and per upstream's
own lesson the Music pill must not land before something below it can play.

## Verification

- Until 2026-12-02 the cloud session this is written in could not compile, and every change went
  through the fork's CI to find out. Since the owner allowed package downloads it can: it installs
  the pinned toolchain (`rustup toolchain install`, from `rust-modules/rust-toolchain.toml`),
  fetches the crates, and with `libsdl2-dev`, `libsdl2-ttf-dev` and `libgl-dev` from apt (after an
  `apt-get update`; the image of 2026-12-09 has no `libgl1-mesa-dev`) links the application crate's
  host tests. Each new session starts from nothing and pays that once.
  Measured in one (2 cores, 7 GB): a cold `cargo check -p plx_data --tests` 46 s; a cold build of
  the application crate's test binary about two and a half minutes; `make test-crate` for the
  application, screens and machine crates 98 s once that binary existed; `make lint` 152 s and
  `make check-nodef` 25 s.
  The whole of `make check` was not run there (its notes put a run at 5 to 6 GB).
- That session runs as root, and root can write into a read-only directory, so the tests that
  stage an unwritable disk fail there: 20 in `plx_plex` (`session::persistence_tests`) and 3 in the
  application (`adapters::session`, `session_erase_retry_tests`). They pass as another user (the
  built test binary run under `nobody`). CI stays the gate for the full suite.
- Not tried there: the ARM cross-build (it needs the webOS toolchain) and `make sim-linux`. Not
  possible there: the macOS simulator and anything on the television.
- `make check-python` runs there (about ten minutes) and one of its steps cannot pass in it:
  `tools/test_abr_calibrate_plant.py` reads `git log --diff-filter=A`, which the session's shallow
  clone cannot answer. Every other step passed on 2026-12-09.
- **On this fork `Simulator CI` reports failure on every run, upstream's own commits included.** Its
  two macOS jobs are cancelled after fifteen minutes with no step run (no macOS runner takes them);
  its Linux simulator job and its Windows launcher job pass. Read the jobs, not the run's colour.
- It cannot download an Actions artifact either, so what is drawn is seen through
  `.github/workflows/music-captures.yml`: simulator scenes pushed as JPEGs to `captures/<branch>`.
- Since 2026-12-09 the work is also done in a local session on the owner's Mac, which has what the
  cloud session lacks: `make sim-macos`, the music scenes rendered with `tools/screenshots.py
  --scenes tests/screenshots/music-scenes.json`, a live walk through the simulator's remote FIFO,
  and the replay recorder (`tests/focusfp.sh --rec`). The television is still a separate step.
- Host tests can prove the route's and the player's logic and a capture can prove a layout. Neither can prove the
  points under "Not verified". Those need a television.

## Keeping the fork mergeable

- Prefer new modules to edits in upstream's large files.
- `main` carries the music work since 2026-12-09 (the owner's decision; `docs/music-plan.md`, rule
  1), so upstream is brought in by a merge and never by a fast-forward.
- The licence is GPL-3.0-or-later (`LICENSING.md`). Read `TRADEMARKS.md` before publishing a
  build under the PlxNative name; that has not been checked for this plan.
