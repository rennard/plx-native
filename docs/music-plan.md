# Music: the plan to make it well engineered

Written 2026-11-29, after the first working slices on `music-playback` (`docs/music.md` records what
those are), revised 2026-12-02 after the first trial on a television and 2026-12-09 when the work
moved to `main` and stage 2's pages were written. This replaces that document's stage list. Stage 0
is closed except for one log; stage 1 is written and waits on its exit's one read of a real server;
stage 2 is written and its exit is met in the simulator, with three things left that the work
itself cannot close ("What is left of stage 2"); stage 3
is written (the route, the audio binding, the music mode, the removals: "Where stage 3 stands") and
its television exit is still owed; stages 4 (queue, shuffle, repeat) and 5 (play counts) are written and
host-tested and wait on the set and a guest profile; stage 6 on is still to do.

## What was decided

| Question | Answer | What it changes |
|---|---|---|
| Goal | A fork now, an upstream pull request later | Build to upstream's standard: its conventions, its evidence tiers, no fork-only debts. |
| Test equipment | A rooted LG television (OLED55BX6LB, webOS 5.6.2). Until 2026-12-09 no simulator at hand; since then the owner's Mac, which builds and runs the macOS simulator (`make sim-macos`). | Playback is verified on the set. Drawing was seen through CI captures (stage 0) and is now also rendered and walked locally. |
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
- `screens/src/now_playing.rs`, `AppArg::NowPlaying`, `ContentPanel::NowPlaying`, the sheet's
  `MusicCmd` (`screens/src/registry.rs`; the Music store's enum of the same name in
  `data/src/stores/music.rs` stays), `ContentReq::Music`, the sheet's five messages
  (`browse.music.now_playing`, `.pause`, `.next`, `.previous`, `.stop`; the pages' five stay), the
  `now_playing` alphabet entry.
- `MusicNow` and `MetadataCmd::SetMusic` in the Metadata store.
- The show-shape borrowing in `data/src/metadata.rs`: `is_show` for an artist or album, albums as
  numbered seasons, an album as its own one season.
- `play-uri/src/music.rs` (`AudioDriver`): stage 0 picked the URI engine, so its logic folds into
  `UriBackend` as an audio binding and the separate driver goes.

These stay: `SecKind::Artist`, the Music pill (`TAB_KEY_MUSIC`, `HomeTab::Music`), `SecKind::slot`,
the `browse.kind.music` and `browse.library.no_artists` messages, and `pms::listable` admitting the
music kinds.

## Rules for every stage

1. **Work is committed to this fork's `main`.** The owner decided it on 2026-12-09: `music-playback`
   was merged into `main` (a fast-forward, which closed its draft pull request #1 as merged) and
   stages 2 and 3 are written on `main` itself, where `CI` and `Simulator CI` run on every push and
   the capture job publishes to `captures/main`. This is the owner's exception, for this fork, to
   `AGENTS.md`'s "main takes squash merges only": that rule keeps upstream's trunk readable, and this
   trunk is the fork's working line. What it costs: `main` is no longer identical to upstream `main`,
   so upstream is brought in by a merge, at the start of each stage, and never by a fast-forward. A
   stage is still one unit with its own exit, and a stage's commits stay separable so that stage 7
   can offer them upstream stage by stage. Before that the rule said one stage was one pull request
   (`music-stage-N`, squash-merged), then, from 2026-12-02, that work landed on `music-playback`.
2. **Evidence is named by tier** (the `which-tier` skill). Logic: host tests in CI. Anything drawn:
   simulator captures. Playback: the television. A stage is not done on a tier that cannot see it.
3. **No ledger grows** (`ci/allow/`), no machine reads a global, starts a worker or reads a clock
   (`docs/sans-io-guide.md`).
4. **A new surface is fully declared**: `ARG_SHAPE`, `SCREEN_SHAPES`, the moved pin, re-recorded replay
   fixtures (`plxnative-rec rerecord`), a conformance mount, a fit report in every shipped language, a
   scenario in `dev/scenarios.rs` and `tests/manifest.json`, and for a page a sample in the registry's
   page census (`every_page_arg`) with its namespace in the replay alphabet's id pattern
   (`tests/fixtures/replay/ALPHABET.json`).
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
   playback. It does not re-record replay fixtures. Stage 2 moved `SCREEN_SHAPES_PIN`, and the two
   current anchors were re-recorded on the owner's Mac (`tests/focusfp.sh --rec --only 12,13`, then
   `plxnative-rec rerecord`), so no job is owed for it.
4. **The author.** Not asked, by the owner's decision of 2026-12-02 (the table above).

*Exit:* the capture job published three existing screens on 2026-12-02 (`captures/music-playback`:
the library grid, a film's page, search). What is left is the log in point 1.

The first runs of that job found a gap worth knowing about. At the fork point every scene failed after
it had rendered: the app asks each server for `/media/providers` at boot (the Live TV probe), the mock
answers that only with its Live TV fixture on, and `tools/screenshots.py` refuses a capture whose mock
met a path it does not know. The mock now answers it with no Live TV provider. Whether upstream's own
`make screenshots` fails the same way was not checked.

## Stage 1: music as data

On `main` since 2026-12-09 (rule 1; it was written on `music-stage-1` and `music-playback`). Written means "in the
branch with its host tests". Nothing in this stage adds a page or a player, but two parts of it change
what the existing screens show; both were first seen in the captures of 2026-12-02 (below), and
neither on a television. The
Music store changes nothing a viewer sees: no screen sends it a command until stage 2.

| Part | State |
|---|---|
| **The mock server** gains a music library: `tests/mock_pms.py --music`, section 4, three artists at fixed ratingKeys. Off by default, so no generated byte moves. | Written. |
| **The calls**, in `docs/pms-api.md` section 11. | Written, and marked there as NOT read from a server. Four calls have a television's evidence; the field sets are assumed. |
| **Models** (`plex/src/plex/models.rs`): a track's own performer and album year, an album's `Format` and `Subformat`. The rest of an artist, album or track was already on the common row. | Written. |
| **Rows** (`data/src/music.rs`): album and track rows, an album's kind, an artist's albums grouped by kind and newest first, an album's tracks by disc. Pure. | Written. |
| **A Music store** (`data/src/stores/music.rs` and `music_job.rs`, per `data/src/AGENTS.md`): an artist's page and an album's page. Jobs out, ports back, keys handed in, on the tape like Collection; the runner's launch, the Bridge's pump and drain, `Stores::take_jobs_of`; the two reads in `plex/src/plex/music.rs`. | Written. See "What the Music store is". |
| **Card kinds** (`data/src/pms.rs`): an artist, an album and a track are kinds of their own (`KIND_ARTIST`, `KIND_ALBUM`, `KIND_TRACK`). `parse_item` mapped every kind it did not know to `0`, the movie, which is why a music tile on the set read "Movie". | Written. See "What the card kinds changed". |
| **Library types** (`data/src/browse/mod.rs`): a music library lists Artists, Albums or Tracks (`type=8/9/10`), each with its title, its count noun as a plural message and its empty read-out in every language. Its sorts are taken from `Meta.Type[].Sort[]`, as for every other type. | Written, without a rail for albums and tracks. See "What the library types left open". |

### What the card kinds changed

A music row is no longer a movie to anything that asks. In the order a viewer would meet it:

- The kind word under a tile is gone: an artist, an album or a track is captioned with its title and
  no "Movie".
- As a card it wears no watched or unwatched mark and no resume bar, whatever play counts the server
  sends. Play counts are read from the wire by `data/src/music.rs`, for the pages of stage 2.
- A track's tile shows its cover (its own thumb, then its album's), not its artist's photograph.
- **A music card has no hold menu.** `item_menu::has_actions` refuses it, as it refuses a collection:
  every row that menu builds is worded for video ("Go to Movie", "Mark as Watched", the Watchlist).
  Until now a hold opened that video menu on a music tile. Music rows of its own are stage 2's (the
  pages) and stage 4's (the queue).
- A press that asks to PLAY a music card (Home's hero, a Continue Watching card) no longer takes the
  movie's arm, which handed a track to the video player. It takes the show's (`activate_card`): the
  item's page is requested and what Play does is decided when that lands (`menu_play_tick`). What it
  then does for an artist, an album or a track has not been traced or pressed on a set. Since stage 2
  a music card opens its own page instead (`activate_card` → `music_content_arg`), and since stage 3 a
  track's Play names its kind (`PlayIntent::Tracks`), from the album's page and from a track's own
  Detail page alike.

Since stage 2 a music row is a square cover in the Library's grid (a track is a row of a list since stage 6), on a row of music on the
Library's Recommended page and on Home's `home.music.recent` shelf (`tile_facts::cover`). It is
still a portrait poster on a Home hub under any other identifier.

### What the first captures showed (2026-12-02)

The capture job drew the music library for the first time (`music-artists`, `music-artists-focus`,
`music-albums`, `music-tracks` on `captures/music-playback`, against the seeded mock): the Music
pill after TV Shows, three artists, eight albums and the tracks, each listing under its own type.
No tile reads "Movie". Two things stage 2's tile has to answer:

- **A music tile has no title under it.** The Library grid captions a focused tile with its facts
  line, as it does a film ("2022 · 6m"): a focused album reads "2008", a focused track "3m", and a
  focused artist nothing at all. A film's poster carries its title in the artwork; an artist's
  photograph and many album covers do not, and a track's tile is its album's cover, the same for
  every track of the album. (The television trial read "Movie" under every tile, so that set shows
  titles through its Under posters setting; the default the capture runs with does not.)
- The tiles are portrait, so a square cover will be cropped to 2:3 until the square tile.

### What the library types left open

- **No band rail on an album, track or playlist listing** (a value sort has no ruler there). The letters
  rail was left out too until stage 6: which order a server counts `firstCharacter?type=9` and
  `type=10` in is not known, and a wrong guess draws a rail whose jumps land on the wrong row. The app
  now settles it at runtime instead (stage 6, "The letters rail").
- **The Unwatched and Genre filters are offered on all three listings**, as they already were on
  artists, and send what a video listing sends (`unwatched=1`, `genre=`). Whether a server honours
  either for music is not known.
- **The translations of the eight new messages were drafted without a native reader**
  (`browse.kind.artists|albums|tracks`, `browse.count.artists|albums|tracks`,
  `browse.library.no_albums|no_tracks`, in all fourteen catalogs; Albanian joined with the upstream merge that opened stage 2). `docs/localization.md` asks for a
  native speaker's reading before a translation is merged upstream.
- When this stage was written a track in the grid opened the borrowed Detail page and an album the
  show-shaped page. Stage 2 replaced both: an artist's and an album's card open their own pages,
  and a track's card opens the page of the album that lists it.

### What the Music store is

`StoreId::Music` (ordinal 14, appended, so no recorded ordinal moves), `StoreCmd::Music` and
`StoreJob::Music`. In the order a reader of stage 2 needs it:

- **Three pages at once** (two until stage 6). The store holds one artist's page, one album's and one
  playlist's (`MusicSlot::Artist`, `MusicSlot::Album`, `MusicSlot::Playlist`), because an album is opened from its artist's page and
  Back returns to it without reading the artist again. Each page has its own mailbox and one request
  out at a time; the tape records them as `"store":"music"`, slots 0, 1 and 2.
- **What a page reads.** The item's own record (`GET /library/metadata/{rk}`), then its
  `/children` in windows of 60 rows until the server has no more (`docs/pms-api.md` §11, "What the
  app asks for a page"); a playlist's are `/playlists/{rk}` and its `/items`. Nothing bounds the listing.
- **The listing is shown whole or not at all.** An artist's albums are grouped by kind and sorted by
  year, an album's tracks ordered by disc, and §11 does not know the server's order; rows published
  window by window would move under the viewer as later windows sorted in. So a page publishes its
  rows once, when the last window has landed, and until then says how far it has read
  (`progress()`: server rows consumed, and the size the server stated). An artist with sixty albums
  or fewer, and an album with sixty tracks or fewer, is one window.
- **What a page says about itself** (`MusicStatus`): Loading; Ready; Empty (the listing was read
  and has no rows); Unavailable (the server refused the item, does not hold it, or the key names
  something of another kind, and nothing more is asked); Failed (a read failed or the server holds
  no client; it asks again after 120 frames, at the window that failed, keeping what it had read).
  A launch the runner refused backs off the same 120 frames without marking the page Failed.
- **The commands.** `Open { slot, id }` leaves a page already open on that item as it is (one that
  failed asks again at once) and replaces any other. `Close { slot, id }` closes the item it names
  and no other, so a page that closes late cannot take a newer page's listing with it. `Reset` drops
  all three; a change of server or identity sends it (`boot::activate_server_owned`).
- **Not in it.** No view-state edit and no view-ledger stamp: a music row wears no watched mark, and
  play counts are stage 5's. No re-read when the server's library changes under an open page: a
  page is read again when it is closed and opened. No `ContentArg`, `ARG_SHAPE` or page memory:
  those are stage 2's, with the pages.

Evidence, by tier: host tests only. 34 in the data crate (the step as a machine: what a pump emits
and when, each answer, a refusal, a failed read, a server with no client, a changed client, a reset,
the dump wait, a replay; and the request's body against a table of answers), 2 in the plex crate
(the two request lines and the status mapping, against a loopback socket), 10 in the application
(the runner's admission, launch, refusal and parking; the Bridge's admission order). Once, by hand
and not kept as a test, the real client, runner, Bridge and store were run against
`tests/mock_pms.py --music`: artist 930001 came back as two albums, two singles or EPs and one live
album in that order, album 931101 as fourteen tracks on two discs, 931301 as forty tracks, and an
unknown key as Unavailable. No real server has answered these calls for the store yet (the exit).

Found on the way, and left alone: the **Collection store stops after its first answer under a
replay**. A replayed answer comes from the recording and never touches the mailbox, so the claim
its request made is never released and the next request (the members, after the header) is never
emitted. A probe test showed it: header replayed, zero jobs after it. The Music store releases the
claim for a replayed answer (`Slot::pump`, and
`a_replayed_answer_releases_the_claim_so_the_next_request_is_asked`). Whether any upstream
recording opens a Collection page was not checked, so this may never have bitten; it is upstream's
to hear about if this is ever offered.

Moved out of this stage: removing the show-shape borrowing from `metadata.rs`. It goes with stage 2,
when the artist and album pages replace it, so the integration branch can still open an album and play
a track on the set in between.

*Exit:* host tests for the store and the parsers (done); `docs/pms-api.md` documents each call
(done); and the field sets in section 11 read from a real server (key names only), which needs the
owner once and is the one part left. That read now also decides the rail of the album and track
listings, and says whether an artist's and an album's `/children` honour a window.

## Stage 2: artist and album pages

On `main` (rule 1). Written means "in the branch with its host tests". The two pages are written and
are what a music card opens. Every part below is written; what the stage still owes is under "What
is left of stage 2".

| Part | State |
|---|---|
| **Music scenes for the capture job.** Done first, so every later part can be looked at: `tools/screenshots.py` runs against the demo catalog, which has no music, so the driver learned to run a scene against the seeded mock with its music library (a scene's `mock: music`) and to read another manifest (`--scenes`). The fork's scenes are `tests/screenshots/music-scenes.json`, and the capture job renders all of them on every push, beside the three existing screens. The triggers that reach them: `plxnative-library=2` opens the music library, `plxnative-libtype` takes `artists`, `albums` and `tracks`, and `plxnative-artist=<rk>` / `plxnative-album=<rk>` mount the two pages (the album's over the artist's when both are set). The seeded mock's art is flat tiles, so these captures show layout, focus and wording, not artwork. | Written. |
| **Square tiles** as a shared style: `RowStyle::SQUARE` (`ui/src/card_row.rs`, re-exported from `plx_ui::cards`), HOME's motion at 250 x 250. | Written, and used by the artist page's grids, the Library's grid for a music library (`library::Tiles::Covers`, the layout's third tile shape) Home's `home.music.recent` shelf and a row of music on the Recommended page (`section_hubs::Shelf::covers`, decided from the row's items as `landscape` is). A cover is titled under every Under posters setting (`captions::cover_label`). A music hub Home receives under any other identifier is still a poster shelf. |
| **Artist page** (`screens/src/music/artist.rs`, `ContentArg::Artist`, route word `artist`, page id 36): a `cards::Stack` page. The artist's picture, name and a facts line (how many albums, two genres), then one grid of square covers per kind of album the artist has (a shelf until stage 6), in `AlbumKind`'s order, newest first. Every cover, focused or not, is captioned with its title over its year whatever the Under posters setting says, because a cover does not carry its title the way a poster does (`captions::still_block`, the block every tile that is not a poster wears). OK on a cover opens that album's page. | Written. |
| **Album page** (`screens/src/music/album.rs`, `ContentArg::Album`, route word `album`, page id 37): a `cards::Stack` page. The cover, the title, the artist, a facts line (year, track count, running time), Play, then the tracks in playing order: number, title, length (`3:07`), under a heading per disc when there is more than one. A track with no file is listed in the quiet ink and asks for nothing. | Written, with one departure and Shuffle beside Play since stage 4: see "Where the album page departs from this plan". |
| **A press opens these, never the Detail page.** `app::input::activate_card` sends an artist card to the artist's page, an album card to the album's, and a track card to the page of the album that lists it (a track's row carries its album's key in `show_rk`). A track whose row names no album still opens the Detail page. | Written. |
| **The request names its kind** (the first point of stage 3, written here because the album page needs something to ask for): `PlayIntent::Tracks { sid, tracks, start }` (since stage 4 also `container` and `shuffle`), the album's tracks in playing order and the place to start. Until stage 3 the app's audio driver took it; since stage 3 the common route does (`plx_media::route::request_track`). | Written. |
| **Full declaration of both surfaces** (rule 4). | Written. Each has its route word, page id, canon tag, mount arm, accessibility ids with a conformance run (`music::tests::artist_conforms`, `album_conforms`, tabled in the registry's coverage) and boot trigger. Both are in `ARG_SHAPE` and `SCREEN_SHAPES`; the pin moved and the two current replay anchors were re-recorded in the macOS simulator (`tests/fixtures/replay/README.md`). The artist page is in the card conformance table (`music/artist/cards_harness.rs`: every case passes but `landing`, unsupported because an artist's albums are published once and not re-read while the page is open). `tests/manifest.json` has `artist-idle` and `album-idle`, mock-only, **not yet measured on the set**. No `fit_report` is owed: neither page builds a `TableView`. **One line is owed outside the tree's own power:** see "What is left", point 1. |
| **Remove the show-shape borrowing from `metadata.rs`** (moved here from stage 1). | Done in stage 3, with the audio driver that read it: an artist and an album are their own kinds again (`is_show` is a show alone, a season list lists seasons alone). |

### Where the album page departs from this plan

- **The track list is a list section of the page's `Stack`, not a `TableView`.** A `TableView` owns
  its own scroll and its own focus index, and this list has to scroll with the head above it in the
  page's one scroll, with BACK-restored focus held by the engine like every other element of the
  page. `Kind::Custom` with one element per track is the `Stack`'s own provision for that ("a list
  ... that the page walks and rects itself"), and the rows are drawn with the table's row metrics and
  its focus pill, the way Search draws its recent searches. What it gives up: the table's row
  motion and its fit report. If this is offered upstream the author may want the table extended to
  sit inside a `Stack` instead.
- **Shuffle arrived with the queue** (stage 4), beside Play, rather than with the page.

### What the captures of the two pages showed (2026-12-09)

`music-artist` and `music-album` on `captures/main`, against the seeded mock (flat colour for art,
`s`-prefixed tokens for names), in English:

- **The artist's page** draws as designed: the crumb, the picture, the name, "5 albums" and the
  genres on one line; the Albums shelf with its two covers, the first focused and captioned with
  its title over "2005"; the Singles & EPs shelf under it at Home's pitch. The covers are square.
- **The album's page** draws as designed: the cover, the title, the artist, "2004 · 14 tracks ·
  52m", Play focused; "Disc 1" over eight numbered rows with their lengths on the right edge, then
  "Disc 2".
- **What the first run got wrong was the scene, not the page.** The album's crumb read "Home" where
  a viewer coming from the artist reads the artist's name: the trigger pushed both pages in one
  frame, and the second push stood on the page under the first. The trigger now asks for the
  artist's page and pushes the album's once that is the route.

- **The second run found a fault in the pages.** With the album's page pushed over the artist's,
  nothing on it was focused. The focus engine seats a page when it enters and afterwards only
  reconciles the focus it holds, and both pages entered with no element at all: the shelves and
  Play existed only once the listing had been read. (The first run hid it: a page pushed at boot is
  seated by another route.) Both pages now hold a seat from entry, the album's on Play, which is
  drawn disabled until a track with a file is read, and the artist's on its head until the shelves
  land and the seat moves to the first cover. The third run shows Play focused over the artist's
  page and the first cover focused on the artist's.

Not seen in any capture: a failed or empty page's read-out, a long title's ellipsis, and real
artwork. (A focused track row and a second language were added on the same day: next section.)

### What the simulator walk found (2026-12-09)

The first session with a simulator at hand built it (`make sim-macos`), rendered the scenes locally
and walked both pages with the remote's keys against the mock's music library: across and between
the artist's three shelves, OK on a cover, down the album's fourteen tracks and back up, BACK to
the artist. Focus travelled as designed (Down from Play to the first track, the list's ends, BACK
restoring the cover that was pressed), and the walk found three faults the settled captures could
not show. Each was fixed under a test that failed first (`screens/src/music/tests.rs`).

- **Neither page cleared the frame.** A page the dispatcher draws owns the whole frame. Both held a
  `PageGround`, which paints nothing over a flat ground, so a scrolled page drew over the frames
  before it. Both now clear to the app's ground first. A page at rest never showed it, which is
  also why no key-driven capture scene could settle before.
- **Right on the last cover of a shelf moved focus to another shelf.** A shelf's group spans the
  page's width and its sideways rule was the geometric search, so every other shelf read as lying
  to the right of a cover left of the screen's centre. The artist's shelves (grids since) now stop sideways, as
  Search's do. Upstream's Person page declares its shelves the same way the artist's page did; it
  was not walked here, so whether a short filmography shelf does the same is not determined.
- **A track past the fold was focused and unseen.** The stack revealed the focused *section*, and
  for a list taller than a screen that rests the page on the list's top. `StackPage` gained
  `reveal_band` (`ui/src/cards/stack.rs`): a plain section names the focused element's band and
  the scroll follows it inside the screen's margins. The album page names the row, with the disc
  heading over a disc's first track. It is a change to the shared layer, opt-in, and no other page
  implements the hook.

The scenes gained `music-artist-es` and `music-album-es` (Spanish: it ties with Catalan for
the longest rendering of the music strings, counted in characters) and two key-driven
states, `music-artist-shelf` (one Down) and `music-album-track` (two Downs from Play). In Spanish
the artist's page reads "5 álbumes", "Álbumes", "Sencillos y EP" and the album's "Reproducir",
"2004 · 14 pistas · 52min", "Disco 1"; nothing is cut or collides.

### What the first full local gate found (2026-12-09)

`make check-cargo` had not run to its end on a Mac for this work before. Two things came out of it.

- **The two pages were missing from the page census.** `every_page_arg()` held neither, so the
  route alphabet the application's heartbeat tests derive had no `artist` or `album`, and the two
  device scenes' route words failed `every_manifest_route_word_is_one_the_heartbeat_prints` and
  `the_manifest_uses_a_subset_of_the_derived_alphabets`. Both pages are in the census now, the
  coverage table counts them, and the replay alphabet's id pattern names their namespaces. Rule 4
  above lists the census and the alphabet, which it did not.
- **An upstream test could not finish on macOS**, and it hid the failures above for as long as it
  ran. The debug socket's closed-peer probe (`src/app/api/socket.rs`, `devtriggers` only) polled
  with no requested events; Linux reports a hang-up regardless and macOS reports nothing, so the
  server thread of `a_late_reply_cannot_reach_a_new_connection_reusing_the_id` never ended. The
  probe asks for `POLLOUT` now, which reports a hang-up only for a peer closed in both directions
  on both systems. It is a change to upstream's file, made on this fork so the gate runs here.

### What is left of stage 2

**Stage 3 starts with the end of stage 2 still to be tested (owner's decision, 2026-12-10).** Stage
2 is not accepted as finished: its two pages had been seen only in the simulator (they have opened on
the set since, on 2026-12-18, but nobody has judged or measured them there), and the checks
below are still owed. They do not hold stage 3 back. The pages are looked at and measured on the
set (item 1) in the same sitting as stage 3's own television work, and the read of a real server
(item 3, and `docs/pms-api.md` §11) happens before stage 3 is called done, because stage 3's route
reads a track's media fields from the same unobserved answers.

1. **The two device scenes are unmeasured.** `artist-idle` and `album-idle` carry the newest
   settled pages' floor and ceiling, and their comments say so. They need one run on the set.
2. A native reader for the five new strings (`browse.music.singles_eps`, `.live`, `.compilations`,
   `.unavailable`, `.disc`), in all fourteen catalogs.
3. **One surface still draws a music row as a portrait poster:** a music hub Home receives under
   an identifier other than `home.music.recent`, which crops each cover to 2:3. Home decides a
   row's shape from its identifier so that the row holds it while it has no cards (a row the ring
   released is a descriptor), and the Home store publishes nothing else about a card-less row that
   says it is music. Which other identifiers a real server uses for music on Home has not been
   read (`docs/pms-api.md` §11). **Owner's decision, 2026-12-10: Home waits for that read.** If
   it shows such hubs, the Home store marks a music row when it projects it and records the mark
   with the row, as it records the row's library; that moves the replay pin, so the anchors are
   re-recorded with it. Deciding it in the screen from the cards was set aside: a row first seen
   with no cards would change height when they land. Found by the doc audit of 2026-12-09, with the Recommended
   page, which was fixed on 2026-12-10: the section-hubs store marks a row whose items are all
   music (`Shelf::covers`, kept with the row like `landscape`) and the page draws it as Home
   draws its music shelf (`music-recommended` in `tests/screenshots/music-scenes.json`).

The outbound guard's copy of the replay producer's fingerprint (`CURRENT_FP` in
`.claude/hooks/outbound-guard.py`) followed the pin on 2026-12-10, on the owner's word: an agent
session does not edit its own guard without it. Until then six `ReplayFixtures` cases of
`tests/test_harness.py` failed.

*Exit:* simulator captures of both pages in English and the longest shipped language; conformance and
fit tests green; focus travel checked in the simulator. **Met in the macOS simulator on 2026-12-09**
(the captures in English and Spanish, the conformance runs, the walk above), against the seeded
mock: flat tiles for art and tokens for names. Not covered by it: real artwork and real names, a
failed or empty page, and anything the set alone shows (LG's text rasterization, frame rate).

## Stage 3: playback through the common player

Started on the owner's word of 2026-12-10 with stage 2's hardware checks still owed ("What is left
of stage 2"); they are closed alongside this stage, not before it.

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

### Where stage 3 stands

| Part | State |
|---|---|
| **The request names its kind.** | Written. A track's own Detail page (a track whose row names no album) asks the same way, with one track (`Detail::track_row`), so no track reaches the video route. `PlayIntent::Tracks` builds a `TrackQueue` from the album's rows (`TrackRow::queue_row`) and calls `plx_media::route::request_track`. The request carries the queue (`PlaybackRequest.track`), so a retry, Previous and Next carry the same rows, and `route::is_music` answers from the press on. |
| **The route.** | Written, without the transcode fallback. The music branch of `build_stream` (`route::music::plan`) asks the composition's qualifier for the track's own file (`qualify_track`); the product answers a FLAC, MP3 or AAC track as a URL carrier with no picture and refuses any other codec (`UriDecline::TrackCodec`), which the player shows as a failure. The server's music transcode (`docs/pms-api.md` §11) waits on the read of a real server. Since stage 5 a track reports its timeline and stop like a video (`writes_viewing_record`). **Added 2026-12-18:** the server is asked to direct-play the track (`Client::track_decision`, `GET /music/:/transcode/universal/decision`) on the session its file is then asked for with, as the Feed engine's originals are. On the set (webOS 5.6.2), the first play of a track worked and a second one, after BACK, ended with the service's error 300 and "no qualified backend". The one two-word error that library words that way is "Network Error", and the server's own specification says a Part with no decision may be refused with 503. That the server refused the second request for this reason is **inferred, not measured**: the log of that run names no HTTP status. A track whose play failed is now asked of the server again and its answer logged (`music: the track's play is spent; asked for its file, the server answers: …`), and it reads as a file that could not be opened, with Try again, instead of "no qualified backend". |
| **The engine work.** | Written. A source with no picture runs on no display path: `UriSource::without_picture`, and `UriBackend` binds nothing for it (`Unbound`), so no ACB or exported window is made and the offer asks no `ready_to_start`. `fw-compat-reviewer` (2026-12-10, from source: no FFI, linkage or build input changed; CI grades the ELF): no findings. No Cargo input changed. |
| **Music mode of the player page.** | Written. `screens/src/player/music.rs`: a track is drawn with the embedded HUD package `builtin:music` (`appkit/src/hud_format/fixtures/music/`), whatever HUD the viewer chose, over the album's cover, centred across the screen and above the controls (`music::COVER`, 480 x 480) and, behind it, its blurred copy as the ground (`plx_ui::art_ground`). The cover was added on 2026-12-18: until then only the blurred copy was drawn, and the first play on the set read as a player with no artwork. The package places the artist and album (the request's context line) over the title, the shared playbar with time played and time left (`clocks: "ends"`), and Previous, play/pause and Next. It places no track or subtitle menu, no More and no section; it is read for the music vocabulary (`hud_format::reach::Vocabulary::Music`), which asks for no More disc because nothing folds into one, and every other package is still checked for video. The transport stays up for a track, and BACK leaves in one press. The id `builtin:music` is reserved like `builtin:classic`. It is compiled at boot beside the viewer's HUD (`run::adopt_hud`); what that costs on the set is unmeasured and is read from the boot at the television check. Previous and Next step through the queue (`Controls::now`); since stage 4 a track that ends is followed by the next, and the package places Shuffle and Repeat. |
| **Remove everything under "What gets removed".** | Done, all five. |

*Exit, on the television:* a FLAC, an MP3 and an AAC track each play, seek, pause and stop; BACK
returns to the album page; a video plays normally afterwards. Elapsed time and seek are done here.

## Stage 4: queue, shuffle, repeat

- An album, an artist or a playlist starts a **server play queue** of type audio, through the queue
  mechanism the player already uses.
- **Shuffle and repeat** as queue parameters, with their controls in the music HUD and their state
  shown. A track that ends is followed by the next with no page change.

*Exit:* host tests for queue order under each mode against the mock server; on the set, an album plays
through, shuffled and repeated.

### Where stage 4 stands (2026-12-10)

| Part | State |
|---|---|
| **The server queue.** | Written. A request that names its container (`TrackQueue::of_container`: the album's Play and Shuffle) asks the server for an audio queue of it on the resolve worker (`Client::create_audio_play_queue`, `docs/pms-api.md` §11, "An audio play queue"), and the landing takes the server's rows and selected track (`route::music::plan`, `decision::settle_track_request`). A server that refuses plays the track among the album's own rows, as stage 3 did. A track's own Detail page names no container and asks for no queue. The shape is the spec's, not read from a server. |
| **The next track.** | Written. `app::playback::finish_playback` asks `route::music_successor` first: the next row, the same row under repeat one, the container's queue afresh past the last row under repeat all, else the player leaves as before. Up Next stays episodes-only. |
| **Shuffle and repeat.** | Written. HUD format 1.3 adds `toggle_shuffle` (`{on, off}`) and `cycle_repeat` (`{off, all, one}`), enabled only for a track; `builtin:music` declares 1.3 and places them either side of the transport, drawn with the app's new glyphs (`Icon::Shuffle`/`ShuffleOn`, `Repeat`/`RepeatOn`/`RepeatOne`, the on states marked with a dot). Shuffle mid-track reorders the server queue behind the playing track (`PUT /playQueues/{id}/shuffle`, read again and installed by `route::pump_queue_reorder`); repeat is the player's, not the server's. The album page has Shuffle beside Play. |
| **An artist's queue.** | The route and the mock take an artist as a container, but the artist page has no Play or Shuffle control yet, so nothing on screen asks for one. |
| **On the set.** | Not yet run: an album played through, shuffled and repeated. |

## Stage 5: play counts

- Music sessions report through the existing timeline path with the right type, and scrobble at the
  server's threshold.

*Exit:* the mock server records the expected timeline sequence; on the set, under a guest profile, a
finished track raises its play count on the server.

### Where stage 5 stands (2026-12-10)

Written and host-tested; not run on the set. `route::writes_viewing_record` no longer exempts a track, so a
track takes a timeline lease and its stop posts `stopped` under its own key and its audio queue's item
(`decision_timeline_tests::a_track_that_ended_reports_stopped_at_its_end_under_its_queue_item`, against a
recording loopback server). The timeline has no `type` parameter to set (`docs/pms-api.md` §11, "Reporting a
track"). A finished stop below the server's threshold scrobbles, one past it is the server's to count, the
rule an episode follows; that PMS uses the same ~90 % for a track is assumed. The mock counts a track stopped
at 90 % or more as a play. The set check waits on point 4 below.

## Stage 6: playlists and search

- **Search** draws the Artists, Albums and Tracks results it already fetches
  (`data/src/search.rs`), as shelves with the stage 2 tiles.
- **Playlists**: the audio playlists of a server, reached from the music library's header as
  Collections are from a video library's, and a playlist page that reuses the album page's track table.

*Exit:* simulator captures; a playlist plays through on the set.

### Where stage 6 stands (2026-12-18)

| Part | State |
|---|---|
| **What the library lists, on its header.** | Written. A music library's header names it ("Artists" with a chevron, `toolbar::LISTS`) between Recommended and the sort, and OK opens the choice: Artists, Albums, Tracks, Playlists. Before this the choice was only inside the Sort & Filter menu, which still has it. A movie or TV library's header is as it was. |
| **Playlists as a listing.** | Written. `LibraryType::Playlists` is the server's audio playlists as square covers, each over its title and how many tracks it has. This departs from the plan's "as Collections are": a listing beside the other three, not a page behind a second control. |
| **The playlist's page.** | Written. `ContentArg::Playlist`, route word `playlist`, page id 38: the album page's own screen (`AlbumScreen::playlist`) over the playlist's order, its rows the same columns the Tracks listing has (next row). Play and Shuffle ask for a queue of the playlist (`QueueOf::Playlist`). The argument shape moved, so the two current replay anchors were recorded again. |
| **Grids with every title showing, and tracks as a list** (the owner's call, 2026-12-19). | Written. Artists, Albums and Playlists, and the albums on an artist's page, are grids whose every cover stands over its name and second line whether or not it has focus (`plx_ui::cards::Under::Names`); movie and TV grids are as they were. The Tracks listing (`library::Tiles::Rows`) and a playlist's page are a list with the columns Track, Album artist, Album, Rating and Length under headings (`registry::track_columns`, one painter for both). The rating is the person's own (`userRating`, half stars) and an unrated track's column is empty. An album's page keeps its numbered rows. OK on a track in the listing opened its album's page until the next row. |
| **The letters rail** on Albums, Tracks and Playlists (2026-12-19). | Written (`data/src/browse/checked_letters.rs`). The server's per-letter counts are a proposal: each letter's first row, and the row before it, are read from the listing in the grid's own order, and counts that miss one letter are dropped. A listing of up to 2,000 rows without usable counts, and every playlist listing, is counted from its own titles; a longer one has its letters found by bisection (next row). Offered for a title order (the row's own, its album's or its artist's), ascending. Not run against a real server. |
| **The owner's list of 2026-12-19, after a sitting on the set.** | Four written the same day, host-tested, not yet on the set. **OK on a track in the Tracks listing plays it** (it opened the album's page): the play is the server's audio queue of the listing as sorted and filtered (`QueueOf::Directory`, `docs/pms-api.md` §11, "A listing's audio queue", assumed), started at that track, with the rows of the list already read from it on (200 at most) until the server's lands or if it refuses (`LibraryScreen::play_from_track_list`). A track with no file keeps the old press. **The letters rail on a long listing** (every track of a library is past 2,000 rows, which had no rail when the server's counts did not land): each letter's first row is found by bisection in the listing itself, four rows a read, each run checked at three points inside it (`checked_letters::bisect`); no rail still when a letter comes back or more than 1,200 reads would be needed. **A playlist grows**: each window is shown as it lands and the page is Ready from its first rows, a failed read after that keeps them, and its window is 300 rows (`PLAYLIST_WINDOW`). **Covers are asked for larger**: a cover tile at 375 x 375 (was its 250 x 250), an artist's or album's head picture at 500 x 500, the player's cover at 720 x 720; whether that is what the owner saw as poor quality is a guess until the set shows it. |
| **Found on the way.** | Right on Play did not reach Shuffle, on the album's page either: the page never answered a sideways move and the tests reached Shuffle by its id. Fixed for both (`music::tests::right_and_left_walk_between_play_and_shuffle`). |
| **Search.** | Not started. |
| **On a server, and on the set.** | Not run. The playlist calls are the spec's (`docs/pms-api.md` §11, "Playlists"); the pages have been walked in the macOS simulator against the mock. `playlist-idle` is unmeasured. |

## Stage 8: music while browsing, and a queue to add to (written 2026-12-19, host-tested, not yet on the set)

Two asks of the owner's list of 2026-12-19: the player minimised to a bar along the bottom, and adding a
track to Up Next from another page while one plays. The owner said build both (2026-12-19), and build the
queue so it stands on its own if the bar is reverted. It reverses the decision of 2026-11-29 ("music
plays full-screen, like a video") for BACK: STOP still ends the music.

**The queue** (its own pieces, none of which names the bar):

- `route::queue_add` (`add_to_queue`, `pump_queue_add`): Play next puts the track straight after the
  playing row, Add to queue after the last, at once in the session's rows and the playing track's queue;
  a server queue is asked too (`Client::add_to_play_queue`, `PUT /playQueues/{id}?uri=…&next=1|0`,
  `docs/pms-api.md` §11, "Adding to a queue", read from the spec) and its answer replaces the rows under
  the reorder's rules. A refusal keeps the row added here. The mock answers the add.
- The item menu's `Track` kind (`ItemMenuKind::Track`, `item_menu::build_track`): "Play Next" and "Add to
  Queue", on a hold of a track row of an album's or playlist's page (`AlbumScreen::focused_track`) and of
  the Tracks listing (`item_menu::track_menu_row`). With no track playing, either plays the track now
  (`app::input::queue_track`).

**The bar** (`app::music_bar`, drawn by `plx_appkit::mini_player`):

- BACK on a music player asks to minimise (`PlayerReq::Minimise`): a track playing, paused or on its way
  is kept and the page it was started from comes back, the bar over it and every page after; anything
  else leaves as Exit does. A kept track's end starts what follows under the bar (`music_bar::finish`),
  a step pushes no player page (`playback::start_playback_with`), and the off-route backstop leaves it.
- The bar shows the cover, title, artist, a pause or play mark and a progress line that moves once a
  second. PLAY, PAUSE and PLAYPAUSE pause and play it from any page, STOP stops it, REW and FF step the
  queue; a click on it opens the player. A DOWN no page can take at its foot gives it focus
  (`Dispatcher::take_edge_down`): then OK opens the player, LEFT and RIGHT step, UP or BACK hand focus back.
- It is drawn by a step of its own, for every top page (`Rig::draw_foot`), never with the shared top bar, which
  an album's page does not wear and a scrolled library tucks away.
- A kept track is the profile's that started it: when the account's gates come up (change profile, sign in, sign
  out) the music stops when it is asked, not when the gate page lands (`music_bar::end_for_account`); any other way
  onto the gates, erasing local data among them, stops it on the gate's frame (`music_bar::ends_on`), and the bar is
  never drawn over sign-in, the profile picker or first-run (`music_bar::shows_over`).
- Not done: the page under the bar keeps its own focus ring while the bar has focus; the bar has no
  accessibility id, so the harness cannot press it; it is drawn flat, not glass, and is not checked
  against the glass band rules. Whether the set keeps the audio playing while the app draws other pages
  is still `docs/music.md`, "Not verified", point 4: the first thing to look at on the set.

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
2. The read of a real server that closes stage 1: the key names `docs/pms-api.md` §11 lists under
   "To turn the assumptions into observations". Not blocking stage 2's first parts (the square tile,
   the page layouts), which are drawn from the mock.
3. A word that a stage's evidence is accepted before the next one starts, now that stages are not
   separate pull requests (rule 1), and the authorization for any merge into `main` or offer upstream.
   For stage 2 that word was to go on to stage 3 with its end untested (2026-12-10), so stage 2's
   acceptance is still owed.
4. Before stage 5: a guest or test profile on the set to play against, so nothing writes play counts
   to a real viewing record while it is being tested.

Given already: the television's model and firmware and the first trial (2026-12-02), the capture job
as the way to see screens, and the decision not to ask upstream yet.
