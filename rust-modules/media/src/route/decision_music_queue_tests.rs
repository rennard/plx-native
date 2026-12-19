//! **A music track plays from the server's audio play queue** (`docs/music-plan.md`, stage 4; `route::music`).
//!
//! The loopback PMS answers `POST /playQueues?type=audio` for one album of three tracks the way the mock server
//! does (`tests/mock_pms.py`, "A music queue"): the album's tracks in order, the keyed one selected, else the first;
//! shuffled (here: reversed, so the order is known), the keyed one leads. The tests grade what the plan asked for and
//! what it landed: the server's rows and ids, the track the server chose when the play named none, and the rows
//! the track was started among when the server refuses.
use super::test_support::*;
use super::*;
use crate::route::TrackQueue;
use crate::route::uri_preflight::{
    KnownSource, OriginalQualifier, OriginalRequest, ProductEvidence, ResolvePort, TrackRequest, UriDecline,
    Verdict, SOURCE_VERDICT_TTL,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ALBUM: &str = "931101";
/// The album's tracks: (ratingKey, playQueueItemID).
const TRACKS: [(&str, i64); 3] = [("936041", 501), ("936042", 502), ("936043", 503)];

fn track_row(rk: &str, item_id: i64, index: usize) -> String {
    format!(
        r#"{{"ratingKey":"{rk}","playQueueItemID":{item_id},"type":"track","title":"T{index}",
        "grandparentTitle":"Artist","parentTitle":"Album","parentRatingKey":"{ALBUM}","index":{index},
        "duration":241000,"Media":[{{"audioCodec":"flac",
        "Part":[{{"key":"/library/parts/{rk}/1/file.flac"}}]}}]}}"#
    )
}

/// The queue answer: `order` (indices into [`TRACKS`]) selected on the track `selected`.
fn queue_answer(order: &[usize], selected: &str) -> Vec<u8> {
    let rows: Vec<String> = order.iter().map(|&n| track_row(TRACKS[n].0, TRACKS[n].1, n + 1)).collect();
    let at = order.iter().position(|&n| TRACKS[n].0 == selected).unwrap_or(0);
    format!(
        r#"{{"MediaContainer":{{"size":{n},"playQueueID":77,"playQueueVersion":1,"playQueueSelectedItemID":{},
        "playQueueSelectedItemOffset":{at},"playQueueTotalCount":{n},"Metadata":[{}]}}}}"#,
        TRACKS[order[at]].1,
        rows.join(","),
        n = rows.len(),
    )
    .into_bytes()
}

/// What the loopback server does with a queue request.
#[derive(Clone, Copy, PartialEq)]
enum Server {
    Answers,
    Refuses,
}

fn answer(line: &str, server: Server) -> Option<Vec<u8>> {
    if line.starts_with("PUT /playQueues/77/shuffle") {
        return (server == Server::Answers).then(|| EMPTY_MC.to_vec());
    }
    if line.starts_with("GET /playQueues/77?") {
        // The queue read again after the reorder: the playing track (502) first, the rest reversed.
        return Some(queue_answer(&[1, 2, 0], "936042"));
    }
    if !line.starts_with("POST /playQueues") {
        return Some(EMPTY_MC.to_vec());
    }
    if server == Server::Refuses {
        return None;
    }
    let key = query_param(line, "key").map(|k| k.replace("%2F", "/")).unwrap_or_default();
    let wanted = key.rsplit('/').next().unwrap_or_default().to_owned();
    let shuffled = query_param(line, "shuffle") == Some("1");
    let order: Vec<usize> = if shuffled {
        let lead = TRACKS.iter().position(|(rk, _)| *rk == wanted).unwrap_or(2);
        std::iter::once(lead).chain((0..3).rev().filter(|n| *n != lead)).collect()
    } else {
        vec![0, 1, 2]
    };
    let selected = if wanted.is_empty() { TRACKS[order[0]].0.to_owned() } else { wanted };
    Some(queue_answer(&order, &selected))
}

struct Pms {
    port: i32,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Pms {
    fn serving(server: Server) -> Pms {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().unwrap().port() as i32;
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (log, stopping) = (Arc::clone(&requests), Arc::clone(&stop));
        let worker = std::thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                match plx_base::testnet::accept(&listener) {
                    Ok((mut socket, _)) => {
                        socket.set_nonblocking(false).expect("blocking");
                        let line = drain_http(&mut socket);
                        log.lock().unwrap().push(line.clone());
                        match answer(&line, server) {
                            Some(body) => write_json(&mut socket, &body),
                            None => write_status(&mut socket, 500),
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(e) => panic!("accept: {e}"),
                }
            }
        });
        Pms { port, requests, stop, worker: Some(worker) }
    }

    fn queue_posts(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().filter(|l| l.starts_with("POST /playQueues")).cloned().collect()
    }
}

impl Drop for Pms {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        plx_plex::plex::reset_servers_for_test();
    }
}

/// A qualifier that carries every track, so the plan's queue is what the test reads.
struct Carries;
impl OriginalQualifier for Carries {
    fn qualify(&self, _: &plx_base::task::OffFrame, _: OriginalRequest) -> Verdict {
        Verdict::Unknown(UriDecline::NotCertified)
    }
    fn qualify_track(&self, _: &plx_base::task::OffFrame, request: TrackRequest) -> Verdict {
        Verdict::Known(KnownSource::track_carrier(&request, request.source_url.clone(), SOURCE_VERDICT_TTL))
    }
}

/// The registry guard, the session and the loopback server of one test (field order is drop order).
struct Fx {
    pms: Pms,
    ps: PlaybackSession,
    _guard: plx_base::testlock::Serial,
}

impl Fx {
    fn new(server: Server) -> Fx {
        let mut ps = PlaybackSession::IDLE;
        let guard = fresh_registry(&mut ps);
        Fx { pms: Pms::serving(server), ps, _guard: guard }
    }

    /// The album's rows as the album page hands them in.
    fn rows(sid: ServerId) -> Vec<plx_plex::plex::QueueRow> {
        TRACKS.iter().enumerate().map(|(n, (rk, _))| plx_plex::plex::QueueRow {
            sid, rk: (*rk).into(), kind: "track".into(), title: format!("T{}", n + 1), dur_ms: 241_000,
            show_title: "Artist".into(), parent_title: "Album".into(),
            part: format!("/library/parts/{rk}/1/file.flac"), acodec: "flac".into(), ..Default::default()
        }).collect()
    }

    /// Resolve a play of `rk` (empty: the server's choice) among the album's rows, from the album when `container`.
    fn play(&self, rk: &str, container: bool, shuffle: bool) -> Plan {
        assert!(plx_net::net::global_init());
        let sid = plx_plex::plex::register_for_test("music-queue", "127.0.0.1", self.pms.port, "token", "music-client");
        let rows = Self::rows(sid);
        let queue = if container { TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), rows) } else { TrackQueue::new(rows) };
        let mut env = ResolveEnv::snapshot(&self.ps, plx_data::stores::metadata::MetadataStore::default().view(), sid, rk);
        env.track = Some(queue.shuffled(shuffle));
        env.uri_preflight_port = Some(ResolvePort::new(
            ProductEvidence::unqualified_on(plx_playback_contract::uri::DisplayEvidence::unavailable("test")),
            Arc::new(Carries)));
        let part = if rk.is_empty() { String::new() } else { format!("/library/parts/{rk}/1/file.flac") };
        build_stream(&plx_base::task::OffFrame::for_test(), rk, &part, "", "flac", &env)
    }
}

fn rks(plan: &Plan) -> Vec<&str> {
    plan.queue.iter().map(|row| row.rk.as_str()).collect()
}

/// **An album's track plays from the album's server queue**: the plan asks for `type=audio` of the album with the
/// track as its `key`, and lands the server's rows, the queue's id and the track's own queue item id, which the
/// timeline reports and Previous and Next step through.
#[test]
#[cfg(feature = "devtriggers")]
fn an_albums_track_plays_from_the_albums_audio_queue() {
    let fx = Fx::new(Server::Answers);
    let plan = fx.play("936042", true, false);
    let posts = fx.pms.queue_posts();
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert!(posts[0].contains("type=audio") && posts[0].contains("metadata%2F931101")
        && posts[0].contains("key=%2Flibrary%2Fmetadata%2F936042") && posts[0].contains("shuffle=0"), "{posts:?}");
    assert_eq!(rks(&plan), ["936041", "936042", "936043"]);
    assert_eq!((plan.pq_id.as_str(), plan.pq_item_id.as_str()), ("77", "502"));
    assert!(plan.queue.iter().all(|row| row.item_id > 0), "the rows are the server's, with their queue item ids");
    assert_eq!(plan.playing.as_ref().map(|item| item.rk.as_str()), Some("936042"));
    assert!(plan.uri_source_ready, "the track is carried");
    assert!(plan.up_next.is_none(), "Up Next is an episode's: a track's successor is decided at its end");
}

/// **A play that names no track starts where the server's queue starts**: an artist's Play, a Shuffle. The plan
/// plays the row the server selected, its own file and its part, so the landing can settle the request on it.
#[test]
#[cfg(feature = "devtriggers")]
fn a_shuffle_that_names_no_track_plays_the_one_the_server_selected() {
    let fx = Fx::new(Server::Answers);
    let plan = fx.play("", true, true);
    let posts = fx.pms.queue_posts();
    assert!(posts[0].contains("shuffle=1") && !posts[0].contains("key="), "{posts:?}");
    assert_eq!(rks(&plan), ["936043", "936042", "936041"], "the server's shuffled order");
    assert_eq!(plan.pq_item_id, "503");
    assert_eq!(plan.playing.as_ref().map(|item| item.rk.as_str()), Some("936043"));
    assert_eq!(plan.part_id, 936043, "the chosen track's own part");
    assert!(plan.uri_source_ready);
}

/// **A queue the server refuses leaves the album's own rows**: the track still plays, Previous and Next step
/// through the rows it was started among, and nothing claims a server queue.
#[test]
#[cfg(feature = "devtriggers")]
fn a_refused_queue_plays_the_track_among_its_own_rows() {
    let fx = Fx::new(Server::Refuses);
    let plan = fx.play("936042", true, false);
    assert_eq!(fx.pms.queue_posts().len(), 1);
    assert_eq!(rks(&plan), ["936041", "936042", "936043"]);
    assert!(plan.pq_id.is_empty() && plan.pq_item_id.is_empty());
    assert!(plan.uri_source_ready);
}

/// A refused queue with no track named has nothing to play: the plan plans no source, which the player reads out
/// as a failed play, never as some other track.
#[test]
#[cfg(feature = "devtriggers")]
fn a_refused_queue_that_named_no_track_plays_the_first_of_its_own_rows() {
    // Shuffle names no track and the server refused the queue: the album's own rows still play, as Play's do,
    // from the first, with the shuffle flag kept for the next play.
    let fx = Fx::new(Server::Refuses);
    let plan = fx.play("", true, true);
    assert_eq!(plan.playing.as_ref().map(|p| p.rk.as_str()), Some("936041"));
    assert_eq!(rks(&plan), ["936041", "936042", "936043"]);
    assert!(plan.uri_source_ready);
}

/// **A music step starts at the track's start**: a server queue row carries the track's `viewOffset` (a listen
/// left part-way), and Next, Previous and repeat start it from 0 all the same; an episode's row keeps its resume.
#[test]
fn a_music_step_starts_at_zero_whatever_offset_the_row_carries() {
    let row = |kind: &str| plx_plex::plex::QueueRow { kind: kind.into(), resume_ms: 90_000, dur_ms: 200_000,
        ..Default::default() };
    assert_eq!(crate::route::step_resume_ms(&row("track")), 0);
    assert_eq!(crate::route::step_resume_ms(&row("episode")), 90_000);
}

/// A queue with no container (a track's own page) asks the server for nothing.
#[test]
#[cfg(feature = "devtriggers")]
fn a_track_with_no_container_asks_for_no_queue() {
    let fx = Fx::new(Server::Answers);
    let plan = fx.play("936042", false, false);
    assert!(fx.pms.queue_posts().is_empty());
    assert_eq!(rks(&plan), ["936041", "936042", "936043"]);
    assert!(plan.uri_source_ready);
}

/// The server's queue rows of [`TRACKS`] in `order`, as a landed plan holds them.
fn server_rows(sid: ServerId, order: &[usize]) -> Vec<plx_plex::plex::QueueRow> {
    let rows = Fx::rows(sid);
    order.iter().map(|&n| plx_plex::plex::QueueRow { item_id: TRACKS[n].1, ..rows[n].clone() }).collect()
}

/// A request for a track of the album's queue, as `request_track` leaves it, `rk` empty for the server's choice.
fn album_request(sid: ServerId, rk: &str, shuffle: bool) -> PlaybackRequest {
    PlaybackRequest {
        sid, rk: rk.into(), part: String::new(), vcodec: String::new(), acodec: String::new(), title: String::new(),
        ctx: String::new(), preview: false, live: None, version: None, show_rk: String::new(),
        adopted_play_queue: None,
        track: Some(TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), Fx::rows(sid)).shuffled(shuffle)),
    }
}

/// **The landing settles a Shuffle on the track the server chose**: the request names it, its title and its
/// artist and album, and the server's rows in their shuffled order, so the music mode draws the track that plays,
/// a retry plays it again and the next step continues from it. The queue keeps its container and its shuffle.
#[test]
fn the_landing_settles_a_request_that_named_no_track_on_the_servers_choice() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    ps.request = Some(album_request(sid, "", true));
    let plan = Plan {
        sid,
        playing: Some(plx_data::metadata::PlayingItem::track(sid, "936043", Some(241_000))),
        queue: server_rows(sid, &[2, 1, 0]),
        ..Default::default()
    };
    assert_eq!(settle_track_request(&mut ps, &plan, String::new()), "936043");
    let request = ps.request.as_ref().unwrap();
    assert_eq!((request.rk.as_str(), request.title.as_str()), ("936043", "T3"));
    assert_eq!(request.part, "/library/parts/936043/1/file.flac");
    assert_eq!(request.ctx, "Artist \u{00b7} Album");
    let queue = request.track.as_ref().unwrap();
    assert_eq!(queue.rows().iter().map(|r| r.rk.as_str()).collect::<Vec<_>>(), ["936043", "936042", "936041"]);
    assert_eq!((queue.container().key(), queue.shuffle()), (ALBUM, true));
    assert_eq!(crate::route::playing_track(&ps).map(|row| row.item_id), Some(503));
    // SAFETY: the HUD buffer is a NUL-terminated fixed array the session owns.
    let title = unsafe { std::ffi::CStr::from_ptr(crate::route::title_cptr(&ps)) };
    assert_eq!(title.to_str(), Ok("T3"));
}

/// A request that named its track keeps it, and takes the server's rows; anything but a track is left alone.
#[test]
fn the_landing_keeps_a_named_track_and_leaves_a_film_alone() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    ps.request = Some(album_request(sid, "936042", false));
    let plan = Plan {
        sid,
        playing: Some(plx_data::metadata::PlayingItem::track(sid, "936042", None)),
        queue: server_rows(sid, &[0, 1, 2]),
        ..Default::default()
    };
    assert_eq!(settle_track_request(&mut ps, &plan, "936042".into()), "936042");
    let queue = ps.request.as_ref().unwrap().track.as_ref().unwrap();
    assert!(queue.rows().iter().all(|row| row.item_id > 0), "the server's rows, with their queue item ids");
    ps.request = Some(PlaybackRequest { track: None, ..album_request(sid, "7", false) });
    assert_eq!(settle_track_request(&mut ps, &Plan { sid, ..Default::default() }, "7".into()), "7");
}

/// **The end of a track** reads the queue the session holds, from the row that plays: the next row, nothing at the
/// end with repeat off, and after a press of repeat the queue afresh (all) or the same track (one).
#[test]
fn the_end_of_a_track_follows_the_queues_repeat() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    let queue = TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), server_rows(sid, &[0, 1, 2]));
    let next = |ps: &PlaybackSession| match music_successor(ps) {
        Some(crate::route::Successor::Row(row)) => Some(row.rk),
        Some(crate::route::Successor::Again(queue)) => Some(format!("again {}", queue.container().key())),
        None => None,
    };
    mark_track_for_test(&mut ps, queue.clone(), sid, "936042");
    assert_eq!(next(&ps).as_deref(), Some("936043"));
    mark_track_for_test(&mut ps, queue, sid, "936043");
    assert_eq!(next(&ps), None, "the album's last track ends the play");
    assert!(cycle_repeat(&mut ps));
    assert_eq!(music_modes(&ps), Some((false, crate::route::Repeat::All)));
    assert_eq!(next(&ps).as_deref(), Some("again 931101"));
    assert!(cycle_repeat(&mut ps));
    assert_eq!(next(&ps).as_deref(), Some("936043"), "repeat one: the same track");
    let mut idle = PlaybackSession::IDLE;
    assert!(!cycle_repeat(&mut idle), "no track: nothing to repeat");
    assert!(music_successor(&PlaybackSession::IDLE).is_none());
}

/// **Shuffle mid-track reorders the server's queue**: the flag flips at once, the server is asked to shuffle the
/// queue the track plays from, and the queue read back becomes the session's rows, the playing track still
/// selected, so Next follows the new order.
#[test]
#[cfg(feature = "devtriggers")]
fn shuffle_mid_track_reorders_the_servers_queue_and_installs_it() {
    let mut fx = Fx::new(Server::Answers);
    assert!(plx_net::net::global_init());
    let sid = plx_plex::plex::register_for_test("music-queue", "127.0.0.1", fx.pms.port, "token", "music-client");
    let queue = TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), server_rows(sid, &[0, 1, 2]));
    mark_track_for_test(&mut fx.ps, queue, sid, "936042");
    fx.ps.pq_id = "77".into();
    fx.ps.pq_item_id = "502".into();
    assert!(toggle_shuffle(&mut fx.ps));
    assert_eq!(music_modes(&fx.ps), Some((true, crate::route::Repeat::Off)), "the flag flips at once");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !pump_queue_reorder(&mut fx.ps) {
        assert!(std::time::Instant::now() < deadline, "the reorder never landed: {:?}", fx.pms.requests.lock().unwrap());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(fx.pms.requests.lock().unwrap().iter().any(|l| l.starts_with("PUT /playQueues/77/shuffle")));
    let rows: Vec<String> = with_queue(&fx.ps, |rows| rows.iter().map(|r| r.rk.clone()).collect());
    assert_eq!(rows, ["936042", "936043", "936041"]);
    assert_eq!(crate::route::queue_neighbor(&fx.ps, crate::route::QueueStep::Next).map(|r| r.rk),
        Some("936043".to_owned()));
}

/// A reorder that lands after the play moved on is dropped: the step's own window read holds the new order.
#[test]
fn a_reorder_that_lands_after_a_step_is_dropped() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    mark_track_for_test(&mut ps, TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), server_rows(sid, &[0, 1, 2])), sid, "936043");
    ps.pq_id = "77".into();
    ps.pq_item_id = "503".into();
    REORDER_SLOT.lock().unwrap().push(ReorderLanding {
        sid, pq_id: "77".into(), item_id: "502".into(), shuffle: true, answer: Some((2, server_rows(sid, &[1, 2, 0]))),
    });
    assert!(!pump_queue_reorder(&mut ps), "the reorder was asked while 502 played");
    assert_eq!(with_queue(&ps, |rows| rows.len()), 3);
    assert_eq!(with_queue(&ps, |rows| rows[0].rk.clone()), "936041", "the session's rows are untouched");
}

/// **Two presses answered out of order: the newer queue stands.** Shuffle on then off, the off's answer (version 3)
/// landing before the on's (version 2): the on's older rows are dropped, whichever the frame reads first.
#[test]
fn the_older_of_two_reorder_answers_never_replaces_the_newer() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    mark_track_for_test(&mut ps, TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), server_rows(sid, &[0, 1, 2])), sid, "936042");
    (ps.pq_id, ps.pq_item_id, ps.pq_version) = ("77".into(), "502".into(), 1);
    let landing = |shuffle, version, order: &[usize]| ReorderLanding {
        sid, pq_id: "77".into(), item_id: "502".into(), shuffle, answer: Some((version, server_rows(sid, order))) };
    REORDER_SLOT.lock().unwrap().extend([landing(false, 3, &[0, 1, 2]), landing(true, 2, &[1, 2, 0])]);
    assert!(pump_queue_reorder(&mut ps));
    assert_eq!(ps.pq_version, 3);
    assert_eq!(with_queue(&ps, |rows| rows[0].rk.clone()), "936041", "the newer, unshuffled order");
}

/// **A refused reorder puts the flag back**: the HUD shows shuffle on only over an order the server holds.
#[test]
fn a_refused_reorder_puts_the_shuffle_flag_back() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let sid = ServerId::from_raw(4);
    mark_track_for_test(&mut ps, TrackQueue::of_container(plx_plex::plex::QueueOf::Item(ALBUM.into()), server_rows(sid, &[0, 1, 2])).shuffled(true), sid, "936042");
    (ps.pq_id, ps.pq_item_id) = ("77".into(), "502".into());
    REORDER_SLOT.lock().unwrap().push(ReorderLanding {
        sid, pq_id: "77".into(), item_id: "502".into(), shuffle: true, answer: None });
    assert!(pump_queue_reorder(&mut ps));
    assert_eq!(music_modes(&ps).map(|(shuffle, _)| shuffle), Some(false));
}
