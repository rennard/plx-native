// The mini-player bar and the account (`app::music_bar`, `docs/music-plan.md` stage 8): a track kept under the bar
// belongs to the profile that started it. Included into `run::lifecycle_regression_tests`, whose `app`, `step` and
// `settle` drive the real loop.

/// A music track playing under the bar on Home, as BACK on its player leaves it (`music_bar::minimise`).
fn keep_a_track(app: &mut App, t: &mut u32) {
    super::super::bridge::nav_root(&mut app.pages, AppArg::Home);
    settle(app, t);
    let sid = plx_plex::plex::ServerId::from_raw(0);
    let row = plx_plex::plex::QueueRow {
        sid, rk: "501".into(), kind: "track".into(), title: "T1".into(), dur_ms: 241_000,
        show_title: "Artist".into(), parent_title: "Album".into(),
        part: "/library/parts/501/1/file.flac".into(), acodec: "flac".into(), ..Default::default()
    };
    plx_media::route::mark_track_for_test(&mut app.player.session, plx_media::route::TrackQueue::new(vec![row]), sid, "501");
    plx_media::player::swap_state_for_test(&mut app.player.session, plx_media::player::PlaybackState::Playing);
    app.bridge.music_bar.keep_for_test();
    step(app, t, vec![]);
    assert!(app.bridge.music_bar.holds(&app.player.session) && app.bridge.music_bar.shows_for_test(),
        "premise: a kept track plays under the bar");
}

/// Run one of the account's requests as the loop does, with the app's own player and engine in hand.
fn account_request(app: &mut App, req: plx_screens::registry::LoopReq) {
    let mut bridge = app.runtime.bridge(&mut app.bridge);
    let _ = super::execute_loop_command(req, &mut app.pages, &mut bridge, &mut crate::app::content::CommandResources {
        player: &mut app.player, adapters: &mut app.adapters, menu_play_await: &mut app.menu_play_await,
        playback: &mut crate::app::playback::LivePlaybackResources,
        repause_at: &mut app.repause_at, refresh_hubs: &mut app.refresh_hubs, ptr: &mut app.ptr,
        rec: &mut app.rec, boot_initial: &mut app.boot_initial, theme_music: &mut app.theme_music,
    });
}

fn assert_ended(app: &App, what: &str) {
    assert!(!app.bridge.music_bar.holds(&app.player.session), "{what}: the bar let go of the track");
    assert_eq!(plx_media::player::state(&app.player.session), plx_media::player::PlaybackState::Idle,
        "{what}: the music stopped");
}

/// **Leaving the account ends the kept track, at the request.** Change profile, sign in, sign out and erasing local
/// data (whose sweep signs the account out) each stop the
/// music the outgoing profile was playing when they are asked, not when the gate page they park lands: on the set
/// that page lands at the dip's floor, frames later, and in between a track's end would start the next one under
/// credentials that are already gone. The gate page then shows no bar.
#[test]
fn a_kept_track_ends_when_the_account_changes() {
    for (what, req) in [
        ("change profile", plx_screens::registry::LoopReq::AccountChangeProfile),
        ("sign in", plx_screens::registry::LoopReq::AccountSignIn),
        ("sign out", plx_screens::registry::LoopReq::AccountSignOut),
        ("delete all local data", plx_screens::registry::LoopReq::DeleteAllLocalData),
    ] {
        let _serial = plx_base::testlock::serial();
        let mut app = app();
        let mut t = 0;
        keep_a_track(&mut app, &mut t);
        account_request(&mut app, req);
        assert_ended(&app, what);
        step(&mut app, &mut t, vec![]);
        assert!(!app.bridge.music_bar.shows_for_test(), "{what}: no bar");
    }
}

/// **Any way onto the account's gates ends the kept track** (`music_bar::ends_on`, the loop's backstop): a gate page
/// that comes up by a path that stopped nothing itself still stops the outgoing profile's music on its frame.
#[test]
fn a_gate_page_ends_a_kept_track_however_it_came_up() {
    for (what, gate) in [("sign-in", AppArg::Login), ("profile picker", AppArg::Profiles)] {
        let _serial = plx_base::testlock::serial();
        let mut app = app();
        let mut t = 0;
        keep_a_track(&mut app, &mut t);
        super::super::bridge::nav_root(&mut app.pages, gate);
        step(&mut app, &mut t, vec![]);
        assert_ended(&app, what);
        assert!(!app.bridge.music_bar.shows_for_test(), "{what}: no bar over the gate");
    }
}
