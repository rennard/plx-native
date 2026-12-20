//! **The mini-player bar** (`docs/music-plan.md`, stage 8): a music track that plays on after its player page was
//! left, shown as a bar along the bottom of every page (`plx_appkit::mini_player`).
//!
//! **What it owns** is one fact, [`MusicBar::holds`]: the session's music track is KEPT, playing with no player page.
//! - It is set when BACK on a music player asks to minimise ([`minimise`], `PlayerReq::Minimise`) and the track can
//!   be kept ([`can_keep`]: playing, paused or on its way, nothing failed). Otherwise BACK leaves as Exit does.
//! - It ends when the player page is shown again ([`open_player`]), when STOP is pressed, when what follows the
//!   last track is nothing ([`finish`]), on the frame the session is no longer a music track (a Play of anything
//!   else stops it: `content::clear_engine_for_play` stops an engine no page holds) ([`settle`]), and when the
//!   account's own pages come up: a change of profile, a sign-in or a sign-out stops the music ([`ends_on`]).
//!
//! **Where it shows** ([`shows_over`]): over every page but the player's own and the account's gates (sign-in, the
//! profile picker, first-run), which belong to no profile's music.
//!
//! **While it holds**, the engine is owned as the player page owns it: the end of a track starts what follows under
//! the bar ([`finish`], from the loop's end-of-stream arm), a step starts nothing on screen (`playback::enter_player`
//! asks [`MusicBar::holds`] before it pushes a player for a play that is not a fresh one), and the off-route backstop
//! does not bring the player back (`run::finish_landed_play`).
//!
//! **Keys and the pointer** ([`key`], [`click`]), on every page while the bar shows and no surface is up: PLAY,
//! PAUSE and PLAYPAUSE pause and play, STOP stops, REW and FF step the queue; a click on the bar opens the player.
//! A DOWN that a page could not take at its foot (`Dispatcher::take_edge_down`) gives the bar focus: then OK opens the
//! player, LEFT and RIGHT step the queue, and UP or BACK give focus back to the page.
//!
//! Removing the bar is removing this module and its calls: `PlayerReq::Minimise` then performs Exit, and the queue
//! (`route::queue_add`) is untouched.

use plx_screens::registry::AppArg;
use plx_ui::consts::Key;

/// The bar's state: whether a kept track plays under it, whether it has focus, and what it draws.
#[derive(Debug, Default)]
pub(crate) struct MusicBar {
    kept: bool,
    focused: bool,
    /// What the bar draws, taken once a frame by [`settle`] (the chrome pass that draws it holds no session).
    shown: Option<Shown>,
}

/// What the bar draws: the playing track's cover, title and artist, how far through it is, and whether it is paused.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    sid: u16,
    thumb: String,
    title: String,
    artist: String,
    /// The second of the track, so the progress line moves once a second (a change of it is a new picture).
    second: i64,
    progress: f32,
    paused: bool,
    focused: bool,
}

impl MusicBar {
    /// **A kept music track plays under the bar**: kept, and the session still a music track.
    pub(crate) fn holds(&self, ps: &plx_media::route::PlaybackSession) -> bool {
        self.kept && plx_media::route::is_music(ps)
    }
    pub(crate) fn focused(&self) -> bool { self.focused && self.kept }
    fn keep(&mut self) { self.kept = true; self.focused = false; }
    fn release(&mut self) { self.kept = false; self.focused = false; }
    /// Keep the session's track, as [`minimise`] does, for a case that sets the session up by hand.
    #[cfg(all(test, feature = "sim"))]
    pub(crate) fn keep_for_test(&mut self) { self.keep(); }
    /// Whether the bar draws this frame (what [`settle`] took).
    #[cfg(all(test, feature = "sim"))]
    pub(crate) fn shows_for_test(&self) -> bool { self.shown.is_some() }
}

/// **Does the bar show over a page of `route`?** Not over the player's own page, and not over the account's gates
/// (sign-in, the profile picker, first-run): those are no profile's pages, so they carry no profile's music.
pub(crate) fn shows_over(route: &AppArg) -> bool {
    !matches!(route, AppArg::Player) && !is_account_gate(route)
}

/// The account's own pages: sign-in, the profile picker and first-run.
fn is_account_gate(route: &AppArg) -> bool {
    matches!(route, AppArg::Login | AppArg::Profiles | AppArg::Onboard)
}

/// **Does the kept track end now?** When the app is on one of the account's gates with a track kept: the track was
/// the outgoing profile's (change profile, sign in, sign out and erasing local data all go there). One rule at the
/// gate, rather than one call per way out, so a way out added later ends the music too.
pub(crate) fn ends_on(bar: &MusicBar, ps: &plx_media::route::PlaybackSession, route: &AppArg) -> bool {
    bar.holds(ps) && is_account_gate(route)
}

/// **The account changes**: a kept track was the outgoing profile's, so it stops and the bar goes; nothing when no
/// track is kept. Called by change profile, sign in and sign out when they are asked, before the gate page they park
/// lands (frames later, at the dip's floor: in between, a track's end would start the next one under credentials
/// already gone), and by the loop's backstop [`ends_on`] for any other way onto the gates.
pub(crate) fn end_for_account(
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    repause_at: &mut i64,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    if !bridge.retained.music_bar.holds(&player.session) { return; }
    plx_base::eventlog::log("music: the account changed under the bar");
    stop(player, pa, repause_at, pages, bridge);
}

/// **Can the playing track be kept when its page is left?** A music track that is playing, paused or on its way;
/// never one that failed or has nothing to play.
pub(crate) fn can_keep(ps: &plx_media::route::PlaybackSession) -> bool {
    use plx_media::player::PlaybackState as S;
    plx_media::route::is_music(ps) && plx_media::route::failure(ps).is_none() && matches!(plx_media::player::state(ps),
        S::Resolving | S::Connecting | S::Buffering | S::Seeking | S::Playing | S::Paused)
}

/// **BACK on a music player** (`PlayerReq::Minimise`): keep the track under the bar and return to the page the play
/// was started from; or, when it cannot be kept, leave as Exit does.
pub(crate) fn minimise(
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    repause_at: &mut i64,
    refresh_hubs: &mut bool,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    if !can_keep(&player.session) {
        super::playback::exit_player(player, pa, repause_at, refresh_hubs, pages);
        return;
    }
    super::playback::close_player_overlays(pages);
    super::playback::return_from_player(pages);
    bridge.retained.music_bar.keep();
    plx_base::eventlog::log("music: minimised to the bar");
}

/// **Open the player on the kept track**: the player page goes on top of the page the bar was over, and owns the
/// track again (BACK there minimises once more).
pub(crate) fn open_player(
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    bridge.retained.music_bar.release();
    super::playback::enter_player(pages, bridge, super::playback::Origin::Here, None);
}

/// **The kept track ended**: what follows it plays under the bar (`playback::play_music_successor`); after the last
/// track with nothing to follow, the music stops and the bar goes.
pub(crate) fn finish(
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    repause_at: &mut i64,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    player.session.finish_metric_request(plx_media::player::attempt_metrics::RequestOutcome::Ended);
    pa.sync_request_metrics(&mut player.session);
    if super::playback::play_music_successor(&mut player.session, pa, pages, bridge) {
        return;
    }
    stop(player, pa, repause_at, pages, bridge);
}

/// Stop the kept track and take the bar away.
fn stop(
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    repause_at: &mut i64,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    super::playback::stop_player_resources(player, pa, repause_at, pages);
    bridge.retained.music_bar.release();
    plx_base::eventlog::log("music: the bar's track stopped");
}

/// **Once a frame**: the bar lets go of a session that is no longer a kept music track, or whose player page is up
/// again, gives up focus while a surface is up, and takes what it draws; `true` when the bar's picture changed
/// (shown or gone, a new track, paused or playing, focus, or its progress moved a second).
pub(crate) fn settle(
    bar: &mut MusicBar,
    ps: &plx_media::route::PlaybackSession,
    pa: &plx_media::player::adapter::PlayerAdapter,
    player_mounted: bool,
    surface_up: bool,
) -> bool {
    let gone = !plx_media::route::is_music(ps)
        || (plx_media::player::state(ps) == plx_media::player::PlaybackState::Idle && !plx_media::route::play_pending());
    if bar.kept && (player_mounted || gone) {
        bar.release();
    }
    if surface_up {
        bar.focused = false;
    }
    let shown = shown(bar, ps, pa);
    let changed = shown != bar.shown;
    bar.shown = shown;
    changed
}

/// What the bar draws now, `None` while it does not show.
fn shown(bar: &MusicBar, ps: &plx_media::route::PlaybackSession, pa: &plx_media::player::adapter::PlayerAdapter)
    -> Option<Shown> {
    if !bar.holds(ps) {
        return None;
    }
    let row = plx_media::route::playing_track_row(ps)?;
    let position = plx_media::player::playpos_ns(ps).unwrap_or(0);
    let duration = plx_media::player::duration_ns(ps).filter(|d| *d > 0).unwrap_or(row.dur_ms.saturating_mul(1_000_000));
    let second = position / 1_000_000_000;
    Some(Shown {
        sid: row.sid.raw(),
        artist: if row.show_title.is_empty() { row.parent_title.clone() } else { row.show_title.clone() },
        thumb: row.thumb,
        title: row.title,
        second,
        // whole seconds, so the picture changes when the second does and not on every frame
        progress: if duration > 0 { (second * 1_000_000_000) as f32 / duration as f32 } else { 0.0 },
        paused: plx_media::player::transport::viewer_paused_for(ps, pa),
        focused: bar.focused(),
    })
}

/// **Draw the bar** (the page foot, over the pages [`shows_over`] names), from what [`settle`] took this frame.
pub(crate) fn draw(bar: &MusicBar, p: plx_ui::Painter) {
    let Some(shown) = &bar.shown else { return };
    plx_appkit::mini_player::draw(p, &plx_appkit::mini_player::MiniPlayer {
        sid: shown.sid, thumb: &shown.thumb, title: &shown.title, artist: &shown.artist,
        progress: shown.progress, paused: shown.paused, focused: shown.focused,
    });
}

/// **A key while the bar shows** (no player page, no surface up). `true` when the bar took it.
pub(crate) fn key(
    key: Key,
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    repause_at: &mut i64,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) -> bool {
    if !bridge.retained.music_bar.holds(&player.session) || pages.surface_up()
        || super::bridge::player(pages).is_some() {
        return false;
    }
    let focused = bridge.retained.music_bar.focused();
    let toggle = |player: &mut plx_media::player::machine::Player, pa: &mut plx_media::player::adapter::PlayerAdapter, play| {
        let paused = plx_media::player::transport::viewer_paused_for(&player.session, pa);
        let target = plx_media::player::transport::transport_target(play, paused);
        plx_media::player::transport::set_transport_paused(&mut player.session, pa, target);
    };
    match key {
        Key::Play => toggle(player, pa, Some(true)),
        Key::Pause => toggle(player, pa, Some(false)),
        Key::PlayPause => toggle(player, pa, None),
        Key::Stop => stop(player, pa, repause_at, pages, bridge),
        Key::Left { alt: true } => step(player, pa, plx_media::route::QueueStep::Previous, pages, bridge),
        Key::Right { alt: true } => step(player, pa, plx_media::route::QueueStep::Next, pages, bridge),
        Key::Ok if focused => open_player(pages, bridge),
        Key::Left { alt: false } if focused => step(player, pa, plx_media::route::QueueStep::Previous, pages, bridge),
        Key::Right { alt: false } if focused => step(player, pa, plx_media::route::QueueStep::Next, pages, bridge),
        Key::Up | Key::Back if focused => bridge.retained.music_bar.focused = false,
        // Focused, every other key stays with the bar: the page under it has no focus to act on.
        _ if focused => {}
        _ => return false,
    }
    true
}

/// A queue step from the bar: the neighbouring track plays under it.
fn step(
    player: &mut plx_media::player::machine::Player,
    pa: &mut plx_media::player::adapter::PlayerAdapter,
    direction: plx_media::route::QueueStep,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) {
    super::playback::queue_transport::step(&mut player.session, pa, direction, pages, bridge);
}

/// **A DOWN no page could take at its foot**: the bar takes focus, while it shows. `true` when it did.
pub(crate) fn take_focus(bar: &mut MusicBar, ps: &plx_media::route::PlaybackSession) -> bool {
    if !bar.holds(ps) || bar.focused { return false; }
    bar.focused = true;
    true
}

/// **A click at `(x, y)`**: on the bar it opens the player. `true` when the bar took it.
pub(crate) fn click(
    x: f32,
    y: f32,
    ps: &plx_media::route::PlaybackSession,
    pages: &mut plx_ui::dispatch::Dispatcher<super::bridge::AppHost>,
    bridge: &mut super::bridge::Bridge,
) -> bool {
    if !bridge.retained.music_bar.holds(ps) || pages.surface_up() || super::bridge::player(pages).is_some()
        || !plx_appkit::mini_player::hit(x, y) {
        return false;
    }
    open_player(pages, bridge);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The bar holds only a kept music track, and lets go of it** when the player page is back or the session is
    /// no longer music.
    #[test]
    fn the_bar_lets_go_when_the_player_is_back_or_the_music_is_gone() {
        let _g = plx_base::testlock::serial();
        let ps = plx_media::route::PlaybackSession::IDLE;
        let mut bar = MusicBar::default();
        assert!(!bar.holds(&ps), "nothing kept");
        bar.keep();
        assert!(!bar.holds(&ps), "kept, but no music track is the session's");
        // SAFETY: this serial test thread owns its no-sink player adapter.
        let pa = plx_media::player::adapter::PlayerAdapter::new(unsafe { plx_base::task::MainThread::assume() });
        assert!(!settle(&mut bar, &ps, &pa, false, false), "it never showed, so its picture did not change");
        assert!(!bar.kept, "but it let go of a session that is no music");
        bar.keep();
        bar.focused = true;
        settle(&mut bar, &ps, &pa, true, false);
        assert!(!bar.kept && !bar.focused(), "the player page is back");
        assert!(!take_focus(&mut bar, &ps), "no focus for a bar that does not show");
    }

    /// **The bar is no profile's on the account's gates**: it shows over a profile's pages, never over the player's
    /// own, sign-in, the profile picker or first-run.
    #[test]
    fn the_bar_shows_over_a_profiles_pages_and_not_over_the_gates() {
        for (name, page) in [("Home", AppArg::Home), ("Library", AppArg::Library), ("Search", AppArg::Search),
            ("Watchlist", AppArg::Watchlist)] {
            assert!(shows_over(&page), "{name}");
        }
        for (name, page) in [("Player", AppArg::Player), ("Login", AppArg::Login), ("Profiles", AppArg::Profiles),
            ("Onboard", AppArg::Onboard)] {
            assert!(!shows_over(&page), "{name}");
        }
    }

    /// Nothing is kept that is not a music track playing: an idle session cannot be minimised.
    #[test]
    fn an_idle_session_cannot_be_kept() {
        let _g = plx_base::testlock::serial();
        assert!(!can_keep(&plx_media::route::PlaybackSession::IDLE));
    }
}
