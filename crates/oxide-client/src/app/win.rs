//! The end of the game, as Release 1.0 has it when the player leaves the End by the dragon's
//! portal: the player's jar's poem and credits go by, if there is one, and then they are home.

use super::*;

impl App {
    /// Starts it, moves it on, and ends it. Once a frame.
    pub(super) fn update_win(&mut self) {
        let left = self.remote.as_ref().is_some_and(|s| s.left_the_end());
        if !left {
            self.win = None;
            return;
        }
        let height = hud::gui_size(self.window_size).1.1;
        match &mut self.win {
            Some(win) => {
                let now = Instant::now();
                let seconds = (now - std::mem::replace(&mut win.last, now)).as_secs_f32();
                if win.advance(seconds.min(0.25), height) {
                    self.end_win();
                }
            }
            None => {
                self.win = win_screen::WinScreen::from_jar(
                    &self.gui.options.username,
                    &self.atlas.ui.glyph_widths,
                );
                if self.win.is_none() {
                    self.end_win();
                }
            }
        }
    }

    pub(super) fn end_win(&mut self) {
        self.win = None;
        if let Some(session) = &mut self.remote
            && let Err(error) = session.go_home_from_the_end()
        {
            self.gui.error = format!("{error:#}");
            self.gui.screen = gui::Screen::Error;
        }
    }
}
