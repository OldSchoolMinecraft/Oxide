//! Options > Language: release 1.6.4's languages (`lang`), chosen from its list and fetched
//! in the background the first time each is wanted.

use super::*;

impl App {
    /// At startup: the saved language, from the data folder if it is there, else fetched.
    pub(crate) fn start_language(&mut self) {
        let code = self.gui.options.language.clone();
        if !lang::apply(&code) {
            self.fetch_language(Some(code));
        }
    }

    /// The Language screen, with the languages known so far; the full list and the font
    /// their names are written in are fetched if they are not there yet.
    pub(super) fn open_languages(&mut self) {
        self.gui.languages = lang::languages();
        self.gui.language_notice.clear();
        self.gui.list = Default::default();
        self.gui.screen = gui::Screen::Language;
        self.fetch_language(None);
    }

    /// A language of the list is chosen: it is kept in the options and used at once, or once
    /// it has been fetched.
    pub(super) fn pick_language(&mut self, row: usize) {
        let Some(language) = self.gui.languages.get(row) else {
            return;
        };
        let code = language.code.clone();
        self.gui.options.language = code.clone();
        self.persist_options();
        if lang::apply(&code) {
            self.gui.language_notice.clear();
            // The list and font may still be missing for an English player.
            self.fetch_language(None);
        } else {
            self.fetch_language(Some(code));
        }
    }

    /// Fetches what is missing of the list, the font and `code`'s translations.
    #[cfg(not(target_arch = "wasm32"))]
    fn fetch_language(&mut self, code: Option<String>) {
        if !lang::fetch::missing(code.as_deref()) {
            return;
        }
        if settings::offline() {
            self.gui.language_notice = "Offline mode is on: languages are not downloaded".into();
            return;
        }
        self.gui.language_notice = "Downloading...".into();
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(lang::fetch::ensure_files(code.as_deref()));
            let _ = wake.send_event(());
        });
        self.language_job = Some(rx);
    }

    /// The web build has only what its data folder holds.
    #[cfg(target_arch = "wasm32")]
    fn fetch_language(&mut self, _code: Option<String>) {}

    /// Each frame: a finished fetch is put to use, and glyph pages that changed go to the
    /// renderer.
    pub(super) fn poll_language(&mut self) {
        if let Some(result) = self
            .language_job
            .as_ref()
            .and_then(|job| job.try_recv().ok())
        {
            self.language_job = None;
            match result {
                Ok(()) => {
                    self.gui.language_notice.clear();
                    lang::apply(&self.gui.options.language);
                    self.gui.languages = lang::languages();
                }
                Err(error) => {
                    eprintln!("Language download failed: {error:#}");
                    self.gui.language_notice = format!("Download failed: {error}");
                }
            }
        }
        // Both are asked, so neither change is left for a second reload.
        let changed = [lang::font_changed(), creative_inventory::textures_changed()];
        if let Some(renderer) = &mut self.renderer
            && changed.contains(&true)
        {
            renderer.reload_assets(&self.atlas);
        }
    }
}
