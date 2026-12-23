use super::*;
use crate::rules::Rules;

/// The widths of Minecraft's own font, a pixel between letters included.
fn font() -> [u8; 256] {
    let mut widths = [6; 256];
    for (letters, width) in [
        ("!,.:;i|", 2),
        ("'`l", 3),
        (" It[]", 4),
        ("\"()*<>fk{}", 5),
        ("@~", 7),
    ] {
        for letter in letters.bytes() {
            widths[usize::from(letter)] = width;
        }
    }
    widths
}

fn builder(widths: &[u8; 256]) -> Builder<'_> {
    Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: widths,
    }
}

fn screen() -> Gui {
    let mut gui = Gui::new(true);
    gui.rules.start_new(false);
    gui.open_world_rules();
    gui
}

const SMALLEST: (u32, u32) = (320, 240);

/// Does what a click or a key came to, as the app does.
fn act(gui: &mut Gui, action: Action, size: (u32, u32)) {
    match action {
        Action::RuleChange(at) => gui.rules.change(at.into()),
        Action::RuleStep(at, up) => gui.rules.step(at.into(), up, false),
        Action::RuleBiome(biome) => gui.rules.toggle_biome(biome.map(usize::from)),
        Action::RuleBiomesDone => gui.rules.leave_biomes(size),
        Action::RulesCategory(category) => gui.rules.show_category(category.into()),
        Action::RulesPage(forward) => gui.rules_page(forward, size),
        other => panic!("{other:?}"),
    }
}

fn click(gui: &mut Gui, rect: [f32; 4], size: (u32, u32)) {
    let (scale, _) = gui_size(size);
    let at = [(rect[0] + rect[2] / 2.) * scale, (rect[1] + rect[3] / 2.) * scale];
    let action = gui.click(at, size).expect("a button is there");
    act(gui, action, size);
}

fn key(gui: &mut Gui, key: KeyCode, shift: bool) -> bool {
    match gui.rules_key(key, false, shift, SMALLEST) {
        RulesKey::Pass => false,
        RulesKey::Taken => true,
        RulesKey::Does(action) => {
            act(gui, action, SMALLEST);
            true
        }
    }
}

#[test]
fn late_every_tab_label_and_hint_fits_the_smallest_screen() {
    let widths = font();
    let b = builder(&widths);
    let (w, h) = (320., 240.);
    let mut gui = screen();
    let mut cut = Vec::new();
    for category in 0..Category::ALL.len() {
        gui.rules.show_category(category);
        let tabs: Vec<Button> = (buttons(&gui, w, h).into_iter())
            .filter(|button| matches!(button.action, Action::RulesCategory(_)))
            .collect();
        assert_eq!(tabs.len(), 7);
        for pair in tabs.windows(2) {
            assert!(pair[0].rect[0] + pair[0].rect[2] < pair[1].rect[0], "tabs overlap");
        }
        for tab in &tabs {
            assert!(b.width(&tab.label) <= tab.rect[2] - 4., "{} is cut", tab.label);
        }
        for _ in 0..gui.rules.pages(grid_rows(h)) {
            let all = buttons(&gui, w, h);
            for (i, button) in all.iter().enumerate() {
                let [x, y, width, height] = button.rect;
                assert!(x >= 0. && y >= 0. && x + width <= w && y + height <= h, "{}", button.label);
                for other in &all[..i] {
                    let o = other.rect;
                    let apart = x >= o[0] + o[2] || o[0] >= x + width || y >= o[1] + o[3] || o[1] >= y + height;
                    assert!(apart, "{} is on {}", button.label, other.label);
                }
            }
            gui.rules.turn_page(true, grid_rows(h));
        }
    }
    // Every option with the longest value it may have, changed and not of the version.
    let panel = &gui.rules;
    for entry in catalog().entries() {
        let mut said: Vec<String> = match &entry.kind {
            Kind::Bool => vec!["OFF (!)".into()],
            Kind::Choice(names) => {
                names.iter().map(|name| value_text(&json!(name)) + " (!)").collect()
            }
            Kind::Int { min, max, .. } => vec![min.to_string(), max.to_string()],
            Kind::Float { min, max, .. } => vec![min.to_string(), max.to_string()],
            Kind::Biomes => vec!["Default".into(), "9 biomes".into()],
        };
        if !entry.implemented {
            said = vec!["not in Oxide yet".into()];
        }
        let number = matches!(entry.kind, Kind::Int { .. } | Kind::Float { .. });
        let room = if number { 124. } else { 150. } - 4.;
        for value in said {
            let label = format!("*{}: {value}", entry.label);
            let drawn = fit_label(&label, &b, room);
            if b.width(&drawn) > room || drawn.contains("...") {
                cut.push(format!("{label} -> {drawn}"));
            }
        }
        let hint = wrap_words(&panel.entry_hint(entry), &b, HINT_WIDTH);
        assert!(hint.len() as f32 * 10. + 8. <= h, "{}: a hint of {} lines", entry.key, hint.len());
    }
    assert!(cut.is_empty(), "cut short: {cut:#?}");
}

#[test]
fn late_options_answer_to_the_mouse_and_to_the_keys() {
    for size in [SMALLEST, (1280, 720)] {
        let (_, (w, h)) = gui_size(size);
        let rows = grid_rows(h);
        let mut gui = screen();
        for category in 0..Category::ALL.len() {
            gui.rules.show_category(category);
            for page in 0..gui.rules.pages(rows) {
                gui.rules.page = page;
                for cell in 0..gui.rules.cells(rows).len() {
                    let Some(Cell::Option(at, entry)) =
                        gui.rules.cells(rows).into_iter().nth(cell)
                    else {
                        panic!("an option");
                    };
                    let shown = |gui: &Gui| gui.rules.shown(entry);
                    let was = shown(&gui);
                    let id = at as u16;
                    let find = |gui: &Gui, action| {
                        let mut all = buttons(gui, w, h).into_iter();
                        all.find(|b| b.action == action).map(|b| (b.rect, b.enabled))
                    };
                    let number = matches!(entry.kind, Kind::Int { .. });
                    // The mouse.
                    let action = match entry.kind {
                        Kind::Int { .. } => {
                            let (_, most) = gui.rules.at_ends(entry);
                            Action::RuleStep(id, !most)
                        }
                        _ => Action::RuleChange(id),
                    };
                    let (rect, enabled) = find(&gui, action).expect("it has a button");
                    assert_eq!(enabled, entry.implemented, "{}", entry.key);
                    if !enabled {
                        continue;
                    }
                    click(&mut gui, rect, size);
                    if entry.kind == Kind::Biomes {
                        // A page of its own, with every biome on it or on the next.
                        let biome = find(&gui, Action::RuleBiome(Some(0))).expect("biomes");
                        click(&mut gui, biome.0, size);
                        assert_ne!(shown(&gui), was, "{}: a biome clicked", entry.key);
                        let back = find(&gui, Action::RuleBiomesDone).expect("a way back");
                        click(&mut gui, back.0, size);
                        assert_eq!(gui.rules.page, page, "{}", entry.key);
                    }
                    assert_ne!(shown(&gui), was, "{} does not answer to a click", entry.key);
                    assert!(Rules::resolve(&gui.rules.set).is_ok(), "{}", entry.key);
                    // The keys: to the option from the first, and there and back.
                    gui.rules.reset();
                    gui.rules.leave_keys();
                    if size == SMALLEST {
                        gui.rules.page = page;
                        for _ in 0..=cell {
                            assert!(key(&mut gui, KeyCode::Tab, false));
                        }
                        let at = gui.rules_pointer(w).expect("the keys are on it");
                        assert!(rules_hint(&gui, w, h, at).unwrap().contains(&entry.label));
                        let was = shown(&gui);
                        let turn = if number && gui.rules.at_ends(entry).1 {
                            KeyCode::ArrowLeft
                        } else if number {
                            KeyCode::ArrowRight
                        } else {
                            KeyCode::Enter
                        };
                        assert!(key(&mut gui, turn, false));
                        if entry.kind == Kind::Biomes {
                            assert!(key(&mut gui, KeyCode::ArrowDown, false));
                            assert!(key(&mut gui, KeyCode::Space, false));
                            assert!(key(&mut gui, KeyCode::Escape, false));
                        }
                        assert_ne!(shown(&gui), was, "{} does not answer to a key", entry.key);
                        gui.rules.reset();
                        gui.rules.leave_keys();
                    }
                    gui.rules.page = page;
                }
            }
        }
    }
}

#[test]
fn late_the_keys_walk_the_pages_and_leave_the_name_its_own() {
    let mut gui = screen();
    // Nothing chosen: the arrows, letters and Enter are the name field's and the screen's.
    for own in [KeyCode::ArrowLeft, KeyCode::KeyA, KeyCode::Enter, KeyCode::Space] {
        assert!(!key(&mut gui, own, false), "{own:?}");
    }
    assert!(!key(&mut gui, KeyCode::Escape, false));
    // Down the left column, and on to the next page.
    for _ in 0..grid_rows(240.) {
        assert_eq!(gui.rules.page, 0);
        key(&mut gui, KeyCode::ArrowDown, false);
    }
    key(&mut gui, KeyCode::ArrowDown, false);
    assert_eq!((gui.rules.page, gui.rules.keyed), (1, Some(0)));
    key(&mut gui, KeyCode::ArrowUp, false);
    assert_eq!((gui.rules.page, gui.rules.keyed), (0, Some(8)));
    // A letter goes to the name, and the pointer moved is the pointer's again.
    assert!(!key(&mut gui, KeyCode::KeyA, false));
    assert_eq!(gui.rules.keyed, None);
    // Shift goes by ten, and a choice goes back as well as on.
    let find = |key: &str| catalog().entries().iter().position(|e| e.key == key).unwrap();
    let hits = catalog().get("mechanics.critical_hits").unwrap();
    gui.rules.turn(find("mechanics.critical_hits"), false);
    assert_eq!(gui.rules.shown(hits), Some(json!("none")));
    gui.rules.turn(find("mechanics.critical_hits"), true);
    assert_eq!(gui.rules.shown(hits), Some(json!("classic")));
    gui.rules.show_category(2);
    key(&mut gui, KeyCode::Tab, false);
    key(&mut gui, KeyCode::Tab, false);
    key(&mut gui, KeyCode::ArrowRight, true);
    let sea = catalog().get("terrain.sea_level").unwrap();
    assert_eq!(gui.rules.shown(sea), Some(json!(74)));
    let RulesKey::Taken = gui.rules_key(KeyCode::Tab, true, true, SMALLEST) else {
        panic!("Control and Tab go between the categories");
    };
    assert_eq!(gui.rules.category, 1);
}

#[test]
fn late_biomes_are_chosen_and_no_limit_is_none() {
    let mut gui = screen();
    let find = |key: &str| catalog().entries().iter().position(|e| e.key == key).unwrap();
    let panel = &mut gui.rules;
    panel.change(find("mobs.pig.biomes"));
    panel.toggle_biome(Some(0));
    assert_eq!(panel.values["mobs.pig.biomes"].as_array().unwrap().len(), 9);
    panel.toggle_biome(Some(0));
    assert_eq!(panel.values["mobs.pig.biomes"], json!("default"));
    assert!(panel.set.overrides.is_empty());
    // The Nether's own are in no biome until one is chosen for them.
    panel.leave_biomes(SMALLEST);
    panel.change(find("mobs.ghast.biomes"));
    panel.toggle_biome(Some(3));
    assert_eq!(panel.values["mobs.ghast.biomes"], json!(["forest"]));
    panel.toggle_biome(Some(3));
    assert_eq!(panel.values["mobs.ghast.biomes"], json!("default"));
}

/// The screen says what a version had not, what says nothing as things are, and where the
/// newer pictures are to come from.
#[test]
fn late_the_screen_says_what_is_amiss() {
    let mut gui = screen();
    let hunger = catalog().get("mechanics.hunger").unwrap();
    let at = catalog().entries().iter().position(|e| e.key == "mechanics.hunger");
    assert!(!gui.rules.label(hunger).contains("(!)"));
    gui.rules.change(at.unwrap());
    assert_eq!(gui.rules.label(hunger), "*Hunger: ON (!)");
    assert!(gui.rules.entry_hint(hunger).contains("Not in Beta 1.7.3: added in Beta 1.8.1"));
    let rarity = catalog().get("terrain.ravine_rarity").unwrap();
    assert!(gui.rules.entry_hint(rarity).contains("Does nothing while Ravines is off."));
    gui.rules.no_jar = false;
    assert!(gui.rules.lines().is_empty());
    gui.rules.no_jar = true;
    let lines = gui.rules.lines();
    let widths = font();
    let b = builder(&widths);
    assert!(lines[0].0.contains(JAR_NAME) && b.width(&lines[0].0) <= 310., "{lines:?}");
    let (top, _) = note_lines(240.);
    let hint = rules_hint(&gui, 320., 240., [160., top + 2.]).unwrap();
    assert!(hint.contains("assets") && hint.contains(JAR_NAME), "{hint}");
}
