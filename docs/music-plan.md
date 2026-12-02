# Music: the plan to make it well engineered

Written 2026-11-29, after the first working slices on `music-playback` (`docs/music.md` records what
those are), and revised 2026-12-02 after the first trial on a television. This replaces that
document's stage list. Stage 0 is closed except for one log; every stage after it is still to do.

## What was decided

| Question | Answer | What it changes |
|---|---|---|
| Goal | A fork now, an upstream pull request later | Build to upstream's standard: its conventions, its evidence tiers, no fork-only debts. |
| Test equipment | A rooted LG television (OLED55BX6LB, webOS 5.6.2). No simulator at hand. | Playback is verified on the set; drawing is seen through CI captures (stage 0). |
| Seeing what is drawn | A CI job that captures simulator scenes (2026-12-02) | `.github/workflows/music-captures.yml` pushes JPEGs to `captures/<branch>`. Fork-only. |
| Upstream | Not asked now (2026-12-02). Asked when the work is done, or never: the owner may simply run this fork. | No design is waiting on the author. Decisions the plan left to him are made here, on evidence, and may be reopened if he is asked. The standard stays upstream's either way. |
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
- `play-uri/src/music.rs` (`AudioDriver`): stage 0 picked the URI engine, so its logic folds into
  `UriBackend` as an audio binding and the separate driver goes.

These stay: `SecKind::Artist`, the Music pill (`TAB_KEY_MUSIC`, `HomeTab::Music`), `SecKind::slot`,
the `browse.kind.music` and `browse.library.no_artists` messages, and `pms::listable` admitting the
music kinds.

## Rules for every stage

1. **One stage is one pull request** into the integration branch, squash-merged. The integration
   branch is `music-playback` (it already exists and its draft pull request against `main` is where
   the whole is read and CI runs); a stage is cut as `music-stage-N`. `main` stays identical to
   upstream `main`, and upstream `main` is merged into `music-playback` at the start of each stage.
   Stage 0 is the exception: it is notes and a fork-only workflow, no product code, and landed on the
   integration branch directly.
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

No product code. What each of its four questions came to:

1. **The set.** Done, 2026-12-02: an OLED55BX6LB on webOS 5.6.2 played a track from the current debug
   build. `docs/music.md`, "Tried on a set", has the table. It is the owner's report; no event log was
   pulled, so the log of one track playing is still wanted (which rung registered, what the pipeline
   said about the file).
2. **The engine.** Decided: **the URI engine, with an audio binding.** `com.webos.media` loaded and
   played an audio-only URL on the set, with no window at all, which was the one doubt about that
   route; the television's own pipeline demuxes and decodes, so no FFmpeg change is needed. The other
   candidate, audio-only through the Standard (feed) engine, needs an audio-only Starfish Load, a
   feeder with no video clock (`play-feed/src/ff.rs` treats no video stream as a fault today) and
   `flac`, `mp3`, `ogg` and `wav` demuxers in the bundled FFmpeg (`ci/build-ffmpeg.sh` ships three,
   none of them these): all of it unproven device work, against a route already heard working. The
   plan first left this to the author because the URI engine is opt-in and experimental upstream for
   video. He is not being asked now, so it is decided on the evidence; a track takes this engine
   whatever the viewer's video engine setting says. What would reopen it: a firmware that refuses the
   Load, or the author preferring the other route if this is ever offered upstream.
3. **A simulator.** Decided: a CI capture job, `.github/workflows/music-captures.yml`. On a push to the
   integration branch or a stage branch it builds the screenshots simulator, renders named scenes of
   `tests/screenshots/scenes.json` against the mock server's demo library, and force-pushes the JPEGs
   as one commit to `captures/<branch>`, where `git fetch` and the GitHub app both reach them. It
   proves layout, focus and content; it says nothing about the television's text, frame rate or
   playback. It does not re-record replay fixtures: `plxnative-rec rerecord` needs its own job when
   the first stage moves `SCREEN_SHAPES_PIN` (stage 2).
4. **The author.** Not asked, by the owner's decision of 2026-12-02 (the table above).

*Exit:* met when the capture job has published an existing screen and the log in point 1 is in hand.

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
- **The route** (`media/src/route/`): an audio-only source qualifies for the URI engine (stage 0),
  with a server transcode fallback for a codec the set cannot decode.
- **The engine work**: an audio binding in `UriBackend`, taking over what `play-uri/src/music.rs`
  proved, behind `fw-compat-reviewer`, with a `make build-bench` table if `Cargo` inputs change.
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

## Stage 7: finished, and ready for upstream if it is offered

- `README.md`, `docs/parity-gaps.md`, `docs/pms-api.md` and the player guide say what is now true;
  `docs/music.md` becomes the design record and this plan is deleted.
- A frame-rate check of the two new pages on the set (the `profile-tv` skill if anything is late).
- Read `TRADEMARKS.md` and `LICENSING.md` for what a fork build may be called.
- The owner decides then whether to ask the author. If yes: the stages are offered as separate pull
  requests, in order, without the fork-only files (`.github/workflows/music-captures.yml`, this plan),
  and each one that touches a workflow, `Cargo` input or the module layout carries the
  `make build-bench` table upstream requires, which nothing on this fork has been able to run.

## Order, and why

Stage 0 comes first because the engine choice decides how much of stage 3 is new native work. Stage 1
before stage 2 because pages are drawn from the store. Stage 3 before 4 and 5 because both hang off a
playing session. Stage 6 last because it reuses the tiles, the track table and the queue.

## Needed from the owner

1. The event log of one track playing on the set, pulled over SSH (stage 0, point 1). Not blocking
   stages 1 and 2.
2. A word to merge each stage's pull request once its evidence is in: a merge needs the owner's
   authorization.
3. Before stage 5: a guest or test profile on the set to play against, so nothing writes play counts
   to a real viewing record while it is being tested.

Given already: the television's model and firmware and the first trial (2026-12-02), the capture job
as the way to see screens, and the decision not to ask upstream yet.
