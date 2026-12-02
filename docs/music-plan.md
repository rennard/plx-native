# Music: the plan to make it well engineered

Written 2026-11-29, after the first working slices on `music-playback` (`docs/music.md` records what
those are). This replaces that document's stage list. It does not describe finished work: every stage
below is still to do.

## What was decided

| Question | Answer | What it changes |
|---|---|---|
| Goal | A fork now, an upstream pull request later | Build to upstream's standard: its conventions, its evidence tiers, no fork-only debts. |
| Test equipment | A rooted LG television. No simulator at hand. | Playback is verified on the set; drawing needs a simulator somewhere (stage 0). |
| Playback model | Full screen, like a video | Music plays through the common player, not a second engine beside it. |
| Must work | Elapsed time and seek, play counts in Plex, shuffle and repeat, playlists and search | Sets stages 3 to 6. |

The full-screen answer is the large one. The common player already owns the scrubber, the clock,
seeking, the play queue (`plex/src/plex/queue_window.rs`) and timeline reporting
(`plex/src/plex/timeline.rs`, `media/src/player/pump.rs`). Routing a track through it gets three of
the four must-haves from machinery that exists, and a music mode of the player page has a precedent in
`screens/src/player/live.rs`.

## What gets removed

The first slices were built to find out whether a track plays at all. With music in the common player,
these go:

- `src/app/music.rs`: the engine in an app-side `thread_local`, its queue, its remote-key arm in
  `app/run.rs`.
- `screens/src/now_playing.rs`, `AppArg::NowPlaying`, `ContentPanel::NowPlaying`, `MusicCmd`,
  `ContentReq::Music`, the five `browse.music.*` messages, the `now_playing` alphabet entry.
- `MusicNow` and `MetadataCmd::SetMusic` in the Metadata store.
- The show-shape borrowing in `data/src/metadata.rs`: `is_show` for an artist or album, albums as
  numbered seasons, an album as its own one season.
- `play-uri/src/music.rs` (`AudioDriver`), unless stage 0 picks the URI engine, in which case its
  logic folds into `UriBackend` as an audio binding and the separate driver still goes.

These stay: `SecKind::Artist`, the Music pill (`TAB_KEY_MUSIC`, `HomeTab::Music`), `SecKind::slot`,
the `browse.kind.music` and `browse.library.no_artists` messages, and `pms::listable` admitting the
music kinds.

## Rules for every stage

1. **One stage is one pull request** into an integration branch `music`, squash-merged. `main` stays
   identical to upstream `main`, and upstream `main` is merged into `music` at the start of each stage.
2. **Evidence is named by tier** (the `which-tier` skill). Logic: host tests in CI. Anything drawn:
   simulator captures. Playback: the television. A stage is not done on a tier that cannot see it.
3. **No ledger grows** (`ci/allow/`), no machine reads a global, starts a worker or reads a clock
   (`docs/sans-io-guide.md`).
4. **A new surface is fully declared**: `ARG_SHAPE`, `SCREEN_SHAPES`, the moved pin, re-recorded replay
   fixtures (`plxnative-rec rerecord`), a conformance mount, a fit report in every shipped language, a
   scenario in `dev/scenarios.rs` and `tests/manifest.json`.
5. **Server behaviour is read, not assumed**: each endpoint is checked against a real PMS, recorded in
   `docs/pms-api.md`, and served by `tests/mock_pms.py` from the closed alphabet.
6. **Reviews before push**: `pr-reviewer` on the combined diff, `fw-compat-reviewer` for anything
   touching FFI, linkage or `play-uri/src`, `doc-claim-auditor` after behaviour changes.
7. **Nothing writes to a real account in a test.** Timeline and scrobble work is driven against the
   mock server, and on the set under a guest profile.

## Stage 0: ground truth and a place to see drawing

No product code. Three outcomes, each written into `docs/music.md`.

1. **The set.** Record its model and webOS version. Install the current debug build and run the
   four-step trial already described (music shelf, album page, a track plays, it stops), pulling the
   event log over SSH. This says whether `com.webos.media` plays an audio-only URL at all.
2. **The engine.** Decide between the two candidates with evidence from the set:
   - *URI engine, audio binding.* The player page binds a display path anyway, so the "no window" doubt
     from `docs/music.md` largely disappears. The TV's own pipeline demuxes and decodes.
   - *Standard (feed) engine, audio only.* Needs an audio-only Starfish Load and a feeder with no video
     clock (`play-feed/src/ff.rs` treats no video stream as a fault today), plus `flac`, `mp3`, `ogg`
     and `wav` demuxers in the bundled FFmpeg (`ci/build-ffmpeg.sh` ships three, none of them these).
   The URI engine is opt-in and experimental upstream, so the preferred outcome is whichever the author
   would ship by default. That is a question for the author (item 4).
3. **A simulator.** Drawing cannot be judged, and fixtures cannot be re-recorded, without one. Either a
   cloud session with package installs allowed (it builds `make sim-linux` and runs `make check`
   locally), or a CI job that uploads simulator captures of named scenarios. Pick one and prove it by
   capturing an existing screen.
4. **The author.** Open a discussion upstream: is music welcome, and which engine and page design would
   be accepted. A reply before stage 2 saves building something that cannot land.

*Exit:* the engine is chosen with a log to show for it, a capture of an existing screen exists, and the
upstream question is asked.

## Stage 1: music as data

- **Models** (`plex/src/plex/models.rs`): artist, album and track as they are served, with the fields
  the pages need (titles up the chain, track and disc number, duration, year, the part).
- **A Music store** (`data/src/music.rs`, `data/src/stores/music.rs`, per `data/src/AGENTS.md`): an
  artist's page (albums, grouped as the server groups them) and an album's page (tracks by disc). Jobs
  out, ports back, keys handed in; registered in `ci/machines.ini`.
- **Library types** (`data/src/browse/mod.rs`): a music library lists Artists, Albums or Tracks
  (`type=8/9/10`), each with its count noun as a plural message in every language, its sorts read from
  a real server, and its rail.
- **The mock server** gains a music library.
- Remove the show-shape borrowing from `metadata.rs`.

*Exit:* host tests for the store and the parsers; `docs/pms-api.md` documents each call.

## Stage 2: artist and album pages

- **Square tiles** as a shared style in `ui/src/cards` (a `RowStyle`), used by the Library grid, the
  shelves and both pages. Not a screen-local primitive.
- **Artist page**: a `cards::Stack` page (`screens/src/CLAUDE.md`, "Building a card page"): the
  artist's header, then album shelves.
- **Album page**: art, title, artist, year, Play and Shuffle, then a track table on `TableView`
  (number, title, length), sectioned by disc.
- Full declaration of both surfaces (rule 4), including re-recorded fixtures. Pressing an artist or
  album tile opens these, never the Detail page.

*Exit:* simulator captures of both pages in English and the longest shipped language; conformance and
fit tests green; focus travel checked in the simulator.

## Stage 3: playback through the common player

- **The request names its kind.** `PlayIntent` gains a track form, so nothing infers "this is music"
  from the page on screen.
- **The route** (`media/src/route/`): an audio-only source qualifies for the engine chosen in stage 0,
  with a server transcode fallback for a codec the set cannot decode.
- **The engine work** stage 0 chose, behind `fw-compat-reviewer`, with a `make build-bench` table if
  the FFmpeg build or `Cargo` inputs change.
- **Music mode of the player page** (`screens/src/player/music.rs`, beside `live.rs`): the album art as
  the ground (`plx_ui::art_ground`), title, artist and album, the shared scrubber with time played and
  left, play and pause, previous and next. No track or subtitle menus.
- Remove everything listed under "What gets removed".

*Exit, on the television:* a FLAC, an MP3 and an AAC track each play, seek, pause and stop; BACK
returns to the album page; a video plays normally afterwards. Elapsed time and seek are done here.

## Stage 4: queue, shuffle, repeat

- An album, an artist or a playlist starts a **server play queue** of type audio, through the queue
  mechanism the player already uses.
- **Shuffle and repeat** as queue parameters, with their controls in the music HUD and their state
  shown. A track that ends is followed by the next with no page change.

*Exit:* host tests for queue order under each mode against the mock server; on the set, an album plays
through, shuffled and repeated.

## Stage 5: play counts

- Music sessions report through the existing timeline path with the right type, and scrobble at the
  server's threshold.

*Exit:* the mock server records the expected timeline sequence; on the set, under a guest profile, a
finished track raises its play count on the server.

## Stage 6: playlists and search

- **Search** draws the Artists, Albums and Tracks results it already fetches
  (`data/src/search.rs`), as shelves with the stage 2 tiles.
- **Playlists**: the audio playlists of a server, reached from the music library's header as
  Collections are from a video library's, and a playlist page that reuses the album page's track table.

*Exit:* simulator captures; a playlist plays through on the set.

## Stage 7: ready for upstream

- `README.md`, `docs/parity-gaps.md`, `docs/pms-api.md` and the player guide say what is now true;
  `docs/music.md` becomes the design record and this plan is deleted.
- A frame-rate check of the two new pages on the set (the `profile-tv` skill if anything is late).
- Read `TRADEMARKS.md` and `LICENSING.md` for what a fork build may be called.
- Offer the stages upstream as separate pull requests, in order.

## Order, and why

Stage 0 comes first because the engine choice decides how much of stage 3 is new native work. Stage 1
before stage 2 because pages are drawn from the store. Stage 3 before 4 and 5 because both hang off a
playing session. Stage 6 last because it reuses the tiles, the track table and the queue.

## Needed from the owner

1. ~~The television's model and webOS version, and the trial result from stage 0.~~ Given on
   2026-12-02 and recorded in `docs/music.md`, "Tried on a set". Still wanted: the event log of one
   track playing, pulled over SSH, for the engine decision.
2. A choice for the simulator: allow package installs for a cloud session, or accept a CI capture job.
3. Agreement to open the upstream discussion, since it is posted in the owner's name.
