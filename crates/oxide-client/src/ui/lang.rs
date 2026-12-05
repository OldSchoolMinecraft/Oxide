//! Languages, as release 1.6.4 has them: its translations, chosen under Options > Language.
//!
//! Beta 1.7.3 speaks English only. 1.6.4 keeps a `.lang` file a language (`key=value` lines)
//! and names the languages in `pack.mcmeta`; both are Mojang's and are not part of Oxide.
//! They are read from `lang` in the data folder, where `fetch` puts them from Mojang's own
//! servers the first time they are wanted, or where they can be put by hand:
//!
//! - `languages.json`: 1.6.4's `pack.mcmeta`, the list of languages.
//! - `xx_XX.lang`: a language.
//! - `font/glyph_sizes.bin` and `font/unicode_page_xx.png`: 1.6.4's Unicode font, for the
//!   letters Beta's own font does not have.
//!
//! Oxide's screens are written in English. What they draw is looked up as English text in
//! `data/lang-keys.tsv`, which names the 1.6.4 key each of Oxide's strings and Beta's item
//! names is translated by (`scripts/build-lang-index.py` makes it), and that key's text in
//! the chosen language is drawn in its place. "Label: Value" and "Label..." are translated
//! by their parts. A string with no key stays as it is, so Oxide's own additions are in
//! English in every language. Only screens translate (`translating`): chat, signs and names
//! are drawn as they are.
use std::{
    borrow::Cow,
    cell::Cell,
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

#[cfg(not(target_arch = "wasm32"))]
pub mod fetch;

/// The language Oxide is written in, which needs no file.
pub const ENGLISH: &str = "en_US";
/// The most glyph pages kept on the GPU at once.
const MAX_PAGES: usize = 128;

/// One of `pack.mcmeta`'s languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub name: String,
    pub region: String,
    /// Written right to left.
    pub bidirectional: bool,
}

impl Language {
    pub fn english() -> Self {
        Self {
            code: ENGLISH.into(),
            name: "English".into(),
            region: "US".into(),
            bidirectional: false,
        }
    }
    /// Language.toString, as GuiLanguage lists it.
    pub fn label(&self) -> String {
        format!("{} ({})", self.name, self.region)
    }
}

/// A language code as 1.6.4 writes them: `en_US`, `tlh_AA`. Nothing else names a file.
pub fn valid_code(code: &str) -> bool {
    let Some((language, region)) = code.split_once('_') else {
        return false;
    };
    (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.len() == 2
        && region.bytes().all(|b| b.is_ascii_uppercase())
}

/// `lang` in the data folder.
pub fn folder() -> PathBuf {
    crate::settings::root().join("lang")
}

/// The languages `pack.mcmeta` names, in the order of their codes, as LanguageManager's
/// sorted set gives them. English is always among them.
pub fn parse_list(json: &str) -> Vec<Language> {
    let mut languages: Vec<Language> = serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|meta| meta.get("language").and_then(|l| l.as_object()).cloned())
        .into_iter()
        .flatten()
        .filter(|(code, _)| valid_code(code))
        .map(|(code, entry)| {
            let text = |key: &str| {
                let value = entry.get(key).and_then(|v| v.as_str()).unwrap_or_default();
                value.chars().filter(|c| !c.is_control()).take(64).collect()
            };
            Language {
                name: text("name"),
                region: text("region"),
                bidirectional: entry
                    .get("bidirectional")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                code,
            }
        })
        .collect();
    if !languages.iter().any(|l| l.code == ENGLISH) {
        languages.push(Language::english());
    }
    languages.sort_by(|a, b| a.code.cmp(&b.code));
    languages
}

/// The languages to choose from: the list in the data folder, or English alone without one.
pub fn languages() -> Vec<Language> {
    crate::fs::read_to_string(folder().join("languages.json"))
        .map_or_else(|_| vec![Language::english()], |json| parse_list(&json))
}

/// Locale.loadLocaleData: `key=value` lines, `#` for comments.
fn parse_lang(text: &str) -> HashMap<String, String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// A language's translations.
pub struct Table {
    pub language: Language,
    entries: HashMap<String, String>,
}

impl Table {
    pub fn new(language: Language, text: &str) -> Self {
        Self {
            language,
            entries: parse_lang(text),
        }
    }
    /// The text of a 1.6.4 key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }
    /// One of Oxide's English strings in this language, if 1.6.4 has it.
    fn english(&self, text: &str) -> Option<&str> {
        index().get(text).and_then(|key| self.get(key))
    }
    /// A string a screen draws: itself, or by its parts when it is "Label: Value" or
    /// "Label...".
    fn translate(&self, text: &str) -> Option<String> {
        if let Some(whole) = self.english(text) {
            return Some(whole.to_owned());
        }
        if let Some((label, value)) = text.split_once(": ") {
            let (l, v) = (self.english(label), self.english(value));
            if l.is_some() || v.is_some() {
                return Some(format!("{}: {}", l.unwrap_or(label), v.unwrap_or(value)));
            }
        }
        let stem = text.strip_suffix("...")?;
        self.english(stem).map(|stem| format!("{stem}..."))
    }
    /// A string a screen draws, as this language shows it: translated, and in the order it
    /// is seen when the language is written right to left.
    fn shown<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let translated = self.translate(text);
        let logical = translated.as_deref().unwrap_or(text);
        if logical.chars().any(right_to_left) {
            return Cow::Owned(visual_order(logical));
        }
        translated.map_or(Cow::Borrowed(text), Cow::Owned)
    }
    /// Locale.checkUnicode: more than a tenth of its letters are past Latin-1.
    fn unicode(&self) -> bool {
        let (mut past, mut all) = (0_usize, 0_usize);
        for c in self.entries.values().flat_map(|value| value.chars()) {
            all += 1;
            past += usize::from(c as u32 >= 256);
        }
        all > 0 && past * 10 > all
    }
    /// The glyph pages its text is written with, beyond Beta's own font: every page of a
    /// language drawn in the Unicode font throughout, Latin's included.
    fn pages(&self) -> BTreeSet<u8> {
        let mut pages = pages_of(self.entries.values().map(String::as_str));
        if self.unicode() {
            pages.insert(0);
            pages.extend(
                self.entries
                    .values()
                    .flat_map(|value| value.chars())
                    .filter(|&c| (c as u32) < 0x10000)
                    .map(|c| (c as u32 >> 8) as u8),
            );
        }
        pages
    }
}

/// The pages of 1.6.4's Unicode font that hold the letters Beta's font lacks.
fn pages_of<'a>(texts: impl Iterator<Item = &'a str>) -> BTreeSet<u8> {
    texts
        .flat_map(str::chars)
        .filter(|&c| (c as u32) < 0x10000 && crate::hud::font_glyph(c).is_none())
        .map(|c| (c as u32 >> 8) as u8)
        .collect()
}

/// Oxide's English strings and the 1.6.4 keys that translate them.
fn index() -> &'static HashMap<&'static str, &'static str> {
    static INDEX: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    INDEX.get_or_init(|| {
        include_str!("../../../../data/lang-keys.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    })
}

fn active_slot() -> &'static RwLock<Option<Arc<Table>>> {
    static ACTIVE: RwLock<Option<Arc<Table>>> = RwLock::new(None);
    &ACTIVE
}
/// Whether a language other than English is chosen, without taking the lock.
static TRANSLATED: AtomicBool = AtomicBool::new(false);
static UNICODE: AtomicBool = AtomicBool::new(false);

/// Makes `table` the language screens are drawn in; none is English.
pub fn set_active(table: Option<Table>) {
    TRANSLATED.store(table.is_some(), Ordering::Relaxed);
    UNICODE.store(
        table.as_ref().is_some_and(Table::unicode),
        Ordering::Relaxed,
    );
    *active_slot().write().unwrap_or_else(|e| e.into_inner()) = table.map(Arc::new);
}

pub fn active() -> Option<Arc<Table>> {
    if !TRANSLATED.load(Ordering::Relaxed) {
        return None;
    }
    active_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// The chosen language's text for a 1.6.4 key; none in English.
pub fn key(key: &str) -> Option<String> {
    active().and_then(|table| table.get(key).map(str::to_owned))
}

/// Locale.isUnicode: the chosen language is written in letters Beta's font lacks, so all of
/// its text is drawn in the Unicode font, numbers and Latin letters too.
pub fn unicode() -> bool {
    UNICODE.load(Ordering::Relaxed)
}

/// The code of the language screens are drawn in.
pub fn active_code() -> String {
    active().map_or_else(|| ENGLISH.to_owned(), |table| table.language.code.clone())
}

/// Reads a language from the data folder. English is none: Oxide's own text.
pub fn load(code: &str) -> Option<Table> {
    if code == ENGLISH || !valid_code(code) {
        return None;
    }
    let text = crate::fs::read_to_string(folder().join(format!("{code}.lang"))).ok()?;
    let language = languages()
        .into_iter()
        .find(|l| l.code == code)
        .unwrap_or_else(|| Language {
            code: code.to_owned(),
            name: code.to_owned(),
            region: String::new(),
            bidirectional: false,
        });
    Some(Table::new(language, &text))
}

/// Chooses the language `code` from what the data folder has, and the glyphs it and the
/// list of languages are written with. False when its file is not there (English stays).
pub fn apply(code: &str) -> bool {
    let table = load(code);
    let found = table.is_some() || code == ENGLISH;
    let mut pages = pages_of(languages().iter().flat_map(|l| [&*l.name, &*l.region]));
    if let Some(table) = &table {
        pages.extend(table.pages());
    }
    set_active(table);
    set_font(Font::load(&folder().join("font"), &pages));
    found
}

thread_local! {
    static TRANSLATING: Cell<u32> = const { Cell::new(0) };
}

/// While this lives, the text this thread draws is translated: a screen is being built.
pub struct Translating(());

pub fn translating() -> Translating {
    TRANSLATING.with(|depth| depth.set(depth.get() + 1));
    Translating(())
}

impl Drop for Translating {
    fn drop(&mut self) {
        TRANSLATING.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// `text` as it is drawn: in the chosen language when a screen is being built, and in the
/// order it is seen when that language is written right to left.
pub fn shown(text: &str) -> Cow<'_, str> {
    if !TRANSLATING.with(|depth| depth.get() > 0) {
        return Cow::Borrowed(text);
    }
    match active() {
        Some(table) => table.shown(text),
        None if text.chars().any(right_to_left) => Cow::Owned(visual_order(text)),
        None => Cow::Borrowed(text),
    }
}

/// Hebrew and Arabic letters, and Arabic's presentation forms.
fn right_to_left(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Arabic letters' forms in Arabic Presentation Forms-B: the letter, its isolated form, and
/// whether it joins the letter after it (four forms: isolated, final, initial, medial) or
/// only the one before (two: isolated, final).
const ARABIC: &[(u32, u32, bool)] = &[
    (0x0621, 0xFE80, false),
    (0x0622, 0xFE81, false),
    (0x0623, 0xFE83, false),
    (0x0624, 0xFE85, false),
    (0x0625, 0xFE87, false),
    (0x0626, 0xFE89, true),
    (0x0627, 0xFE8D, false),
    (0x0628, 0xFE8F, true),
    (0x0629, 0xFE93, false),
    (0x062A, 0xFE95, true),
    (0x062B, 0xFE99, true),
    (0x062C, 0xFE9D, true),
    (0x062D, 0xFEA1, true),
    (0x062E, 0xFEA5, true),
    (0x062F, 0xFEA9, false),
    (0x0630, 0xFEAB, false),
    (0x0631, 0xFEAD, false),
    (0x0632, 0xFEAF, false),
    (0x0633, 0xFEB1, true),
    (0x0634, 0xFEB5, true),
    (0x0635, 0xFEB9, true),
    (0x0636, 0xFEBD, true),
    (0x0637, 0xFEC1, true),
    (0x0638, 0xFEC5, true),
    (0x0639, 0xFEC9, true),
    (0x063A, 0xFECD, true),
    (0x0641, 0xFED1, true),
    (0x0642, 0xFED5, true),
    (0x0643, 0xFED9, true),
    (0x0644, 0xFEDD, true),
    (0x0645, 0xFEE1, true),
    (0x0646, 0xFEE5, true),
    (0x0647, 0xFEE9, true),
    (0x0648, 0xFEED, false),
    (0x0649, 0xFEEF, false),
    (0x064A, 0xFEF1, true),
];

fn arabic(c: char) -> Option<(u32, bool)> {
    ARABIC
        .iter()
        .find(|entry| entry.0 == c as u32)
        .map(|entry| (entry.1, entry.2))
}

/// ArabicShaping, as far as the letters go: each takes the form its neighbours call for,
/// and lam with alef becomes their ligature. The tiny marks above and below are skipped
/// when looking for neighbours.
fn shape(text: &[char]) -> Vec<char> {
    let mark = |c: char| matches!(c as u32, 0x064B..=0x065F | 0x0670);
    let mut shaped = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        let Some((isolated, joins_next)) = arabic(c) else {
            shaped.push(c);
            i += 1;
            continue;
        };
        let before = text[..i].iter().rev().copied().find(|&p| !mark(p));
        let after = text[i + 1..].iter().copied().find(|&n| !mark(n));
        // The letter before joins this one when it is a letter that joins forward.
        let joined_before = before.and_then(arabic).is_some_and(|(_, forward)| forward);
        // Lam and the alef after it are one glyph: isolated, or final after a joining letter.
        let ligature = match (c as u32, after.map(|n| n as u32)) {
            (0x0644, Some(0x0622)) => Some(0xFEF5),
            (0x0644, Some(0x0623)) => Some(0xFEF7),
            (0x0644, Some(0x0625)) => Some(0xFEF9),
            (0x0644, Some(0x0627)) => Some(0xFEFB),
            _ => None,
        };
        if let Some(ligature) = ligature {
            shaped.extend(char::from_u32(ligature + u32::from(joined_before)));
            // The alef, and any marks between, are in the ligature.
            i += 1;
            while i < text.len() && mark(text[i]) {
                i += 1;
            }
            i += 1;
            continue;
        }
        let joined_after = joins_next && after.is_some_and(|n| arabic(n).is_some());
        let form = match (joined_before, joined_after) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        shaped.extend(char::from_u32(isolated + form));
        i += 1;
    }
    shaped
}

/// A line of right-to-left text in the order it is drawn, left to right: the letters are
/// shaped and the line turned about, with what is written left to right in it (numbers,
/// Latin words, color codes) turned back.
fn visual_order(text: &str) -> String {
    let logical: Vec<char> = text.chars().collect();
    let mut seen = shape(&logical);
    seen.reverse();
    // Runs that are not right-to-left read forward again. Spaces and punctuation between
    // two such runs go with them; at a run's edge they stay with the right-to-left text.
    let strong = |c: char| c.is_alphanumeric() && !right_to_left(c);
    let mut forward = vec![false; seen.len()];
    let mut i = 0;
    while i < seen.len() {
        if !strong(seen[i]) && seen[i] != '§' {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while i < seen.len() && !right_to_left(seen[i]) {
            if strong(seen[i]) || seen[i] == '§' {
                end = i;
            }
            i += 1;
        }
        seen[start..=end].reverse();
        forward[start..=end].fill(true);
        i = end + 1;
    }
    // In what stays right to left a bracket opens the other way.
    for (c, forward) in seen.iter_mut().zip(forward) {
        if !forward {
            *c = match *c {
                '(' => ')',
                ')' => '(',
                '[' => ']',
                ']' => '[',
                '{' => '}',
                '}' => '{',
                '<' => '>',
                '>' => '<',
                other => other,
            };
        }
    }
    seen.into_iter().collect()
}

/// A glyph of 1.6.4's Unicode font: where it is in the GUI's texture layers and how wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// The layer its page is on.
    pub layer: u32,
    /// The glyph's left and top on the page, and its width, in the page's 256 pixels.
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

impl Glyph {
    /// FontRenderer.renderUnicodeChar's advance, in GUI pixels: half the ink and one more.
    pub fn advance(self) -> f32 {
        self.width / 2. + 1.
    }
}

/// 1.6.4's Unicode font: `glyph_sizes.bin` and the pages in use.
pub struct Font {
    /// Each character's first and last column of ink, a nibble each.
    sizes: Vec<u8>,
    pages: Vec<(u8, image::RgbaImage)>,
}

impl Font {
    /// Reads the sizes and the `wanted` pages from `folder`; none without the sizes.
    fn load(folder: &std::path::Path, wanted: &BTreeSet<u8>) -> Option<Self> {
        let sizes = crate::fs::read(folder.join("glyph_sizes.bin")).ok()?;
        if sizes.len() != 0x10000 {
            return None;
        }
        let pages = wanted
            .iter()
            .take(MAX_PAGES)
            .filter_map(|&page| {
                let bytes =
                    crate::fs::read(folder.join(format!("unicode_page_{page:02x}.png"))).ok()?;
                let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
                (image.dimensions() == (256, 256)).then_some((page, image))
            })
            .collect();
        Some(Self { sizes, pages })
    }

    /// FontRenderer.renderUnicodeChar's glyph: on its page's layer, the first of which is
    /// `first_layer`, from its first column of ink to its last.
    fn glyph(&self, c: char, first_layer: u32) -> Option<Glyph> {
        let code = c as u32;
        let slot = self
            .pages
            .iter()
            .position(|(page, _)| u32::from(*page) == code >> 8)?;
        let size = *self.sizes.get(code as usize)?;
        if size == 0 {
            return None;
        }
        let (start, end) = (f32::from(size >> 4), f32::from(size & 15) + 1.);
        Some(Glyph {
            layer: first_layer + slot as u32,
            x: (code % 16 * 16) as f32 + start,
            y: ((code & 255) / 16 * 16) as f32,
            width: end - start,
        })
    }
}

fn font_slot() -> &'static RwLock<Option<Arc<Font>>> {
    static FONT: RwLock<Option<Arc<Font>>> = RwLock::new(None);
    &FONT
}
/// The GUI texture layer the first glyph page is on: the layers before it are the pack's.
static FIRST_LAYER: AtomicU32 = AtomicU32::new(0);
/// The pages changed since the renderer last took them.
static FONT_CHANGED: AtomicBool = AtomicBool::new(false);
/// Whether there is a font at all, without taking the lock.
static HAS_FONT: AtomicBool = AtomicBool::new(false);

fn set_font(font: Option<Font>) {
    HAS_FONT.store(
        font.as_ref().is_some_and(|f| !f.pages.is_empty()),
        Ordering::Relaxed,
    );
    *font_slot().write().unwrap_or_else(|e| e.into_inner()) = font.map(Arc::new);
    FONT_CHANGED.store(true, Ordering::Relaxed);
}

/// Whether the glyph pages changed since this was last asked: the renderer's GUI textures
/// are then out of date.
pub fn font_changed() -> bool {
    FONT_CHANGED.swap(false, Ordering::Relaxed)
}

/// The GUI's texture layers with the glyph pages after them, each scaled to the layers'
/// size. The renderer uploads these, and glyphs are drawn from the layers they land on.
pub fn with_glyph_pages(layers: &[image::RgbaImage]) -> Vec<image::RgbaImage> {
    let mut all = layers.to_vec();
    FIRST_LAYER.store(layers.len() as u32, Ordering::Relaxed);
    let Some(font) = font_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    else {
        return all;
    };
    let (width, height) = layers.first().map_or((256, 256), |l| l.dimensions());
    for (_, page) in &font.pages {
        all.push(if page.dimensions() == (width, height) {
            page.clone()
        } else {
            image::imageops::resize(page, width, height, image::imageops::FilterType::Nearest)
        });
    }
    all
}

/// The Unicode font's glyph for a character Beta's font lacks, when its page is loaded.
pub fn glyph(c: char) -> Option<Glyph> {
    if !HAS_FONT.load(Ordering::Relaxed) || c as u32 >= 0x10000 {
        return None;
    }
    let font = font_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()?;
    font.glyph(c, FIRST_LAYER.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests;
