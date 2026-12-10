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
//! Until the server's audio play queue (stage 4) the rows a track was started among are its queue:
//! they land as the session's queue rows, so Previous and Next are the shared queue transport's.
//! Nothing here reports to the server (stage 5).

use std::sync::Arc;

use plx_plex::plex::{QueueRow, ServerId};

use super::plan::{new_sess, Plan, PlayVerdict, ResolveEnv, SourceSelection};
use super::uri_preflight::{TrackRequest, UriDecline, Verdict};

/// The tracks a play was started among, in playing order: an album's, today. Cheap to clone, so a
/// retry and each Previous or Next carries the same rows.
#[derive(Clone)]
pub struct TrackQueue {
    rows: Arc<Vec<QueueRow>>,
}

impl TrackQueue {
    /// `rows` as a queue, keeping only the music tracks with a file to play.
    pub fn new(rows: Vec<QueueRow>) -> Self {
        Self { rows: Arc::new(rows.into_iter()
            .filter(|row| row.kind == "track" && !row.rk.is_empty() && !row.part.is_empty())
            .collect()) }
    }

    pub fn rows(&self) -> &[QueueRow] { &self.rows }

    /// The row of the track `(sid, rk)`, if it is one of these.
    pub fn row(&self, sid: ServerId, rk: &str) -> Option<&QueueRow> {
        self.rows.iter().find(|row| plx_plex::plex::same_item((row.sid, &row.rk), (sid, rk)))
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

/// Two queues are the same when they hold the same tracks in the same order.
impl PartialEq for TrackQueue {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
            || (self.rows.len() == other.rows.len()
                && self.rows.iter().zip(other.rows.iter())
                    .all(|(a, b)| a.sid == b.sid && a.rk == b.rk))
    }
}

impl Eq for TrackQueue {}

/// The count only: a row's key and file stay out of a Debug value.
impl std::fmt::Debug for TrackQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TrackQueue({} rows)", self.rows.len())
    }
}

/// The plan for the track `rk` (its file `part`, its codec `acodec`) among `queue`, from `plan`, the
/// request's base plan. A worker-side body, like the rest of `build_stream`: the qualifier may make
/// bounded IO with `off`.
pub(super) fn plan(off: &plx_base::task::OffFrame, rk: &str, part: &str, acodec: &str,
    env: &ResolveEnv, mut plan: Plan, queue: &TrackQueue) -> Plan {
    plan.queue = queue.rows().to_vec();
    let duration_ms = queue.row(env.sid, rk)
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
        return refused(plan, UriDecline::NotOffered);
    }
    let Some(port) = env.uri_preflight_port.as_ref() else {
        return refused(plan, UriDecline::NoPort);
    };
    let session = new_sess(rk);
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
        Verdict::Unknown(why) | Verdict::Refused(why) => refused(plan, why),
    }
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
    /// The music branch asks the server nothing, so the address answers no one.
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
        assert!(plan.pq_id.is_empty(), "no server play queue until stage 4");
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
            (Some(UriDecline::NotOffered), Some(PlayVerdict::NoQualifiedBackend)));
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
