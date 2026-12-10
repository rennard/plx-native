//! **The music half of the player screen** (`docs/music-plan.md`, stage 3): a music track plays on this page
//! like a film, through the same session, transport and scrubber, with two differences, both decided here.
//!
//! - **The HUD is `builtin:music`**, whatever HUD the viewer chose: the artist and album over the track's title,
//!   the shared playbar with the time played and the time left, and Shuffle, Previous, play/pause, Next and
//!   Repeat (format 1.3)
//!   (`appkit/src/hud_format/fixtures/music/hud.json`). It places no track or subtitle menu, no More and no
//!   section, so none can be reached. It is a package like any other, read for the music vocabulary
//!   (`hud_format::reach::Vocabulary::Music`), so the scrubber, the row, focus, pointer stops and accessibility
//!   are the page's own, unchanged. The page holds both compiles and draws from the one the session asks for
//!   ([`PlayerScreen::sync_hud`]), from the press on (`route::is_music` reads the request).
//! - **The album art is the ground** (`plx_ui::art_ground`), the lowest layer, at full strength for as long as the
//!   track plays: a track has no picture to fade it out for. The transport stays up over it
//!   ([`PlayerScreen::hud_up`]): with no picture there is nothing for it to uncover.
//!
//! Previous and Next step through the session's queue (the server's audio queue of the album, shuffled when shuffle
//! is on; the album's own rows when the server refused one), with the
//! shared queue transport; they come and go as a pair, exactly as an episode's do (`Controls::now`).
use super::*;

impl PlayerScreen {
    /// **The music mode's HUD** (`builtin:music`, `player_hud::loaded::load_music`), handed in at mount beside the
    /// viewer's. A page built without one draws a track with the viewer's HUD.
    pub fn with_music_hud(mut self, music: std::sync::Arc<plx_appkit::hud_format::compile::Compiled>) -> Self {
        self.music_hud = music;
        self.compiled = std::sync::Arc::clone(&self.viewer_hud);
        self
    }

    /// **Draw from the HUD the session asks for**: the music HUD for a track, the viewer's for anything else. Asked
    /// at the head of every step and draw; it only moves [`Self::compiled`] when the answer changes, and a change
    /// closes any section and seats the row afresh, since the two HUDs share no layout.
    pub(super) fn sync_hud(&mut self, ps: &plx_media::route::PlaybackSession) {
        let want = if plx_media::route::is_music(ps) { &self.music_hud } else { &self.viewer_hud };
        if !std::sync::Arc::ptr_eq(&self.compiled, want) {
            self.compiled = std::sync::Arc::clone(want);
            self.hud.sections = super::input::Sections::NONE;
        }
    }

    /// Paint the album art as the ground: the lowest layer, under the transport and its scrim.
    pub(super) fn draw_music_art<H: PlayerLike>(&self, ps: &plx_media::route::PlaybackSession, f: &DrawFrame<'_, '_, H>) {
        match plx_media::route::playing_track(ps) {
            Some(row) => plx_ui::art_ground::draw(f.painter, row.sid.raw(), &row.thumb, 1.0),
            None => plx_ui::art_ground::draw(f.painter, 0, "", 1.0),
        };
    }
}
