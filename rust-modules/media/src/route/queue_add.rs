//! **Adding a track to the playing queue** (`docs/music-plan.md`, stage 8): "Play next" puts it straight after the
//! playing row, "Add to queue" at the end. Its own module, beside the reorder ([`super::toggle_shuffle`]), so it can
//! stand whether or not anything else of stage 8 does (the owner's word, 2026-12-19: the queue may be worth keeping
//! even if the mini-player bar is reverted).
//!
//! The add is shown at once: the row goes into the session's rows and the playing track's queue
//! ([`super::music::TrackQueue::with_rows`]), so the HUD's Up Next and the end of the track read it on the next
//! frame. A server queue is asked to add the item too (`Client::add_to_play_queue`, on a worker) and read again; the
//! answer replaces the rows when it lands ([`pump_queue_add`]), under the reorder's rules: only while the same queue
//! plays the same row, and only when its version is newer than the session's. A server that refuses leaves the row
//! the app added, which plays from its own file as a row of a queue the server never made does.

use std::sync::Mutex;

use plx_plex::plex::{QueueRow, ServerId};

use super::{cur_client, cur_rk, cur_sid, pq_id, pq_item_id, resolved_machine_id, PlaybackSession};

/// Where an added track goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAddAt {
    /// Straight after the playing row ("Play next").
    Next,
    /// After the last row ("Add to queue").
    Last,
}

/// What [`add_to_queue`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAddOutcome {
    /// The row is in the queue, and the server was asked to add it to its own.
    Added,
    /// The row is in the queue; there is no server queue to ask (the server refused one at the start).
    AddedHere,
    /// No music track is playing, or the row is no track with a file: nothing changed. The caller starts a play.
    NotPlaying,
}

/// An add that has been answered: the queue it was asked of, the row playing when it was asked, and the queue read
/// again after the server added to it (`None`: the server refused or the read failed).
pub(super) struct AddLanding {
    pub(super) sid: ServerId,
    pub(super) pq_id: String,
    pub(super) item_id: String,
    pub(super) answer: Option<(i64, Vec<QueueRow>)>,
}

/// The adds answered since the last frame (the workers write them, [`pump_queue_add`] takes them all).
pub(super) static ADD_SLOT: Mutex<Vec<AddLanding>> = Mutex::new(Vec::new());

/// **Add `row` to the playing queue at `at`.** MAIN THREAD. See the module doc.
pub fn add_to_queue(ps: &mut PlaybackSession, row: QueueRow, at: QueueAddAt) -> QueueAddOutcome {
    if ps.request.as_ref().and_then(|r| r.track.as_ref()).is_none()
        || row.kind != "track" || row.rk.is_empty() || row.part.is_empty() {
        return QueueAddOutcome::NotPlaying;
    }
    let (sid, rk, item_id) = (cur_sid(ps), cur_rk(ps), pq_item_id(ps));
    let current = plx_plex::plex::queue_index_of(&ps.queue, item_id.parse().unwrap_or(0), sid, &rk);
    let place = match at {
        QueueAddAt::Next => current.map_or(ps.queue.len(), |n| n + 1),
        QueueAddAt::Last => ps.queue.len(),
    };
    let added_rk = row.rk.clone();
    // A row the server has not numbered: item id 0, which no server row carries.
    ps.queue.insert(place.min(ps.queue.len()), QueueRow { item_id: 0, ..row });
    let rows = ps.queue.clone();
    if let Some(queue) = ps.request.as_mut().and_then(|r| r.track.as_mut()) {
        *queue = queue.with_rows(&rows);
    }
    crate::player::log(&format!("music: added rk={added_rk} {}", if at == QueueAddAt::Next { "next" } else { "last" }));
    let pq = pq_id(ps);
    let Some(id) = pq.parse::<i64>().ok().filter(|id| *id > 0) else { return QueueAddOutcome::AddedHere };
    let (Some(client), machine) = (cur_client(ps), resolved_machine_id(ps, sid)) else {
        return QueueAddOutcome::AddedHere;
    };
    plx_base::task::spawn_small_or_inline(
        "pq-add",
        const { &plx_base::task::BlockingLabel::new("play queue add (worker thread refused)") },
        move || {
            let answer = client.add_to_play_queue(id, &machine, &added_rk, at == QueueAddAt::Next, &rk)
                .map(|queue| (queue.version, queue.items));
            if answer.is_none() {
                crate::player::log("music: the server did not add to the queue; the row plays from here");
            }
            ADD_SLOT.lock().unwrap_or_else(|e| e.into_inner()).push(AddLanding { sid, pq_id: pq, item_id, answer });
        },
    );
    QueueAddOutcome::Added
}

/// **Land the answered adds** (MAIN THREAD, once a frame): each one's rows replace the session's only while its
/// queue is still the one asked of, the same row still plays, the answer holds that row, and its version is newer.
/// A refused add changes nothing: the row the app added stays. `true` when the rows changed.
pub fn pump_queue_add(ps: &mut PlaybackSession) -> bool {
    let landings = std::mem::take(&mut *ADD_SLOT.lock().unwrap_or_else(|e| e.into_inner()));
    let mut changed = false;
    for landing in landings {
        if landing.sid != cur_sid(ps) || landing.pq_id != ps.pq_id || landing.item_id != ps.pq_item_id {
            continue;
        }
        let Some((version, rows)) = landing.answer else { continue };
        if (version > 0 && version <= ps.pq_version) || !rows.iter().any(|row| row.item_id.to_string() == landing.item_id) {
            continue;
        }
        if let Some(queue) = ps.request.as_mut().and_then(|r| r.track.as_mut()) {
            *queue = queue.with_rows(&rows);
        }
        ps.queue = rows;
        if version > 0 {
            ps.pq_version = version;
        }
        changed = true;
    }
    changed
}

#[cfg(test)]
#[path = "queue_add_tests.rs"]
mod tests;
