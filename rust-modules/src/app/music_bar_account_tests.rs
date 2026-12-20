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

/// **Leaving the account ends the kept track.** Change profile, sign in and sign out each take the app to the
/// profile picker or the sign-in page; the music the outgoing profile was playing stops there, and the bar goes,
/// rather than playing on under the gate and the next profile's pages with the last one's cover and title.
#[test]
fn a_kept_track_ends_when_the_account_changes() {
    for req in [
        plx_screens::registry::LoopReq::AccountChangeProfile,
        plx_screens::registry::LoopReq::AccountSignIn,
        plx_screens::registry::LoopReq::AccountSignOut,
    ] {
        let _serial = plx_base::testlock::serial();
        let mut app = app();
        let mut t = 0;
        keep_a_track(&mut app, &mut t);
        let mut resources = crate::app::bridge::test_support::TestCommandResources::new();
        let _ = super::execute_loop_command(req.clone(), &mut app.pages,
            &mut app.runtime.bridge(&mut app.bridge), &mut resources.borrow());
        step(&mut app, &mut t, vec![]);
        assert!(matches!(app.route(), AppArg::Login | AppArg::Profiles), "{req:?}: premise, a gate page is up");
        assert!(!app.bridge.music_bar.holds(&app.player.session), "{req:?}: the bar let go of the track");
        assert!(!app.bridge.music_bar.shows_for_test(), "{req:?}: the bar is gone");
        assert_eq!(plx_media::player::state(&app.player.session), plx_media::player::PlaybackState::Idle,
            "{req:?}: the music stopped");
    }
}
