use super::*;

/// A few lines in the shape of a 1.6.4 language file (made up here, not Mojang's).
const SAMPLE: &str = "\u{feff}# a comment\n\
    gui.done=Fertig\r\n\
    gui.cancel=Abbrechen\n\
    menu.options=Optionen...\n\
    options.title=Optionen\n\
    options.music=Musik\n\
    options.off=AUS\n\
    options.video=Grafikeinstellungen...\n\
    tile.stone.name=Stein\n\
    item.bucketLava.name=Lavaeimer\n\
    not a line\n\
    odd=a=b\n";

fn german() -> Table {
    Table::new(
        Language {
            code: "de_DE".into(),
            name: "Deutsch".into(),
            region: "Deutschland".into(),
            bidirectional: false,
        },
        SAMPLE,
    )
}

#[test]
fn language_codes_name_files_safely() {
    for code in ["en_US", "de_DE", "tlh_AA", "pt_BR"] {
        assert!(valid_code(code), "{code}");
    }
    for code in [
        "",
        "en",
        "en_us",
        "EN_US",
        "e_US",
        "engl_US",
        "en_USA",
        "../x_US",
        "en_U/",
        "en-US",
        "en_US.lang",
    ] {
        assert!(!valid_code(code), "{code}");
    }
}

#[test]
fn language_list_is_read_in_code_order() {
    let json = r#"{"pack": {}, "language": {
        "ru_RU": {"region": "Россия", "name": "Русский", "bidirectional": false},
        "he_IL": {"region": "ישראל", "name": "עברית", "bidirectional": true},
        "../../evil": {"region": "x", "name": "y", "bidirectional": false},
        "de_DE": {"region": "Deutschland", "name": "Deutsch"}
    }}"#;
    let languages = parse_list(json);
    let codes: Vec<&str> = languages.iter().map(|l| l.code.as_str()).collect();
    // English is always offered; a code that could not name a file is not.
    assert_eq!(codes, ["de_DE", "en_US", "he_IL", "ru_RU"]);
    assert_eq!(languages[0].label(), "Deutsch (Deutschland)");
    assert!(!languages[0].bidirectional);
    assert!(languages[2].bidirectional);
    assert_eq!(languages[3].label(), "Русский (Россия)");
    // Without a list, or with a broken one, there is English.
    assert_eq!(parse_list("not json"), [Language::english()]);
    assert_eq!(parse_list("{}"), [Language::english()]);
}

#[test]
fn language_file_is_keys_and_values() {
    let table = german();
    assert_eq!(table.get("gui.done"), Some("Fertig"));
    assert_eq!(table.get("gui.cancel"), Some("Abbrechen"));
    // Only the first `=` divides the line.
    assert_eq!(table.get("odd"), Some("a=b"));
    assert_eq!(table.get("# a comment"), None);
    assert_eq!(table.get("not a line"), None);
    assert_eq!(table.get("gui.missing"), None);
}

#[test]
fn every_indexed_string_names_a_key() {
    // Beta's alone: no mod's content while it looks.
    let _beta = crate::content::Installing::new(crate::content::Content::default());
    let index = index();
    assert!(index.len() > 400, "{} strings", index.len());
    for (text, key) in index {
        assert!(!text.is_empty() && !key.is_empty());
        assert!(
            key.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".'_".contains(c)),
            "{text}: {key}"
        );
    }
    // Beta's texture packs are not 1.6.4's resource packs: their buttons keep their own
    // words rather than take "Select Resource Pack".
    assert!(
        index
            .iter()
            .all(|(_, key)| !key.to_lowercase().contains("resourcepack")),
    );
    for text in [
        "Texture Packs",
        "Select Texture Pack",
        "Open texture pack folder",
    ] {
        assert_eq!(index.get(text), None, "{text}");
    }
    assert_eq!(german().translate("Texture Packs"), None);
    assert_eq!(german().translate("Texture Packs..."), None);
    // Oxide's Performance screen is not 1.6.4's frame rate limit, which American English calls
    // "Performance" and British English "Max Framerate": it keeps its own name.
    assert_eq!(index.get("Performance"), None);
    assert!(
        index
            .iter()
            .all(|(_, key)| *key != "options.framerateLimit")
    );
    assert_eq!(german().translate("Performance..."), None);
    assert_eq!(german().translate("Performance"), None);
    assert_eq!(index.get("Done"), Some(&"gui.done"));
    assert_eq!(index.get("Stone"), Some(&"tile.stone.name"));
    // Beta's own wording finds the same item's 1.6.4 key.
    assert_eq!(index.get("Lava bucket"), Some(&"item.bucketLava.name"));
    assert_eq!(index.get("Sapling"), Some(&"tile.sapling.oak.name"));
    // Every one of Beta's item names is translated.
    for id in crate::item_names::ids() {
        for damage in 0..16 {
            let stack = crate::inventory::ItemStack {
                id,
                count: 1,
                damage,
                enchants: Default::default(),
            };
            if id == 43 {
                // Oxide supplies this name. There is no double slab key in 1.6.4.
                assert_eq!(crate::item_names::name(stack), Some("Double Step"));
            } else if let Some(name) = crate::item_names::name(stack) {
                assert!(index.contains_key(name), "{id}:{damage} {name}");
            }
        }
    }
}

#[test]
fn screens_text_is_translated_whole_or_by_its_parts() {
    let table = german();
    assert_eq!(table.translate("Done").as_deref(), Some("Fertig"));
    assert_eq!(table.translate("Stone").as_deref(), Some("Stein"));
    assert_eq!(table.translate("Lava bucket").as_deref(), Some("Lavaeimer"));
    // A whole string that has its own key keeps its own translation.
    assert_eq!(
        table.translate("Options...").as_deref(),
        Some("Optionen...")
    );
    // "Label: Value": each part that is known, the rest as it was.
    assert_eq!(table.translate("Music: OFF").as_deref(), Some("Musik: AUS"));
    assert_eq!(table.translate("Music: 50%").as_deref(), Some("Musik: 50%"));
    assert_eq!(table.translate("Pet: OFF").as_deref(), Some("Pet: AUS"));
    // "Label...": the label, with its dots back.
    assert_eq!(table.translate("Music...").as_deref(), Some("Musik..."));
    // What 1.6.4 has no words for, or this language no line for, stays English.
    assert_eq!(table.translate("Oxide Settings..."), None);
    assert_eq!(table.translate("Singleplayer"), None);
    assert_eq!(table.translate("Pet: Tabby"), None);
    assert_eq!(table.translate(""), None);
    assert_eq!(table.shown("Done"), "Fertig");
    assert_eq!(table.shown("Steve"), "Steve");
}

#[test]
fn text_is_only_translated_while_a_screen_is_drawn() {
    // No language is chosen in the tests, so text comes back as it went in, guard or not.
    assert_eq!(shown("Done"), "Done");
    {
        let _outer = translating();
        let _inner = translating();
        assert!(TRANSLATING.with(|depth| depth.get() == 2));
        assert_eq!(shown("Done"), "Done");
    }
    assert!(TRANSLATING.with(|depth| depth.get() == 0));
}

#[test]
fn right_to_left_text_is_drawn_in_the_order_it_is_seen() {
    // Hebrew: the letters turn about, a number in them does not.
    assert_eq!(visual_order("אבג"), "גבא");
    assert_eq!(visual_order("אב 123 גד"), "דג 123 בא");
    // A Latin word keeps its order, and its place is mirrored.
    assert_eq!(visual_order("אב Oxide"), "Oxide בא");
    // A color code stays ahead of the digit that follows it.
    assert_eq!(visual_order("§6אב"), "בא§6");
    // The table does it only for a language written that way.
    let mut hebrew = german();
    hebrew.language.bidirectional = true;
    hebrew.entries.insert("gui.done".into(), "סיום".into());
    assert_eq!(hebrew.shown("Done"), "םויס");
    assert_eq!(hebrew.shown("Steve"), "Steve");
    // Brackets face the way the text reads; inside a Latin word they are left alone, and
    // one at its edge goes with the line, as the bidirectional algorithm has it.
    assert_eq!(visual_order("אב (גד)"), "(דג) בא");
    assert_eq!(visual_order("אב f(x)y גד"), "דג f(x)y בא");
    assert_eq!(visual_order("אב f(x) גד"), "דג (f(x בא");
    // A language's name is put in order whatever language is chosen.
    let mut plain = german();
    plain.entries.insert("gui.done".into(), "סיום".into());
    assert_eq!(plain.shown("Done"), "םויס");
    // A language is drawn in the Unicode font throughout when its letters call for it.
    assert!(!german().unicode());
    let mut russian = german();
    for (key, text) in [("a", "Готово"), ("b", "Настройки"), ("c", "Музыка")] {
        russian.entries.insert(key.into(), text.into());
    }
    assert!(russian.unicode());
    assert!(russian.pages().contains(&0) && russian.pages().contains(&4));
    assert!(!german().pages().contains(&0));
}

#[test]
fn arabic_letters_join_their_neighbours() {
    let shape = |text: &str| -> Vec<u32> {
        shape(&text.chars().collect::<Vec<_>>())
            .into_iter()
            .map(|c| c as u32)
            .collect()
    };
    // Alone, a letter is isolated.
    assert_eq!(shape("ب"), [0xFE8F]);
    // Three joining letters: initial, medial, final.
    assert_eq!(shape("ببب"), [0xFE91, 0xFE92, 0xFE90]);
    // Alef joins only the letter before it, so the one after starts again.
    assert_eq!(shape("باب"), [0xFE91, 0xFE8E, 0xFE8F]);
    // Lam and alef are one glyph, isolated or after a joining letter.
    assert_eq!(shape("لا"), [0xFEFB]);
    assert_eq!(shape("بلا"), [0xFE91, 0xFEFC]);
    // A space ends the word; Latin and digits pass through.
    assert_eq!(shape("ب ب"), [0xFE8F, 0x20, 0xFE8F]);
    assert_eq!(shape("a1"), [0x61, 0x31]);
    // Drawn, the word runs right to left in its shaped letters.
    let seen: Vec<u32> = visual_order("باب").chars().map(|c| c as u32).collect();
    assert_eq!(seen, [0xFE8F, 0xFE8E, 0xFE91]);
}

#[test]
fn unicode_glyphs_come_from_their_pages() {
    let mut sizes = vec![0_u8; 0x10000];
    // Ж: ink from column 1 to column 13 of its 16.
    sizes[0x0416] = 0x1D;
    sizes[0x4E2D] = 0x0F;
    let blank = || image::RgbaImage::new(256, 256);
    let font = Font {
        sizes,
        pages: vec![(0x04, blank()), (0x4E, blank())],
    };
    let zhe = font.glyph('Ж', 24).expect("on a loaded page");
    assert_eq!(zhe.layer, 24);
    // Page 04, row 1, column 6: 16 pixel cells, the ink starting one pixel in.
    assert_eq!((zhe.x, zhe.y, zhe.width), (6. * 16. + 1., 16., 13.));
    assert_eq!(zhe.advance(), 7.5);
    let middle = font.glyph('中', 24).expect("on the second page");
    assert_eq!(middle.layer, 25);
    assert_eq!(
        (middle.x, middle.y, middle.width),
        (13. * 16., 2. * 16., 16.)
    );
    assert_eq!(middle.advance(), 9.);
    // No glyph without ink, or on a page that is not loaded.
    assert_eq!(font.glyph('З', 24), None);
    assert_eq!(font.glyph('α', 24), None);
    // The pages a text needs are those of the letters Beta's font lacks.
    let pages = pages_of(["Done", "Готово", "完成"].into_iter());
    assert_eq!(pages.into_iter().collect::<Vec<_>>(), [0x04, 0x5B, 0x62]);
    assert!(pages_of(["Fertig", "é"].into_iter()).is_empty());
}

#[test]
fn glyph_pages_follow_the_gui_layers() {
    // Without a font the layers are the pack's own. (The font is the game's own state, so
    // this test leaves it alone.)
    let layers = vec![image::RgbaImage::new(64, 64); 3];
    if !HAS_FONT.load(Ordering::Relaxed) {
        assert_eq!(with_glyph_pages(&layers).len(), 3);
        assert_eq!(glyph('Ж'), None);
    }
}
