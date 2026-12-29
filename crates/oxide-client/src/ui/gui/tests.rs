#[test]
fn minimap_settings_pages() {
    use super::*;
    use crate::settings::Setting;

    let mut gui = Gui::new(true);
    let size = (960, 720);
    let (scale, (w, h)) = gui_size(size);
    let mut click = |screen, action| {
        gui.screen = screen;
        let button = buttons(&gui, w, h)
            .into_iter()
            .find(|button| button.action == action)
            .unwrap();
        let [x, y, width, height] = button.rect;
        gui.click([(x + width / 2.) * scale, (y + height / 2.) * scale], size)
    };
    assert_eq!(
        click(Screen::MinimapSettings, Action::MinimapDisplay),
        Some(Action::MinimapDisplay)
    );
    assert_eq!(
        click(Screen::MinimapDisplay, Action::Change(Setting::MapScale)),
        Some(Action::Change(Setting::MapScale))
    );
    for setting in [Setting::MapPlayerMarkerShape, Setting::MapPlayerMarkerColor] {
        assert_eq!(
            click(Screen::MinimapDisplay, Action::Change(setting)),
            Some(Action::Change(setting))
        );
        assert_eq!(
            click(
                Screen::MinimapDisplay,
                Action::PreviousPlayerMarker(setting)
            ),
            Some(Action::PreviousPlayerMarker(setting))
        );
    }
    assert_eq!(
        click(Screen::MinimapSurface, Action::SettingsDone),
        Some(Action::SettingsDone)
    );
    gui.screen = Screen::MinimapSettings;
    gui.minimap_access = Some(Default::default());
    let rows = buttons(&gui, w, h);
    assert!(
        rows.iter()
            .any(|button| button.action == Action::MinimapRadar && !button.enabled)
    );
    assert!(
        rows.iter()
            .any(|button| button.action == Action::Change(Setting::MapCave) && !button.enabled)
    );
}

#[test]
fn minimap_controls_rebind_and_fit() {
    use super::*;
    let mut gui = Gui::new(true);
    let size = (320, 240);
    let (scale, (w, h)) = gui_size(size);
    gui.screen = Screen::MinimapSettings;
    let hub = buttons(&gui, w, h);
    assert!(hub.iter().any(|b| b.action == Action::MinimapControls));
    assert!(hub.iter().all(|b| b.rect[1] + b.rect[3] <= h));
    gui.screen = Screen::MinimapControls;
    let rows = buttons(&gui, w, h);
    for i in crate::settings::MINIMAP_BINDINGS {
        let row = rows
            .iter()
            .find(|b| b.action == Action::Rebind(i))
            .expect("a row per minimap key");
        assert!(row.label.starts_with(crate::settings::CONTROLS[i].0));
        let [x, y, width, height] = row.rect;
        assert_eq!(
            gui.click([(x + width / 2.) * scale, (y + height / 2.) * scale], size),
            Some(Action::Rebind(i))
        );
    }
    assert!(rows.iter().any(|b| b.action == Action::SettingsDone));
    gui.pending_binding = Some(crate::settings::MINIMAP_BINDINGS.start);
    gui.options.bind(
        crate::settings::MINIMAP_BINDINGS.start,
        winit::keyboard::KeyCode::KeyN,
    );
    let rows = buttons(&gui, w, h);
    assert!(rows.iter().any(|b| b.label == "Minimap menu: > N <"));
}

#[test]
fn pets_screen_picks_a_pet_and_names_it() {
    use super::*;
    use crate::pet::{Coat, Pet};
    let size = (320, 240);
    let mut gui = Gui::new(true);
    gui.screen = Screen::OxideSettings;
    let all = buttons(&gui, 320., 240.);
    let open = all
        .iter()
        .find(|button| button.label == "Pets...")
        .expect("Oxide Settings opens the pets");
    assert_eq!(open.action, Action::Pets);
    // The pet, its age and its name are set there, not by buttons of their own here.
    assert!(!all.iter().any(|button| button.label.starts_with("Pet ")));
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            let apart = a.rect[0] + a.rect[2] <= b.rect[0]
                || b.rect[0] + b.rect[2] <= a.rect[0]
                || a.rect[1] + a.rect[3] <= b.rect[1]
                || b.rect[1] + b.rect[3] <= a.rect[1];
            assert!(apart, "{} and {} overlap", a.label, b.label);
        }
    }

    gui.options.pet_name = "&6Sir".into();
    gui.open_pets();
    assert_eq!((gui.screen, gui.input.as_str()), (Screen::Pets, "&6Sir"));
    assert!(gui.screen.accepts_text());
    let layout = crate::pets_menu::Layout::new(320., 240.);
    let middle = |[x, y, w, h]: [f32; 4]| [x + w / 2., y + h / 2.];
    // Its buttons are the age, which waits for a pet, and Done.
    let rows = buttons(&gui, 320., 240.);
    let actions: Vec<_> = rows.iter().map(|button| button.action).collect();
    assert_eq!(actions, [Action::Change(Setting::PetAge), Action::PetsDone]);
    assert_eq!((rows[0].rect, rows[1].rect), (layout.age(), layout.done()));
    assert!(!rows[0].enabled && rows[1].enabled);
    assert_eq!(gui.click(middle(layout.age()), size), None);

    // A click on a kind's square picks that kind, and one on the row under the grid picks
    // which of the kind: the cats' second square is the tabby's.
    let tabby = Pet::Cat(Coat::Tabby);
    let kinds = Pet::kinds();
    let cats = kinds.iter().position(|kind| kind.same_kind(tabby)).unwrap();
    assert_eq!(
        gui.click(middle(layout.tile(cats)), size),
        Some(Action::PickPet(kinds[cats]))
    );
    // With no cat chosen yet, the row under the grid is empty.
    assert_eq!(gui.click(middle(layout.variant(1)), size), None);
    gui.options.pet = kinds[cats];
    assert_eq!(
        gui.click(middle(layout.variant(1)), size),
        Some(Action::PickPet(tabby))
    );
    gui.options.pet = tabby;
    // The kind's own square keeps the cat there is.
    assert_eq!(
        gui.click(middle(layout.tile(cats)), size),
        Some(Action::PickPet(tabby))
    );
    assert_eq!(
        gui.click(middle(layout.age()), size),
        Some(Action::Change(Setting::PetAge))
    );
    assert_eq!(
        gui.click(middle(layout.tile(0)), size),
        Some(Action::PickPet(Pet::None))
    );

    // A click on a color is that color's code, which is typed where the cursor is.
    assert_eq!(
        gui.click(middle(layout.swatch(11)), size),
        Some(Action::PetColor('b'))
    );
    gui.text(" ");
    gui.text("&b");
    gui.text("Tom");
    assert_eq!(gui.input, "&6Sir &bTom");
    gui.text(&"!".repeat(60));
    assert_eq!(gui.input.chars().count(), crate::pet::NAME_LENGTH);

    // The screen draws at the smallest size a GUI has, with the pointer on a pet.
    let mesh = gui.build(size, middle(layout.tile(3)), &[8; 256], None);
    assert!(!mesh.indices.is_empty());

    // Leaving keeps the name as typed, color codes and all.
    gui.input = "&6Sir &bTom  ".into();
    gui.close_pets();
    assert_eq!(
        (gui.screen, gui.options.pet_name.as_str()),
        (Screen::OxideSettings, "&6Sir &bTom")
    );
    gui.open_pets();
    assert_eq!(gui.input, "&6Sir &bTom");
}

#[test]
fn oxide_credits_fit_title_menu() {
    use super::*;
    let size = (320, 240);
    let mut gui = Gui::new(true);
    assert!(
        !buttons(&gui, 320., 240.)
            .iter()
            .any(|button| button.action == Action::Credits)
    );
    assert_eq!(gui.click([110., 202.], size), Some(Action::Options));
    assert_eq!(gui.click([210., 202.], size), Some(Action::Quit));
    gui.screen = Screen::OxideSettings;
    assert_eq!(gui.click([240., 84.], size), Some(Action::Credits));
    gui.screen = Screen::Credits;
    assert!(!gui.shows_world());
    for (y, url) in [
        (50., "https://github.com/LeowFlow"),
        (79., "https://github.com/moderatorman"),
        (108., "https://github.com/AlphaPlace-Official"),
        (139., "https://modrinth.com/resourcepack/legacypack"),
    ] {
        assert_eq!(gui.click([160., y], size), Some(Action::OpenCredit(url)));
        assert_eq!(
            gui.click([160., y + 10.], size),
            Some(Action::OpenCredit(url))
        );
    }
    assert_eq!(gui.click([160., 210.], size), Some(Action::CreditsDone));
    gui.options_parent = Screen::Pause;
    assert!(gui.shows_world());
}

#[test]
fn import_button_disabled_while_busy() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Singleplayer;
    assert_eq!(
        gui.click([180., 222.], (320, 240)),
        Some(Action::ImportWorld)
    );
    assert_eq!(gui.click([260., 222.], (320, 240)), Some(Action::Main));
    gui.importing_world = true;
    assert_eq!(gui.click([180., 222.], (320, 240)), None);
    assert_eq!(gui.click([260., 222.], (320, 240)), Some(Action::Main));
}

#[test]
fn texture_packs_return_to_caller() {
    use super::*;
    for parent in [Screen::Main, Screen::Pause] {
        let mut gui = Gui::new(true);
        gui.screen = parent;
        let controls = buttons(&gui, 320., 240.);
        let pack = controls
            .iter()
            .find(|b| b.action == Action::TexturePacks)
            .unwrap();
        assert_eq!(
            gui.click([pack.rect[0] + 5., pack.rect[1] + 5.], (320, 240)),
            Some(Action::TexturePacks)
        );
        gui.open_texture_packs();
        assert_eq!(gui.shows_world(), parent == Screen::Pause);
        gui.close_texture_packs();
        assert_eq!(gui.screen, parent);
    }
    let mut gui = Gui::new(true);
    gui.open_texture_packs();
    assert!(!gui.shows_world());
    gui.close_texture_packs();
    assert_eq!(gui.screen, Screen::Main);
}

#[test]
fn pack_rows_select_on_click() -> anyhow::Result<()> {
    use super::*;
    let atlas = crate::assets::Atlas::load(None, true)?;
    let mut gui = Gui::new(true);
    gui.screen = Screen::TexturePacks;
    gui.packs = vec![crate::assets::TexturePack::default_pack(&atlas); 10];
    gui.selected = Some(0);
    assert_eq!(gui.click([100., 40.], (320, 240)), Some(Action::Select(0)));
    assert_eq!(gui.click([100., 76.], (320, 240)), Some(Action::Select(1)));
    let controls = buttons(&gui, 320., 240.);
    assert_eq!(controls.len(), 2);
    assert_eq!(controls[0].action, Action::OpenPackFolder);
    assert_eq!(controls[0].rect, [6., 192., 150., 20.]);
    assert_eq!(controls[1].action, Action::PackDone);
    assert_eq!(controls[1].rect, [164., 192., 150., 20.]);
    gui.release();
    gui.wheel(-100., (320, 240));
    assert!(gui.list.scrolled > 0.);
    assert!(matches!(gui.click([100.,80.],(320,240)),Some(Action::Select(row)) if row>1));
    Ok(())
}

#[test]
fn chat_links_need_confirmation() {
    let mut gui = super::Gui::new(false);
    gui.open_chat(false);
    gui.text("draft message");
    let url = format!("https://example.com/{}", "path/".repeat(30));
    let mut chat = std::collections::VecDeque::new();
    for i in 0..50 {
        chat.push_back((format!("line {i}"), std::time::Instant::now()));
    }
    chat.push_back((format!("§aVisit {url}."), std::time::Instant::now()));
    let mesh = gui.build((320, 240), [0.; 2], &[6; 256], Some(&chat));
    // Underlines take the link's colour, here §a, on every wrapped line.
    let underlines: Vec<_> = mesh
        .vertices
        .iter()
        .filter(|v| v.mode == 12. && v.tint != [0.; 3] && v.tint != [0.7; 3])
        .collect();
    assert!(!underlines.is_empty());
    assert!(underlines.iter().all(|v| v.tint == [1. / 3., 1., 1. / 3.]));
    let hits = gui.chat_link_hits.borrow().clone();
    assert!(hits.len() > 1, "long link should span lines");
    assert!(hits.iter().all(|(_, link)| link == &url));
    let rect = hits[0].0;
    assert_eq!(
        gui.click_chat_link([rect[0] + 1., rect[1] + 1.], (320, 240)),
        Some(super::ChatLink::Web)
    );
    assert_eq!(gui.pending_link.as_deref(), Some(url.as_str()));
    assert_eq!(gui.input, "draft message");
    let buttons = super::buttons(&gui, 320., 240.);
    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0].action, super::Action::OpenChatLink);
    assert_eq!(buttons[1].action, super::Action::CancelChatLink);
    gui.pending_link = None;
    gui.scroll_chat(10000);
    assert_eq!(gui.scroll, gui.chat_max_scroll.get());
    gui.scroll_chat(-3);
    assert_eq!(gui.scroll, gui.chat_max_scroll.get() - 3);
    gui.scroll_chat(i32::MIN);
    assert_eq!(gui.scroll, 0);
}
/// A Bukkit server sends a long message as several chat lines, cutting an address where
/// the line is full. Either piece opens the whole address.
#[test]
fn a_link_the_server_wrapped_opens_whole_from_either_line() {
    let mut gui = super::Gui::new(false);
    gui.open_chat(false);
    let url = "https://example.com/gallery/album/2026/screenshots/oxide-client-far-lands.png";
    let now = std::time::Instant::now();
    let chat: std::collections::VecDeque<_> =
        crate::chat_links::tests::bukkit_wrap(&format!("<LeowFlow> look at this {url}"))
            .into_iter()
            .map(|line| (line, now))
            .collect();
    assert_eq!(chat.len(), 2);
    let size = (320, 240);
    gui.build(size, [0.; 2], &[6; 256], Some(&chat));
    let hits = gui.chat_link_hits.borrow().clone();
    let rows: std::collections::BTreeSet<_> = hits.iter().map(|(rect, _)| rect[1] as i32).collect();
    assert!(rows.len() >= 2, "the address is on more than one row");
    for (rect, link) in hits {
        assert_eq!(link, url);
        assert_eq!(
            gui.click_chat_link([rect[0] + 1., rect[1] + 1.], size),
            Some(super::ChatLink::Web)
        );
        assert_eq!(gui.pending_link.take().as_deref(), Some(url));
    }
    // With Web Links off nothing links, joined or not.
    gui.options.chat_links = false;
    gui.build(size, [0.; 2], &[6; 256], Some(&chat));
    assert!(gui.chat_link_hits.borrow().is_empty());
}
/// Chat breaks between words, in the colour it was in, and never wider than it is asked to.
#[test]
fn chat_wraps_between_words() {
    let widths = [6; 256];
    let b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    let wrap = |text: &str| super::wrap_chat(text, &b, 60.);
    assert_eq!(wrap("one two three four"), ["one two ", "three four"]);
    // The space a line breaks at is not drawn; others are.
    assert_eq!(wrap("0123456789 abc"), ["0123456789", "abc"]);
    assert_eq!(wrap("  a  b"), ["  a  b"]);
    assert_eq!(
        wrap("§aone two §bthree four"),
        ["§aone two ", "§a§bthree four"]
    );
    assert_eq!(wrap("§aone two three"), ["§aone two ", "§athree"]);
    // A word too long for a line does not leave the one before it empty.
    assert_eq!(wrap("a 0123456789abc"), ["a 01234567", "89abc"]);
    let mark = crate::chat_sender::MARK;
    assert_eq!(
        wrap(&format!("{mark}0123456789")),
        [format!("{mark}0123456"), "789".into()]
    );
    assert!(wrap("").is_empty());
    for line in wrap("the §cquick brown§f fox jumps over the lazy dog, https://example.test/fox")
    {
        assert!(b.width(&line) <= 66., "{line}");
    }
}

/// What a Bukkit server cut for Beta's chat fills this one's width, with Chat Omega or without.
#[test]
fn wrapped_chat_is_wrapped_again_at_this_width() {
    let mut gui = Gui::new(false);
    gui.open_chat(false);
    gui.options.chat_focused_height = 20;
    let message = "<LeowFlow> the quick brown fox jumps over the lazy dog and goes home again";
    let mut lines = crate::chat_links::tests::bukkit_wrap(message);
    assert_eq!(lines.len(), 2);
    lines[0].insert_str(0, crate::chat_sender::MARK);
    let now = Instant::now();
    let chat: VecDeque<_> = lines.into_iter().map(|line| (line, now)).collect();
    for omega in [false, true] {
        gui.options.chat_oxide_mark = omega;
        // Two rows show, so what can be scrolled to is what is past them.
        for (width, hidden) in [(640, 0), (320, 0), (100, 3)] {
            gui.options.chat_width = width;
            gui.build((1280, 720), [0.; 2], &[6; 256], Some(&chat));
            assert_eq!(gui.chat_max_scroll.get(), hidden, "{width} {omega}");
        }
    }
}
#[test]
fn chat_preferences_apply() {
    let mut gui = Gui::new(false);
    gui.open_chat(false);
    let size = (320, 240);
    let widths = [6; 256];
    let now = Instant::now();
    let chat = (0..20)
        .map(|_| ("§ahttps://example.test/".to_owned(), now))
        .collect();
    gui.options.chat_focused_height = 36;
    gui.options.chat_opacity = 50;
    gui.options.chat_colors = false;
    let (messages, _) = gui.build_layers(size, [0.; 2], &widths, Some(&chat), None);
    assert_eq!(gui.chat_link_hits.borrow().len(), 4);
    assert!(messages.vertices.iter().any(|vertex| {
        vertex.mode == 13. && vertex.shade == 128. / 255. && vertex.tint == [1.; 3]
    }));
    gui.options.chat_width = 60;
    gui.build(size, [0.; 2], &widths, Some(&chat));
    assert!(gui.chat_max_scroll.get() > 16);
    gui.options.chat_links = false;
    gui.build(size, [0.; 2], &widths, Some(&chat));
    assert!(gui.chat_link_hits.borrow().is_empty());
    gui.options.chat_visible = false;
    let hidden = gui.build(size, [0.; 2], &widths, Some(&chat));
    let empty = gui.build(size, [0.; 2], &widths, None);
    assert_eq!(hidden.indices, empty.indices);
    assert_eq!(gui.chat_max_scroll.get(), 0);
}

/// Chat Omega is off at first: an Oxide player's line is drawn without its mark, and as if it
/// had never had one. On, the mark is drawn, on the lines already in chat too.
#[test]
fn chat_omega_is_an_option() {
    let mut gui = Gui::new(false);
    gui.screen = Screen::Game;
    let size = (320, 240);
    let widths = [6; 256];
    let now = Instant::now();
    let marked = format!("{}<Alice> hi", crate::chat_sender::MARK);
    let chat: VecDeque<_> = [(marked, now)].into();
    let bare: VecDeque<_> = [("<Alice> hi".to_owned(), now)].into();
    assert!(!gui.options.chat_oxide_mark);
    let off = gui.build(size, [0.; 2], &widths, Some(&chat));
    let positions = |mesh: &Mesh| -> Vec<[f32; 3]> {
        mesh.vertices.iter().map(|vertex| vertex.position).collect()
    };
    let without = gui.build(size, [0.; 2], &widths, Some(&bare));
    assert_eq!(positions(&off), positions(&without));
    gui.options.change(Setting::ChatOxideMark);
    assert_eq!(gui.options.label(Setting::ChatOxideMark), "Chat Omega: ON");
    let on = gui.build(size, [0.; 2], &widths, Some(&chat));
    // The omega's nine rectangles and the space after it, each with its shadow.
    assert_eq!(
        on.vertices.len(),
        off.vertices.len() + 2 * 4 * (crate::hud::OMEGA.len() + 1)
    );
}

/// Chat Omega and Invert Front View share the eighth row of Oxide Settings, over Done; Discord Status says
/// why it shows nothing when the pointer is over it.
#[test]
fn chat_omega_sits_in_oxide_settings() {
    let mut gui = Gui::new(true);
    gui.screen = Screen::OxideSettings;
    for (w, h) in [(320., 240.), (427., 267.), (640., 480.)] {
        let all = buttons(&gui, w, h);
        let omega = all
            .iter()
            .find(|button| button.action == Action::Change(Setting::ChatOxideMark))
            .expect("a Chat Omega button");
        assert_eq!(omega.label, "Chat Omega: OFF");
        assert_eq!(omega.rect[1], (h / 6.) - 14. + 7. * 24.);
        let done = all
            .iter()
            .find(|button| button.action == Action::SettingsDone)
            .expect("Done");
        assert!(omega.rect[1] + 20. <= done.rect[1] && done.rect[1] + 20. <= h);
        let front = all
            .iter()
            .find(|button| button.action == Action::Change(Setting::InvertFrontMouse))
            .expect("an Invert Front View button");
        assert_eq!(front.label, "Invert Front View: OFF");
        assert_eq!(
            front.rect,
            [omega.rect[0] + 160., omega.rect[1], omega.rect[2], 20.]
        );
        for button in &all {
            if button.action != omega.action {
                assert!(
                    button.rect[1] + button.rect[3] <= omega.rect[1]
                        || button.rect[1] >= omega.rect[1] + 20.
                        || button.rect[0] >= omega.rect[0] + omega.rect[2],
                    "{} overlaps Chat Omega",
                    button.label
                );
            }
        }
    }
    let b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &[6; 256],
    };
    let discord = buttons(&gui, 320., 240.)
        .into_iter()
        .find(|button| button.action == Action::Change(Setting::DiscordPresence))
        .expect("Discord Status")
        .rect;
    let over = [discord[0] + 2., discord[1] + 2.];
    assert!(hint_lines(&gui, &b, 320., 240., over).is_none());
    gui.discord_unconfigured = true;
    let lines = hint_lines(&gui, &b, 320., 240., over).expect("a hint");
    assert!(lines.join(" ").contains("discord-app-id.txt"));
}

#[test]
fn screenshot_lines_link_to_the_folder() {
    use super::*;
    let now = Instant::now();
    let chat = ["oxide-1.png", "oxide-2.png"]
        .map(|name| (format!("{SCREENSHOT_SAVED}{name}"), now))
        .into();
    let mut gui = Gui::new(false);
    gui.open_chat(false);
    // Only the announced screenshot links, and without the website setting.
    gui.screenshots.push("oxide-2.png".into());
    gui.options.chat_links = false;
    let size = (320, 240);
    gui.build(size, [0.; 2], &[6; 256], Some(&chat));
    let hits = gui.chat_link_hits.borrow().clone();
    assert_eq!(hits.len(), 1);
    let [x, y, width, height] = hits[0].0;
    assert_eq!(width, 6. * "oxide-2.png".len() as f32);
    assert_eq!(
        gui.click_chat_link([x + width / 2., y + height / 2.], size),
        Some(ChatLink::Screenshots)
    );
    // No website prompt for the game's own folder.
    assert!(gui.pending_link.is_none());
}

#[test]
fn scaled_chat_stays_clickable() {
    let now = std::time::Instant::now();
    let url = "https://example.com/community";
    let chat = (0..50).map(|_| (url.into(), now)).collect();
    let mut gui = Gui::new(false);
    gui.open_chat(false);
    gui.text("draft");
    gui.select_all();
    let widths = [6; 256];
    let size = (320, 240);
    let baseline = gui.build(size, [0.; 2], &widths, Some(&chat));
    let default_hit = gui.chat_link_hits.borrow()[0].0;
    assert_eq!(gui.chat_max_scroll.get(), 30);
    for (percent, scroll_max) in [(50, 30), (150, 35)] {
        gui.options.chat_scale = percent;
        let mesh = gui.build(size, [0.; 2], &widths, Some(&chat));
        let [x, y, width, height] = gui.chat_link_hits.borrow()[0].0;
        let scale = f32::from(percent) / 100.;
        assert_eq!(
            [x, y, width, height],
            [
                default_hit[0] * scale,
                default_hit[1],
                default_hit[2] * scale,
                default_hit[3] * scale
            ]
        );
        assert_eq!(gui.chat_max_scroll.get(), scroll_max);
        assert!(mesh.vertices.iter().all(|v| v.position[1] >= 0.));
        assert_eq!(
            mesh.vertices.last().unwrap().position,
            baseline.vertices.last().unwrap().position
        );
        assert!(
            gui.click_chat_link([x + width / 2., y + height / 2.], size)
                .is_some()
        );
        assert_eq!(gui.pending_link.as_deref(), Some(url));
        gui.pending_link = None;
    }
}

#[test]
fn chat_caret_and_selection_overlay() {
    use winit::keyboard::KeyCode;

    let mut gui = Gui::new(false);
    gui.open_chat(false);
    gui.text("abc");
    gui.move_cursor(KeyCode::ArrowLeft, false);
    let draw = |gui: &Gui, show_cursor| {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &[6; 256],
        };
        gui.draw_chat_input(&mut b, 320., 240., show_cursor);
        b.mesh
    };

    let hidden = draw(&gui, false);
    let visible = draw(&gui, true);
    let caret = &visible.vertices[hidden.vertices.len()..];
    assert_eq!(caret.len(), 8);
    assert_eq!(caret[4].position, [28., 236., 0.]);
    let glyph = crate::hud::font_glyph('|').unwrap();
    assert_eq!(
        caret[4].uv,
        [f32::from(glyph % 16) / 16., f32::from(glyph / 16 + 1) / 16.]
    );
    for (lit, unlit) in visible.vertices.iter().zip(&hidden.vertices) {
        assert_eq!(lit.position, unlit.position);
        assert_eq!(lit.uv, unlit.uv);
    }

    gui.move_cursor(KeyCode::ArrowLeft, true);
    let selected = draw(&gui, true);
    let highlight = &selected.vertices[hidden.vertices.len()..];
    assert_eq!(highlight.len(), 4);
    assert_eq!(highlight[0].position, [22., 238., 0.]);
    assert_eq!(highlight[2].position, [28., 226., 0.]);
    assert!(
        highlight
            .iter()
            .all(|v| v.tint == [1.; 3] && v.shade == 128. / 255.)
    );
}

#[test]
fn chat_selection_edits_unicode() {
    use winit::keyboard::KeyCode;
    let mut gui = super::Gui::new(false);
    gui.open_chat(false);
    gui.text("hello café");
    gui.move_cursor(KeyCode::ArrowLeft, true);
    assert_eq!(gui.selected_text().as_deref(), Some("é"));
    gui.text("e");
    assert_eq!(gui.input, "hello cafe");
    gui.move_cursor(KeyCode::Home, true);
    assert_eq!(gui.selected_text().as_deref(), Some("hello cafe"));
    assert!(gui.remove_selection());
    assert!(gui.input.is_empty());
    gui.text("message");
    gui.select_all();
    gui.delete();
    assert!(gui.input.is_empty());
    gui.text("abcdef");
    gui.move_cursor(KeyCode::ArrowLeft, true);
    gui.move_cursor(KeyCode::ArrowLeft, true);
    gui.move_cursor(KeyCode::ArrowLeft, false);
    gui.text("!");
    assert_eq!(gui.input, "abcd!ef");
    gui.select_all();
    gui.text(&format!("{}\n{}", "a".repeat(110), "b"));
    assert_eq!(gui.input.len(), 100);
    assert!(!gui.input.contains('\n'));
    assert_eq!(gui.screen, super::Screen::Chat);
    gui.history(true);
    assert!(gui.selected_text().is_none());
}
/// Tab completes the word before the cursor to a player's name and goes on through the others
/// that fit; anything else typed starts it again. Names chat would refuse are passed over.
#[test]
fn tab_completes_player_names_in_chat() {
    use winit::keyboard::KeyCode;
    let names: Vec<String> = ["bob", "Alice", "Albert", "Zoē", "alice"]
        .map(String::from)
        .into();
    let mut gui = super::Gui::new(false);
    gui.open_chat(false);
    gui.text("hi al");
    gui.complete_name(&names);
    assert_eq!(gui.input, "hi Albert");
    gui.complete_name(&names);
    assert_eq!(
        gui.input, "hi Alice",
        "Tab again: the next, once each in any case"
    );
    gui.complete_name(&names);
    assert_eq!(gui.input, "hi Albert", "round to the first");
    // Typed on, Tab starts again from what is there.
    gui.text(" and B");
    gui.complete_name(&names);
    assert_eq!(gui.input, "hi Albert and bob");
    // In the middle of the line, the word before the cursor.
    gui.open_chat(false);
    gui.text("hey al, bob");
    for _ in 0..", bob".len() {
        gui.move_cursor(KeyCode::ArrowLeft, false);
    }
    gui.complete_name(&names);
    assert_eq!(gui.input, "hey Albert, bob");
    assert_eq!(gui.edit_cursor, "hey Albert".len());
    // Nothing fits: the line stays; Zoē has a letter Beta's chat refuses.
    gui.open_chat(false);
    gui.text("zo");
    gui.complete_name(&names);
    assert_eq!(gui.input, "zo");
    // A name that would make the line too long is passed over.
    gui.open_chat(false);
    gui.text(&format!("{} al", "x".repeat(94)));
    gui.complete_name(&names);
    assert_eq!(gui.input, format!("{} Alice", "x".repeat(94)));
    gui.complete_name(&names);
    assert_eq!(gui.input, format!("{} Alice", "x".repeat(94)));
}
#[test]
fn login_chat_history_hides_passwords() {
    let mut gui = Gui::new(true);
    gui.open_chat(true);
    gui.text("login synthetic-secret");
    assert!(
        gui.shown_input(&gui.input, 100)
            .contains("synthetic-secret")
    );
    assert_eq!(gui.submitted(), "/login synthetic-secret");
    assert!(gui.history.is_empty());
    gui.screen = Screen::LoginSettings;
    gui.input.clear();
    gui.focus(false);
    assert!(
        gui.screen.accepts_text(),
        "the keyboard dispatcher must route typing to this field"
    );
    if gui.screen.accepts_text() {
        gui.text("new-password");
    }
    assert_eq!(gui.input, "new-password");
    gui.select_all();
    if gui.screen.accepts_text() {
        gui.text("changed-password");
    }
    assert_eq!(gui.input, "changed-password");
    assert!(gui.address.is_empty() || !gui.address.contains("new-password"));
    assert_eq!(gui.click([80., 202.], (320, 240)), Some(Action::LoginSave));
    gui.screen = Screen::SaveLogin;
    assert_eq!(
        gui.click([90., 178.], (320, 240)),
        Some(Action::LoginAccept)
    );
    assert_eq!(
        gui.click([200., 178.], (320, 240)),
        Some(Action::LoginDecline)
    );
    gui.screen = Screen::Multiplayer;
    gui.server_action(Action::ServerDetails(0)).unwrap();
    // Auto Login is at the foot of the opened description, at the slot's right.
    assert_eq!(
        gui.click([216., 128.], (320, 240)),
        Some(Action::LoginSettings(0))
    );
}
#[test]
fn server_dropdown_never_joins() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.saved = (0..8)
        .map(|i| crate::servers::Server::new(&format!("Saved {i}"), "localhost"))
        .collect();
    gui.servers.statuses = vec![crate::servers::Status::Profile(std::sync::Arc::new(
        crate::server_directory::Profile {
            description: "A long description with words that remain readable. ".repeat(12),
            version: "Beta 1.7.3".into(),
            online: 2,
            max: 20,
            cached: true,
            hydra: false,
            icon: None,
            players: vec!["Alice".into(), "Bob".into()],
        },
    ))];
    // The arrow that opens a description is between the slot's box and the scroll bar.
    assert_eq!(gui.click([277., 50.], (320, 240)), None);
    assert_eq!(gui.server_expanded, Some(0));
    assert_eq!(gui.server_selected, None);
    // The first slot begins at 36; opened it is 36 and 72 high, and one more fits under it.
    assert_eq!(gui.server_visible_rows((320, 240)), 2);
    assert_eq!(gui.server_layout(240.)[1].1, 144.);
    assert_eq!(gui.click([160., 100.], (320, 240)), None);
    assert!(gui.scroll_server_players([160., 100.], (320, 240), -1., &[6; 256]));
    assert_eq!(gui.server_detail_scroll, 3);
    assert_eq!(gui.server_scroll, 0);
    for _ in 0..100 {
        gui.scroll_server_players([160., 100.], (320, 240), -1., &[6; 256]);
    }
    let b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &[6; 256],
    };
    let lines = gui.server_detail_lines(0, &b);
    assert_eq!(gui.server_detail_scroll, lines.len() - SERVER_DETAIL_LINES);
    assert!(!lines.iter().any(|line| line.contains("Alice")
        || line.contains("cached")
        || line.contains("Address:")));
    assert!(lines[0].starts_with("A long description"));
    assert_eq!(gui.click([277., 50.], (320, 240)), None);
    assert_eq!(gui.server_expanded, None);
    assert_eq!(gui.server_detail_scroll, 0);
    // Four slots of 36 fill the list from 32 to 176.
    assert_eq!(gui.server_visible_rows((320, 240)), 4);
    gui.reveal_server(9, (320, 240));
    let top = gui.server_layout(240.).last().unwrap().1;
    gui.click([277., top + 16.], (320, 240));
    assert_eq!(gui.server_expanded, Some(9));
    assert!(gui.server_layout(240.).iter().any(|r| r.0 == 9));
    // No slot is drawn past the list's bottom: all but a slot's last four pixels are drawn.
    for (i, top, height) in gui.server_layout(240.) {
        assert!(top >= 36. && top + height - 4. <= 176.);
        assert!(i < gui.servers.len());
    }
    gui.servers.statuses = vec![crate::servers::Status::NotListed];
    assert!(
        gui.server_detail_lines(0, &b)
            .join(" ")
            .contains("No description available")
    );
}
#[test]
fn server_background_and_refresh() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    let mesh = gui.build((320, 240), [0.; 2], &[6; 256], None);
    assert!(
        mesh.vertices
            .iter()
            .any(|v| v.mode == 24. && v.tint == [32. / 255.; 3])
    );
    assert!(
        mesh.vertices
            .iter()
            .any(|v| v.mode == 24. && v.tint == [64. / 255.; 3])
    );
    let buttons = buttons(&gui, 320., 240.);
    for action in [
        Action::ServerEdit,
        Action::ServerDelete,
        Action::ServerRefresh,
        Action::Main,
    ] {
        // What is done to the list, 28 from the foot.
        let b = buttons.iter().find(|b| b.action == action).unwrap();
        let width = if action == Action::Main { 60. } else { 58. };
        assert_eq!(b.rect[1..], [212., width, 20.]);
    }
    let add = buttons.iter().find(|b| b.action == Action::ServerAdd);
    assert_eq!(add.unwrap().rect, [6., 212., 58., 20.]);
    // The ways into a game: 52 from the foot and 100 wide.
    for (action, x) in [
        (Action::ServerJoin, 6.),
        (Action::DirectConnect, 110.),
        (Action::Friends(FriendsAction::OpenJoin), 214.),
    ] {
        let b = buttons.iter().find(|b| b.action == action).unwrap();
        assert_eq!(b.rect, [x, 188., 100., 20.]);
    }
    assert_eq!(
        gui.click([200., 222.], (320, 240)),
        Some(Action::ServerRefresh)
    );
}

#[test]
fn scroll_bounds_and_drag() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.saved = (0..8)
        .map(|i| crate::servers::Server::new(&format!("Saved {i}"), "localhost"))
        .collect();
    // Ten servers, four of them in view: the list scrolls six.
    gui.scroll_servers(100, (320, 240));
    assert_eq!(gui.server_scroll, 6);
    assert_eq!(
        gui.click([160., 45.], (320, 240)),
        Some(Action::ServerSelect(6))
    );
    gui.reveal_server(0, (320, 240));
    assert_eq!(gui.server_scroll, 0);
    gui.reveal_server(9, (320, 240));
    assert_eq!(gui.server_scroll, 6);
    gui.scroll_servers(-100, (320, 240));
    assert_eq!(gui.server_scroll, 0);
    // GuiSlot's scroll bar is 124 right of the middle, the list's whole height.
    assert_eq!(gui.click([287., 172.], (320, 240)), None);
    assert_eq!(gui.server_scroll, 6);
    assert!(gui.drag_server_list([287., 36.], (320, 240)));
    assert_eq!(gui.server_scroll, 0);
    gui.release_server_scroll();
    assert!(!gui.drag_server_list([287., 172.], (320, 240)));
    gui.servers.saved.clear();
    gui.clamp_server_scroll((320, 240));
    assert_eq!(gui.server_scroll, 0);
}
#[test]
fn player_count_hover_scrolls_names() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.statuses = vec![crate::servers::Status::Profile(std::sync::Arc::new(
        crate::server_directory::Profile {
            description: "Test".into(),
            version: "B1.7.3".into(),
            online: 50,
            max: 100,
            cached: false,
            hydra: false,
            icon: None,
            players: (0..50).map(|i| format!("Player_{i:02}")).collect(),
        },
    ))];
    // The count is on the slot's second line, ending 215 pixels into it.
    assert!(gui.scroll_server_players([250., 50.], (320, 240), -1., &[6; 256]));
    assert!(!gui.scroll_server_players([250., 40.], (320, 240), -1., &[6; 256]));
    assert_eq!(gui.player_list_row, Some(0));
    assert_eq!(gui.player_list_scroll, 3);
    assert_eq!(gui.server_scroll, 0);
    assert!(!gui.scroll_server_players([55., 95.], (320, 240), -1., &[6; 256]));
    assert_eq!(gui.player_list_scroll, 3);
    for _ in 0..100 {
        gui.scroll_server_players([250., 50.], (320, 240), -1., &[6; 256]);
    }
    assert_eq!(gui.player_list_scroll, 50 - player_rows(240.) * 2);
    for _ in 0..100 {
        gui.scroll_server_players([250., 50.], (320, 240), 1., &[6; 256]);
    }
    assert_eq!(gui.player_list_scroll, 0);
    assert_eq!(gui.server_scroll, 0);
}
#[test]
fn server_browser_merges_featured() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    // Featured servers lead the same list as saved servers.
    gui.server_selected = Some(0);
    assert_eq!(gui.servers.entry(0).unwrap().address, "os-mc.net");
    assert!(gui.server_action(Action::ServerEdit).is_err());
    assert!(gui.server_action(Action::ServerDelete).is_err());
    assert!(gui.server_action(Action::ServerDeleteConfirm).is_err());
    let bs = buttons(&gui, 320., 240.);
    assert!(
        !bs.iter()
            .find(|b| b.action == Action::ServerEdit)
            .unwrap()
            .enabled
    );
    assert!(
        !bs.iter()
            .find(|b| b.action == Action::ServerDelete)
            .unwrap()
            .enabled
    );
    assert_eq!(
        gui.click([160., 45.], (320, 240)),
        Some(Action::ServerSelect(0))
    );
    assert_eq!(gui.click([160., 45.], (320, 240)), Some(Action::ServerJoin));
    gui.server_action(Action::ServerAdd).unwrap();
    gui.select_all();
    gui.text("My server");
    assert_eq!(gui.server_name, "My server");
    gui.focus(false);
    gui.text("localhost:25566");
    assert_eq!(gui.address, "localhost:25566");
    gui.server_action(Action::ServerBack).unwrap();
    gui.server_action(Action::DirectConnect).unwrap();
    gui.select_all();
    gui.text("os-mc.net");
    assert_eq!(gui.address, "os-mc.net");
    assert_eq!(gui.server_name, "My server");
    gui.servers.saved = vec![
        crate::servers::Server::new("Saved One", "localhost:25566"),
        crate::servers::Server::new("Saved Two", "localhost:25567"),
    ];
    assert_eq!(
        gui.servers
            .entries()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Old School Minecraft",
            "AlphaPlace!",
            "Saved One",
            "Saved Two"
        ]
    );
    assert_eq!(gui.servers.saved_index(0), None);
    assert_eq!(gui.servers.saved_index(1), None);
    assert_eq!(gui.servers.saved_index(2), Some(0));
    assert_eq!(gui.servers.saved_index(3), Some(1));
    assert_eq!(gui.servers.saved_index(4), None);
    gui.server_selected = Some(3);
    gui.server_action(Action::ServerEdit).unwrap();
    assert_eq!(gui.server_edit, Some(1));
    assert_eq!(gui.server_name, "Saved Two");
    assert_eq!(gui.address, "localhost:25567");
    gui.server_action(Action::ServerBack).unwrap();
    let bs = buttons(&gui, 320., 240.);
    assert!(
        bs.iter()
            .find(|b| b.action == Action::ServerEdit)
            .unwrap()
            .enabled
    );
    assert!(
        bs.iter()
            .find(|b| b.action == Action::ServerDelete)
            .unwrap()
            .enabled
    );
    gui.server_action(Action::ServerDelete).unwrap();
    assert_eq!(gui.screen, Screen::DeleteServer);
}

#[test]
fn server_list_has_four_slots_at_the_smallest_size() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.saved = (0..7)
        .map(|i| crate::servers::Server::new(&format!("Server {i}"), "localhost"))
        .collect();
    // GuiSlotServer's slots are 36 high in a list from 32 to 64 from the foot.
    assert_eq!(gui.server_visible_rows((320, 240)), 4);
    for offset in 0..=5 {
        gui.server_scroll = offset;
        let bs = buttons(&gui, 320., 240.);
        assert_eq!(
            bs.iter()
                .filter(|b| matches!(b.action, Action::ServerSelect(_)))
                .count(),
            4
        );
        // A slot's box is 220 wide about the middle, as GuiSlot selects by it.
        for slot in bs
            .iter()
            .filter(|b| matches!(b.action, Action::ServerSelect(_)))
        {
            assert_eq!((slot.rect[0], slot.rect[2], slot.rect[3]), (50., 220., 36.));
        }
        assert!(
            !bs.iter()
                .any(|b| matches!(b.action, Action::OpenPackFolder))
        );
        for (i, a) in bs.iter().enumerate() {
            for b in bs.iter().skip(i + 1) {
                assert!(
                    a.rect[0] + a.rect[2] <= b.rect[0]
                        || b.rect[0] + b.rect[2] <= a.rect[0]
                        || a.rect[1] + a.rect[3] <= b.rect[1]
                        || b.rect[1] + b.rect[3] <= a.rect[1],
                    "{:?} overlaps {:?}",
                    a.action,
                    b.action
                );
            }
        }
    }
}
#[test]
fn splash_holidays_override_random() {
    use super::*;
    let pool = "First!\nSecond!\nNow in Rust!\nMerry X-mas!\nHappy new year!";
    for (date, expected) in [
        ((12, 24), "Merry X-mas!"),
        ((1, 1), "Happy new year!"),
        ((11, 9), "Happy birthday, ez!"),
        ((6, 1), "Happy birthday, Notch!"),
        ((12, 6), "Happy birthday, moderator_man!"),
        ((12, 9), "Happy birthday, LeowFlow!"),
    ] {
        for seed in 0..100 {
            assert_eq!(
                choose_splash(pool, Some(date), &mut crate::biome::JavaRandom::new(seed)),
                expected
            );
        }
    }
    let mut random = crate::biome::JavaRandom::new(173);
    let mut rust = 0;
    let mut first = 0;
    for _ in 0..20000 {
        match choose_splash(pool, Some((12, 25)), &mut random).as_str() {
            "Now in Rust!" => rust += 1,
            "First!" => first += 1,
            "Second!" => {}
            other => panic!("unexpected splash {other}"),
        }
    }
    assert!((9500..10500).contains(&rust));
    assert!((4500..5500).contains(&first));
    assert!(local_month_day().is_some());
}

#[test]
fn chat_accepts_only_beta_font_characters() {
    let mut gui = super::Gui::new(false);
    gui.screen = super::Screen::Chat;
    gui.text("hi `漢 café ⌂ ~😀");
    assert_eq!(gui.submitted(), "hi  café ⌂ ~");
    assert_eq!(
        (' '..='~').filter(|&c| super::beta_character(c)).count(),
        94
    );
}

#[test]
fn controls_match_java_layout() {
    let mut gui = super::Gui::new(true);
    gui.screen = super::Screen::Controls;
    let expected = [
        (0, "W"),
        (2, "A"),
        (1, "S"),
        (3, "D"),
        (4, "SPACE"),
        (5, "LSHIFT"),
        (7, "Q"),
        (6, "E"),
        (8, "T"),
        // Release 1.6.4's List Players, after Open Chat.
        (crate::settings::LIST_BINDING, "TAB"),
        (9, "F"),
        (10, "R"),
        (11, "G"),
        (12, "LCONTROL"),
        // Oxide's emote wheel follows zoom, and release 1.6.4's Open Command ends the page.
        (crate::settings::EMOTE_BINDING, "B"),
        (crate::settings::COMMAND_BINDING, "SLASH"),
    ];
    for (w, h) in [(320., 240.), (427., 267.), (640., 480.)] {
        let buttons = super::buttons(&gui, w, h);
        assert_eq!(buttons.len(), expected.len() + 2);
        for (row, (index, key)) in expected.into_iter().enumerate() {
            let button = &buttons[row];
            assert_eq!(
                button.rect,
                [
                    (w / 2.).floor() - 155. + (row % 2) as f32 * 160.,
                    // Raised to fit the eighth row.
                    (h / 6.).floor() - 12. + (row / 2) as f32 * 24.,
                    70.,
                    20.
                ]
            );
            assert_eq!(button.label, key);
            assert_eq!(button.action, super::Action::Rebind(index));
        }
        // More Keys and Done share the place of Beta's Done.
        for (button, (dx, action)) in buttons[expected.len()..]
            .iter()
            .zip([(0., Action::MoreControls), (102., Action::SettingsDone)])
        {
            assert_eq!(
                button.rect,
                [
                    (w / 2.).floor() - 100. + dx,
                    (h / 6.).floor() + 180.,
                    98.,
                    20.
                ]
            );
            assert_eq!(button.action, action);
        }
    }
    assert_eq!(
        gui.click([74., 47.], (320, 240)),
        Some(super::Action::Rebind(0))
    );
    assert_eq!(
        gui.click([81., 47.], (320, 240)),
        None,
        "description is not a button"
    );
    gui.pending_binding = Some(0);
    assert_eq!(super::buttons(&gui, 320., 240.)[0].label, "> W <");
    assert_eq!(
        crate::settings::CONTROLS[crate::settings::CHAT_BINDING].0,
        "Open Chat"
    );
    assert_eq!(
        gui.click([10., 140.], (320, 240)),
        Some(Action::Rebind(crate::settings::CHAT_BINDING))
    );
    assert_eq!(
        gui.click([170., 140.], (320, 240)),
        Some(Action::Rebind(crate::settings::LIST_BINDING))
    );
    assert_eq!(
        gui.click([170., 188.], (320, 240)),
        Some(Action::Rebind(crate::settings::ZOOM_BINDING))
    );
    // Done still fits a screen 240 high.
    assert_eq!(
        gui.click([200., 238.], (320, 240)),
        Some(Action::SettingsDone)
    );
}
#[test]
fn cache_clear_disabled_while_working() {
    let mut gui = Gui::new(true);
    gui.open_options();
    assert_eq!(
        gui.click([240., 50.], (320, 240)),
        Some(Action::Change(crate::settings::Setting::Difficulty))
    );
    assert_eq!(
        gui.click([80., 50.], (320, 240)),
        Some(Action::SetSlider(crate::settings::Setting::Fov, 0.5))
    );
    assert!(gui.release_slider());
    assert_eq!(
        gui.click([240., 146.], (320, 240)),
        Some(Action::MultiplayerSettings)
    );
    gui.screen = Screen::MultiplayerSettings;
    assert_eq!(
        gui.click([240., 186.], (320, 240)),
        Some(Action::Change(
            crate::settings::Setting::DisableOsmCosmetics
        ))
    );
    assert_eq!(
        gui.click([80., 186.], (320, 240)),
        Some(Action::ClearAppearanceCache)
    );
    gui.appearance_cache_busy = true;
    assert_eq!(gui.click([80., 186.], (320, 240)), None);
    let button = buttons(&gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == Action::ClearAppearanceCache)
        .unwrap();
    assert_eq!(button.label, "Clearing Cache...");
    assert!(!button.enabled);
    gui.settings_back();
    assert_eq!(gui.screen, Screen::Options);
    gui.screen = Screen::OxideSettings;
    assert!(
        !buttons(&gui, 320., 240.)
            .iter()
            .any(|b| b.action == Action::ClearAppearanceCache)
    );
}
#[test]
fn settings_menus_fit() {
    use crate::settings::Setting;
    let mut gui = Gui::new(true);
    for screen in [
        Screen::Options,
        Screen::SoundSettings,
        Screen::RaytracedAudio,
        Screen::OxideSettings,
        Screen::VideoSettings,
        Screen::MultiplayerSettings,
        Screen::Performance,
        Screen::Detail,
    ] {
        gui.screen = screen;
        let controls = buttons(&gui, 320., 240.);
        if screen == Screen::Options {
            for (action, x, y) in [
                (Action::VideoSettings, 5., 112.),
                (Action::OxideSettings, 165., 112.),
                (Action::Controls, 5., 136.),
                (Action::MultiplayerSettings, 165., 136.),
                (Action::Language, 5., 160.),
                (Action::SoundSettings, 165., 160.),
            ] {
                let button = controls
                    .iter()
                    .find(|button| button.action == action)
                    .unwrap();
                assert_eq!(button.rect, [x, y, 150., 20.]);
                assert_eq!(gui.click([x + 75., y + 10.], (320, 240)), Some(action));
            }
        }
        if screen == Screen::OxideSettings {
            // The dropped items' choice is beside the Creative menu's, and raytraced
            // audio is under them, in the last row.
            let rect = |action| controls.iter().find(|b| b.action == action).unwrap().rect;
            let [creative, items] =
                [Setting::CreativeMenu, Setting::DroppedItems].map(Action::Change);
            assert_eq!(rect(creative), [5., 146., 150., 20.]);
            assert_eq!(rect(items), [165., 146., 150., 20.]);
            assert_eq!(rect(Action::RaytracedAudio), [5., 170., 150., 20.]);
        }
        for (index, button) in controls.iter().enumerate() {
            let [x, y, width, height] = button.rect;
            assert!(x >= 0. && y >= 0. && x + width <= 320. && y + height <= 240.);
            for other in &controls[index + 1..] {
                let [ox, oy, ow, oh] = other.rect;
                assert!(
                    x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y,
                    "overlapping {screen:?} buttons: {} and {}",
                    button.label,
                    other.label
                );
            }
        }
        if screen == Screen::VideoSettings {
            assert_eq!(
                controls[..3]
                    .iter()
                    .map(|button| button.action)
                    .collect::<Vec<_>>(),
                [Setting::CloudHeight, Setting::HandFov, Setting::Brightness].map(Action::Change)
            );
            assert_eq!(controls[3].action, Action::Performance);
            assert_eq!(controls[3].rect[0], controls[1].rect[0]);
            assert_eq!(controls[3].rect[1], controls[1].rect[1] + 24.);
            assert!(controls[4..].iter().all(|button| {
                button.rect[1] > controls[2].rect[1]
                    && !matches!(button.action, Action::Change(setting) if gui.options.slider(setting).is_some())
            }));
            // The debug builds' Shaders is beside Done.
            let grid: Vec<_> = (controls.iter())
                .filter(|button| button.label != "Shaders")
                .collect();
            for pair in grid.windows(2) {
                let [x, y, width, height] = pair[0].rect;
                let [next_x, next_y, _, _] = pair[1].rect;
                // The row above Done is the notices'.
                if pair[1].action == Action::SettingsDone {
                    assert_eq!(next_y - (y + height), 28.);
                } else if next_y == y {
                    assert_eq!(next_x - (x + width), 10.);
                } else {
                    assert_eq!(next_y - (y + height), 4.);
                }
            }
        }
        for (setting, menu) in [
            (Setting::CloudHeight, Screen::VideoSettings),
            (Setting::HandFov, Screen::VideoSettings),
            (Setting::ChatScale, Screen::MultiplayerSettings),
            (Setting::Brightness, Screen::VideoSettings),
            (Setting::SmoothZoom, Screen::VideoSettings),
            (Setting::DebugPerformance, Screen::Performance),
            (Setting::DistantLand, Screen::Detail),
            (Setting::EntityDistance, Screen::Detail),
            (Setting::DebugWatermark, Screen::OxideSettings),
            (Setting::DroppedItems, Screen::OxideSettings),
            (Setting::RaytracedAudio, Screen::RaytracedAudio),
            (Setting::RaytracedReverb, Screen::RaytracedAudio),
            (Setting::Fov, Screen::Options),
            (Setting::VSync, Screen::VideoSettings),
        ] {
            assert_eq!(
                controls
                    .iter()
                    .filter(|button| button.action == Action::Change(setting))
                    .count(),
                usize::from(screen == menu),
                "{setting:?} in {screen:?}"
            );
        }
    }
    for parent in [Screen::Main, Screen::Pause] {
        gui.screen = parent;
        gui.open_options();
        assert_eq!(
            gui.click([240., 122.], (320, 240)),
            Some(Action::OxideSettings)
        );
        gui.screen = Screen::OxideSettings;
        assert_eq!(gui.shows_world(), parent == Screen::Pause);
        assert_eq!(
            gui.click([10., 84.], (320, 240)),
            Some(Action::Change(Setting::DebugWatermark))
        );
        gui.settings_back();
        assert_eq!(gui.screen, Screen::Options);
        gui.settings_back();
        assert_eq!(gui.screen, parent);
    }
}
#[test]
fn logo_editor_works_from_menus() {
    for parent in [Screen::Main, Screen::Pause] {
        let mut gui = Gui::new(true);
        gui.screen = parent;
        gui.open_options();
        gui.screen = Screen::OxideSettings;
        assert_eq!(
            gui.click([10., 36.], (320, 240)),
            Some(Action::Change(crate::settings::Setting::MenuLogo))
        );
        assert_eq!(
            gui.click([240., 36.], (320, 240)),
            Some(Action::EditLogoText)
        );
        let controls = buttons(&gui, 320., 240.);
        for (i, a) in controls.iter().enumerate() {
            for b in &controls[i + 1..] {
                assert!(
                    !(a.rect[0] < b.rect[0] + b.rect[2]
                        && b.rect[0] < a.rect[0] + a.rect[2]
                        && a.rect[1] < b.rect[1] + b.rect[3]
                        && b.rect[1] < a.rect[1] + a.rect[3])
                );
            }
        }
        gui.edit_logo_text();
        assert!(gui.screen.accepts_text());
        assert_eq!(gui.input, "oxide");
        assert_eq!(gui.shows_world(), parent == Screen::Pause);
        gui.select_all();
        gui.text("My Server 173!§☃\n");
        assert_eq!(gui.input, "My Server 173!");
        gui.finish_logo_text(true);
        assert_eq!(gui.options.classic_logo_text, "My Server 173!");
        assert_eq!(gui.screen, Screen::OxideSettings);
        gui.edit_logo_text();
        gui.select_all();
        gui.text("cancel");
        gui.finish_logo_text(false);
        assert_eq!(gui.options.classic_logo_text, "My Server 173!");
        gui.edit_logo_text();
        gui.select_all();
        gui.backspace();
        gui.finish_logo_text(true);
        assert_eq!(gui.options.classic_logo_text, "oxide");
    }
}
#[test]
fn logos_keep_bitmap_and_fit() {
    let rows = logo_rows("Minecraft");
    let expected = [
        " *   * * *   * *** *** *** *** *** ***",
        " ** ** * **  * *   *   * * * * *    * ",
        " * * * * * * * **  *   **  *** **   * ",
        " *   * * *  ** *   *   * * * * *    * ",
        " *   * * *   * *** *** * * * * *    * ",
    ];
    for (row, expected) in rows.iter().zip(expected) {
        assert_eq!(
            row.iter()
                .map(|&b| if b { '*' } else { ' ' })
                .collect::<String>(),
            expected
        );
    }
    let mut gui = Gui::new(true);
    gui.options.menu_logo = crate::settings::MenuLogo::Oxide;
    let mesh = gui.build((320, 240), [0.; 2], &[6; 256], None);
    let vertices: Vec<_> = mesh.vertices.iter().filter(|v| v.mode == 52.).collect();
    assert_eq!(vertices.len(), 4);
    assert_eq!(
        vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min),
        24.
    );
    assert_eq!(
        vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::NEG_INFINITY, f32::max),
        80.
    );
}

#[test]
fn sleep_button_and_fov_slider() {
    let mut gui = super::Gui::new(false);
    gui.screen = super::Screen::Sleep;
    assert!(gui.shows_world());
    let button = super::buttons(&gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == super::Action::LeaveBed)
        .unwrap();
    assert_eq!(button.rect, [60., 200., 200., 20.]);
    assert_eq!(
        gui.click([160., 210.], (320, 240)),
        Some(super::Action::LeaveBed)
    );
    gui.screen = super::Screen::Options;
    let button = super::buttons(&gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == super::Action::Change(crate::settings::Setting::Fov))
        .unwrap();
    assert_eq!(
        gui.click([button.rect[0] + 4., button.rect[1] + 10.], (320, 240)),
        Some(super::Action::SetSlider(crate::settings::Setting::Fov, 0.))
    );
    assert!(gui.drag_slider(
        [button.rect[0] + button.rect[2], button.rect[1] + 10.],
        (320, 240)
    ));
    assert_eq!(gui.options.fov, 110);
    assert_eq!(
        gui.options.label(crate::settings::Setting::Fov),
        "FOV: Quake Pro"
    );
    gui.active_slider = None;
    gui.screen = super::Screen::VideoSettings;
    let arm = super::buttons(&gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == super::Action::Change(crate::settings::Setting::HandFov))
        .unwrap();
    assert_eq!(
        gui.click([arm.rect[0] + 4., arm.rect[1] + 10.], (320, 240)),
        Some(super::Action::SetSlider(
            crate::settings::Setting::HandFov,
            0.
        ))
    );
    assert!(gui.drag_slider([arm.rect[0] + arm.rect[2], arm.rect[1] + 10.], (320, 240)));
    assert_eq!(gui.options.hand_fov, 110);
}
use super::*;
#[test]
fn chat_below_screens_and_fades() {
    let mut gui = Gui::new(false);
    let chat = VecDeque::from([("Layer test".into(), Instant::now())]);
    for screen in [
        Screen::Game,
        Screen::Chat,
        Screen::Pause,
        Screen::Death,
        Screen::Sign,
        Screen::Options,
    ] {
        gui.screen = screen;
        gui.options_parent = Screen::Pause;
        let (messages, modal) = gui.build_layers((960, 720), [0.; 2], &[6; 256], Some(&chat), None);
        assert!(!messages.indices.is_empty(), "{screen:?}");
        let combined = gui.build((960, 720), [0.; 2], &[6; 256], Some(&chat));
        assert_eq!(
            combined.indices.len(),
            messages.indices.len() + modal.indices.len()
        );
        if !modal.indices.is_empty() {
            assert_eq!(
                combined.indices[messages.indices.len()] as usize,
                messages.vertices.len()
            );
        }
    }
    assert_eq!(chat_alpha(9., false), 254); // Java double rounding at tick 180
    assert_eq!(chat_alpha(9.5, false), 63);
    assert_eq!(chat_alpha(10., false), 0);
    assert_eq!(chat_alpha(60., true), 255);
}

#[test]
fn performance_notices_follow_pending() {
    use crate::settings::Setting;
    let mut gui = Gui::new(true);
    assert_eq!(gui.performance_notices(), [None, None]);
    gui.options.change(Setting::MeshThreads);
    assert_eq!(gui.performance_notices(), [None, None]);
    gui.active_mesh_threads = Some(gui.options.mesh_threads);
    gui.options.change(Setting::GpuPreference);
    assert!(matches!(gui.performance_notices(), [Some(_), None]));
    gui.options.change(Setting::MeshThreads);
    assert!(matches!(gui.performance_notices(), [Some(_), Some(_)]));
    gui.options.change(Setting::GpuPreference);
    assert!(matches!(gui.performance_notices(), [None, Some(_)]));
    gui.active_mesh_threads = Some(gui.options.mesh_threads);
    assert_eq!(gui.performance_notices(), [None, None]);
}

#[test]
fn performance_controls_fit() {
    use crate::settings::Setting;
    let mut gui = Gui::new(true);
    gui.screen = Screen::Performance;
    let entries = buttons(&gui, 320., 240.);
    assert!(
        !entries
            .iter()
            .any(|b| b.label.starts_with("World Resolution"))
    );
    let done = entries
        .iter()
        .find(|entry| entry.action == Action::SettingsDone)
        .unwrap();
    let slider = entries
        .iter()
        .find(|entry| entry.action == Action::Change(Setting::GraphicsQuality))
        .unwrap();
    assert_eq!(slider.rect[0] + slider.rect[2] / 2., 160.);
    assert_eq!(slider.rect[2], 310.);
    assert_eq!(done.rect[0] + done.rect[2] / 2., 160.);
    assert!(done.rect[1] >= slider.rect[1] + slider.rect[3]);
    assert!(done.rect[1] + done.rect[3] <= 240.);
    // Distance & Detail... is beside Render Distance, and leads back to this screen.
    let mut actions = Setting::PERFORMANCE.map(Action::Change).to_vec();
    actions.insert(1, Action::Detail);
    for (index, action) in actions.into_iter().enumerate() {
        let [x, y, width, height] = entries
            .iter()
            .find(|entry| entry.action == action)
            .unwrap()
            .rect;
        assert_eq!(y, performance_grid_top(240.) + (index / 2) as f32 * 24.);
        // Two to a row, under one another.
        assert_eq!((x, width), (5. + (index % 2) as f32 * 160., 150.));
        assert!(y + height <= slider.rect[1]);
        assert_eq!(
            gui.click([x + width / 2., y + height / 2.], (320, 240)),
            Some(action)
        );
    }
    assert_eq!(
        gui.click([160., slider.rect[1] + 10.], (320, 240)),
        Some(Action::SetSlider(Setting::GraphicsQuality, 0.5))
    );
    gui.screen = Screen::Detail;
    // How the distant land is drawn is nothing to choose while there is none.
    for shown in [true, false] {
        gui.options.distant_land = shown;
        for button in buttons(&gui, 320., 240.) {
            let of_it = [Setting::FullDetail, Setting::LandDetail]
                .map(Action::Change)
                .contains(&button.action);
            assert_eq!(button.enabled, shown || !of_it, "{}", button.label);
        }
    }
    gui.settings_back();
    assert_eq!(gui.screen, Screen::Performance);
}

#[test]
fn performance_and_video_hover_hints() {
    use crate::settings::Setting;
    let mut gui = Gui::new(true);
    let widths = [6; 256];
    let b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    let over = |gui: &Gui, action: Action, w, h| {
        let [x, y, _, _] = buttons(gui, w, h)
            .iter()
            .find(|entry| entry.action == action)
            .unwrap_or_else(|| panic!("{action:?} has no button"))
            .rect;
        [x + 3., y + 3.]
    };
    // Every option of the Performance screen and of Video Settings says what it does, and the
    // Performance button says where it leads. Smooth Lighting is a button of its own kind.
    let performance = Setting::PERFORMANCE
        .into_iter()
        .chain([Setting::GraphicsQuality])
        .map(Action::Change)
        .chain([Action::Detail]);
    let detail = Setting::DETAIL.into_iter().map(Action::Change);
    let video = Setting::VIDEO
        .into_iter()
        .map(|setting| match setting {
            Setting::SmoothLighting => Action::ToggleSmoothLighting,
            setting => Action::Change(setting),
        })
        .chain([Action::Performance]);
    let screens = [
        (Screen::Performance, performance.collect::<Vec<_>>()),
        (Screen::Detail, detail.collect()),
        (Screen::VideoSettings, video.collect()),
    ];
    for (screen, actions) in &screens {
        gui.screen = *screen;
        for (w, h) in [(320., 240.), (427., 240.), (640., 480.)] {
            for action in actions {
                let mouse = over(&gui, *action, w, h);
                let lines = hint_lines(&gui, &b, w, h, mouse)
                    .unwrap_or_else(|| panic!("{action:?} has no hint"));
                assert!(!lines.is_empty() && lines.iter().all(|line| b.width(line) <= 170.));
                // It is beside the pointer, as later Minecraft's is: twelve pixels to its
                // right and twelve up, or to its left where the screen ends, and its box
                // (four pixels about it) is on the screen whole.
                let at = |mouse: [f32; 2]| {
                    let size = [w as i32, h as i32];
                    crate::tooltip::hint_place(&b, &lines, mouse.map(|v| v as i32), size)
                };
                let [x, y, width, height] = at(mouse);
                assert!(
                    x >= 4 && y >= 4 && x + width + 4 <= w as i32 && y + height + 4 <= h as i32
                );
                let pointer = mouse.map(|v| v as i32);
                let beside = x == pointer[0] + 12 || x + width <= pointer[0] - 12;
                assert!(beside || x == 4, "{action:?}");
                assert!(y <= pointer[1] - 12 || y == 4, "{action:?}");
            }
        }
    }
    // It goes where the pointer goes, and turns to the pointer's left at the screen's right.
    let short = ["Smooth", "Lighting"];
    let place = |mouse| crate::tooltip::hint_place(&b, &short, mouse, [320, 240]);
    assert_eq!(place([100, 100]), [112, 88, 48, 18]);
    assert_eq!(place([105, 103]), [117, 91, 48, 18]);
    assert_eq!(place([300, 100]), [300 - 12 - 48, 88, 48, 18]);
    // Nor does it leave the screen above or below, or where it fits on neither side.
    assert_eq!(place([100, 5])[1], 4);
    assert_eq!(place([100, 238])[1], 240 - 18 - 4);
    let long = ["a".repeat(50)];
    let [x, _, width, _] = crate::tooltip::hint_place(&b, &long, [160, 100], [320, 240]);
    assert_eq!((x, width), (4, 300));
    // The two screens that share Render Distance say the same of it.
    assert_eq!(
        button_hint(
            Screen::VideoSettings,
            Action::Change(Setting::RenderDistance)
        ),
        button_hint(Screen::Performance, Action::Change(Setting::RenderDistance))
    );
    gui.screen = Screen::Performance;
    let size = (320, 240);
    let hovered = over(&gui, Action::Change(Setting::RenderDistance), 320., 240.);
    let plain = gui.build(size, [1., 1.], &widths, None).vertices.len();
    assert!(gui.build(size, hovered, &widths, None).vertices.len() > plain);
    assert!(hint_lines(&gui, &b, 320., 240., [1., 1.]).is_none());
    let done = over(&gui, Action::SettingsDone, 320., 240.);
    assert!(hint_lines(&gui, &b, 320., 240., done).is_none());
    // The hint is drawn in the box every tooltip has: release 1.6.4's has a purple edge.
    let purple = |gui: &Gui| {
        gui.build(size, hovered, &widths, None)
            .vertices
            .iter()
            .filter(|v| v.tint == [80. / 255., 0., 1.])
            .count()
    };
    assert_eq!(purple(&gui), 0);
    crate::tooltip::set_modern(true);
    assert!(purple(&gui) > 0);
    crate::tooltip::set_modern(false);
    // Dragging the quality slider across the grid shows no hints.
    gui.click(
        over(&gui, Action::Change(Setting::GraphicsQuality), 320., 240.),
        size,
    );
    assert!(hint_lines(&gui, &b, 320., 240., hovered).is_none());
    gui.release_slider();
    // The other screens' buttons have none: the same option on Options says nothing.
    gui.screen = Screen::Options;
    for button in buttons(&gui, 320., 240.) {
        let [x, y, ..] = button.rect;
        assert!(hint_lines(&gui, &b, 320., 240., [x + 3., y + 3.]).is_none());
        assert_eq!(button_hint(Screen::Options, button.action), None);
    }
}

#[test]
fn player_list_is_drawn_in_the_tooltips_box() {
    let widths = [6; 256];
    let profile = crate::server_directory::Profile {
        description: String::new(),
        version: String::new(),
        online: 3,
        max: 20,
        cached: false,
        hydra: false,
        players: vec!["Notch".into(), "jeb_".into(), "Dinnerbone".into()],
        icon: None,
    };
    let draw = |modern: bool| {
        crate::tooltip::set_modern(modern);
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        player_tooltip(&mut b, &profile, 0, [100., 100.], 427., 240.);
        crate::tooltip::set_modern(false);
        b.mesh
    };
    let (classic, modern) = (draw(false), draw(true));
    // Beta's box is one quad, black and three quarters opaque, about the names.
    let quad = &classic.vertices[0..4];
    assert!(quad.iter().all(|v| v.tint == [0.; 3]));
    assert!(quad.iter().all(|v| (v.shade - 192. / 255.).abs() < 1e-6));
    let (left, top) = (quad[3].position[0], quad[3].position[1]);
    let (right, bottom) = (quad[1].position[0], quad[1].position[1]);
    // The names begin four pixels inside the list's own box, eight right of the pointer and
    // twelve under it: the tooltip's box is three pixels about them.
    assert_eq!((left, top), (100. + 8. + 4. - 3., 100. + 12. + 4. - 3.));
    // The list is 76 by 38: "Dinnerbone", the widest name at 60, with eight about its column and
    // eight about the list, and three lines of ten with eight about them. The tooltip's box
    // is a pixel inside that all round.
    assert_eq!((right - left, bottom - top), (76. - 2., 38. - 2.));
    // Release 1.6.4's is nine quads with a purple edge, about the same names.
    assert_eq!(modern.vertices.len(), classic.vertices.len() + 8 * 4);
    assert!(
        modern
            .vertices
            .iter()
            .any(|v| v.tint == [80. / 255., 0., 1.])
    );
}

#[test]
fn title_options_hide_world_settings() {
    let mut gui = Gui::new(true);
    assert!(!gui.shows_world());
    gui.open_options();
    assert!(!gui.shows_world());
    gui.screen = Screen::Pause;
    gui.open_options();
    assert!(gui.shows_world());
    gui.screen = Screen::Performance;
    assert!(gui.shows_world());
}
#[test]
fn sliders_capture_drag() {
    use crate::{settings::Setting, sound_rules::Category};
    let mut gui = Gui::new(true);
    gui.open_options();
    // Options > Music & Sounds..., under Multiplayer Settings.
    assert_eq!(
        gui.click([240., 170.], (320, 240)),
        Some(Action::SoundSettings)
    );
    gui.screen = Screen::SoundSettings;
    assert!(gui.held_volume().is_none());
    assert_eq!(
        gui.click([9., 57.], (320, 240)),
        Some(Action::SetSlider(Setting::Volume(Category::Music), 0.))
    );
    assert_eq!(gui.held_volume(), Some(Category::Music));
    assert!(gui.drag_slider([400., 200.], (320, 240)));
    assert_eq!(gui.options.volume(Category::Music), 100);
    assert!(gui.drag_slider([-10., 200.], (320, 240)));
    assert_eq!(gui.options.volume(Category::Music), 0);
    assert!(gui.release_slider());
    assert!(gui.held_volume().is_none());
    assert!(!gui.drag_slider([100., 57.], (320, 240)));
    assert_eq!(gui.options.volume(Category::Music), 0);
    gui.settings_back();
    assert_eq!(gui.screen, Screen::Options);
}
/// The Raytraced Audio screen's sliders do something, and so can be dragged, while it is on.
#[test]
fn raytraced_sliders_wait_for_it_to_be_on() {
    use crate::settings::Setting;
    let mut gui = Gui::new(true);
    gui.screen = Screen::RaytracedAudio;
    let size = (320, 240);
    assert_eq!(gui.click([240., 74.], size), None);
    let switch = Action::Change(Setting::RaytracedAudio);
    assert_eq!(gui.click([160., 50.], size), Some(switch));
    gui.options.change(Setting::RaytracedAudio);
    assert!(matches!(
        gui.click([240., 74.], size),
        Some(Action::SetSlider(Setting::RaytracedReverb, _))
    ));
    assert!(gui.drag_slider([400., 74.], size));
    assert_eq!(gui.options.raytraced_reverb, 400);
    assert!(gui.release_slider());
    for setting in Setting::RAYTRACED {
        assert!(button_hint(Screen::RaytracedAudio, Action::Change(setting)).is_some());
    }
    gui.settings_back();
    assert_eq!(gui.screen, Screen::OxideSettings);
}
/// The rectangles GuiScreenOptionsSounds.initGui (release 1.8.9) gives on a 427x240 screen.
#[test]
fn sound_sliders_are_where_release_1_8_has_them() {
    use crate::{settings::Setting, sound_rules::Category};
    let mut gui = Gui::new(true);
    gui.screen = Screen::SoundSettings;
    gui.options
        .set_slider(Setting::Volume(Category::Weather), 0.);
    gui.options
        .set_slider(Setting::Volume(Category::Ambient), 0.5);
    let found: Vec<_> = buttons(&gui, 427., 240.)
        .into_iter()
        .map(|b| (b.label, b.rect))
        .collect();
    let expected = [
        ("Master Volume: 100%", [58., 28., 310., 20.]),
        ("Music: 100%", [58., 52., 150., 20.]),
        ("Jukebox/Noteblocks: 100%", [218., 52., 150., 20.]),
        ("Weather: OFF", [58., 76., 150., 20.]),
        ("Blocks: 100%", [218., 76., 150., 20.]),
        ("Hostile Creatures: 100%", [58., 100., 150., 20.]),
        ("Friendly Creatures: 100%", [218., 100., 150., 20.]),
        ("Players: 100%", [58., 124., 150., 20.]),
        ("Ambient/Environment: 50%", [218., 124., 150., 20.]),
        ("Done", [113., 208., 200., 20.]),
    ];
    assert_eq!(found, expected.map(|(label, rect)| (label.into(), rect)));
}
#[test]
fn sensitivity_slider_uses_beta_gui_pixels() {
    let mut gui = Gui::new(true);
    gui.open_options();
    let size = (961, 721);
    let (scale, (w, h)) = gui_size(size);
    let slider = buttons(&gui, w, h)
        .into_iter()
        .find(|button| button.action == Action::Change(Setting::Sensitivity))
        .unwrap();
    assert_eq!(scale, 3.);
    assert_eq!(slider.rect, [165., 64., 150., 20.]);

    assert_eq!(gui.click([512., 190.], size), None);
    let Some(Action::SetSlider(Setting::Sensitivity, value)) = gui.click([512.9, 191.9], size)
    else {
        panic!("the first row of the slider should accept the click");
    };
    assert_eq!(value.to_bits(), 0x3c66c2b4);
    gui.options.set_slider(Setting::Sensitivity, value);
    assert!(!gui.drag_slider([1000., 900.], size));
    assert_eq!(gui.options.sensitivity, value);
    gui.sample_sensitivity_drag([1000., 900.], size);
    assert_eq!(gui.options.sensitivity, 1.);
    gui.sample_sensitivity_drag([0., -25.], size);
    assert_eq!(gui.options.sensitivity, 0.);
    assert!(!gui.release_slider(), "releasing sensitivity does not save");
    gui.sample_sensitivity_drag([1000., 900.], size);
    assert_eq!(gui.options.sensitivity, 0.);

    gui.options.set_slider(Setting::Sensitivity, 0.1234);
    let mesh = gui.build(size, [512., 200.], &[6; 256], None);
    assert!(mesh.vertices.iter().any(|vertex| {
        vertex.position == [546., 192., 0.] && vertex.uv == [0., 66. / 256.] && vertex.mode == 4.
    }));

    assert_eq!(
        gui.click([512., 191.], size),
        Some(Action::SetSlider(Setting::Sensitivity, value))
    );
    gui.screen = Screen::Error;
    gui.sample_sensitivity_drag([1000., 900.], size);
    assert_eq!(gui.options.sensitivity, 0.1234);
    assert!(gui.active_slider.is_none());
}

#[test]
fn video_settings_live_toggle() {
    use crate::settings::Setting;
    for parent in [Screen::Main, Screen::Pause] {
        let mut gui = Gui::new(true);
        gui.screen = parent;
        gui.open_options();
        assert_eq!(
            gui.click([80., 122.], (320, 240)),
            Some(Action::VideoSettings)
        );
        gui.screen = Screen::VideoSettings;
        assert_eq!(
            gui.click([80., 132.], (320, 240)),
            Some(Action::ToggleSmoothLighting)
        );
        assert_eq!(
            gui.click([240., 132.], (320, 240)),
            Some(Action::Change(Setting::Anaglyph))
        );
        assert_eq!(
            gui.click([80., 60.], (320, 240)),
            Some(Action::SetSlider(Setting::Brightness, 0.5))
        );
        assert!(gui.release_slider());
        assert_eq!(
            gui.click([80., 84.], (320, 240)),
            Some(Action::Change(Setting::SmoothZoom))
        );
        assert_eq!(
            gui.click([9., 36.], (320, 240)),
            Some(Action::SetSlider(Setting::CloudHeight, 0.))
        );
        assert!(gui.drag_slider([400., 36.], (320, 240)));
        assert_eq!(gui.options.cloud_height, 256);
        assert!(gui.drag_slider([-10., 36.], (320, 240)));
        assert_eq!(gui.options.cloud_height, 108);
        assert!(gui.release_slider());
        assert_eq!(
            gui.click([160., 228.], (320, 240)),
            Some(Action::SettingsDone)
        );
        gui.settings_back();
        assert_eq!(gui.screen, Screen::Options);
        gui.settings_back();
        assert_eq!(gui.screen, parent);
    }
}
#[test]
fn video_settings_notices() {
    use crate::settings::{GraphicsBackend, Setting};

    let mut gui = Gui::new(true);
    let size = (320, 240);
    let renderer = Action::Change(Setting::Renderer);
    let widths = [6; 256];
    let assert_notices = |gui: &Gui, notices: &[(&str, f32)]| {
        let actual = gui
            .build(size, [0.; 2], &widths, None)
            .vertices
            .into_iter()
            .filter(|v| v.mode == 7. && (194. ..=214.).contains(&v.position[1]))
            .collect::<Vec<_>>();
        let mut expected = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        for &(text, y) in notices {
            // Over the middle of Done.
            expected.center(text, 160., y, [0.75; 3]);
        }
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&actual),
            bytemuck::cast_slice::<_, u8>(&expected.mesh.vertices),
        );
    };

    gui.open_options();
    assert!(
        !buttons(&gui, 320., 240.)
            .iter()
            .any(|b| b.action == renderer)
    );
    gui.screen = Screen::VideoSettings;
    gui.startup_graphics_backend = GraphicsBackend::Vulkan;
    gui.options.graphics_backend = GraphicsBackend::Vulkan;
    assert_notices(&gui, &[]);
    assert_eq!(gui.click([240., 60.], size), Some(Action::Performance));
    assert_eq!(gui.click([240., 84.], size), Some(renderer));
    // Not the button's next: on Linux that is OpenGL, which has a notice of its own.
    gui.options.graphics_backend = GraphicsBackend::Auto;
    assert_notices(&gui, &[("Restart required", 200.)]);

    gui.settings_back();
    assert_eq!(gui.screen, Screen::Options);
    gui.screen = Screen::VideoSettings;
    gui.graphics_backend_override = Some(GraphicsBackend::Auto);
    assert_notices(
        &gui,
        &[("Launch override: Auto", 195.), ("Restart required", 205.)],
    );
    gui.options.graphics_backend = GraphicsBackend::Vulkan;
    assert_notices(&gui, &[("Launch override: Auto", 200.)]);

    // OpenGL is warned of when chosen, and when Auto could open nothing else.
    gui.graphics_backend_override = None;
    let plain = gui.build(size, [0.; 2], &widths, None);
    let amber = |gui: &Gui| {
        let mesh = gui.build(size, [0.; 2], &widths, None);
        let rows: Vec<_> = (mesh.vertices.iter())
            .filter(|v| v.mode == 7. && v.tint == [1., 0.67, 0.])
            .map(|v| v.position)
            .collect();
        // In the free row: over Done, under the row above and on the screen.
        assert!(
            rows.iter()
                .all(|p| p[0] >= 0. && p[0] <= 320. && p[1] >= 190. && p[1] <= 218.)
        );
        !rows.is_empty()
    };
    assert!(!plain.vertices.is_empty() && !amber(&gui));
    gui.opengl_active = true;
    assert!(amber(&gui));
    gui.opengl_active = false;
    gui.options.graphics_backend = GraphicsBackend::OpenGl;
    assert!(amber(&gui));
    gui.graphics_backend_override = Some(GraphicsBackend::Vulkan);
    assert!(amber(&gui));
}
#[test]
fn death_screen_respawns_once() {
    let mut gui = Gui::new(false);
    gui.screen = Screen::Death;
    assert_eq!(gui.click([160., 142.], (320, 240)), Some(Action::Respawn));
    assert_eq!(gui.click([160., 166.], (320, 240)), Some(Action::Main));
    gui.screen = Screen::Respawning;
    assert_eq!(gui.click([160., 142.], (320, 240)), None);
    assert_eq!(gui.click([160., 166.], (320, 240)), Some(Action::Main));
}
#[test]
fn disabled_buttons_and_chat_limit() {
    let mut g = Gui::new(true);
    let bs = buttons(&g, 320., 240.);
    // Singleplayer, Multiplayer, Texture Packs, Mods, Options and Quit.
    assert_eq!(bs.iter().filter(|b| b.enabled).count(), 6);
    assert_eq!(
        g.click([160., 115.], (320, 240)),
        Some(Action::Singleplayer)
    );
    g.open_chat(false);
    g.text(&"x".repeat(120));
    assert_eq!(g.input.len(), 100);
    assert_eq!(g.submitted().len(), 100);
    g.open_chat(false);
    g.history(true);
    assert_eq!(g.input.len(), 100);
}

#[test]
fn bindings_use_keyboard_names() {
    use winit::keyboard::KeyCode;
    assert_eq!(key_name(KeyCode::KeyW), "W");
    assert_eq!(key_name(KeyCode::Space), "SPACE");
    assert_eq!(key_name(KeyCode::ShiftLeft), "LSHIFT");
    assert_eq!(key_name(KeyCode::Digit1), "1");
}
#[test]
fn shaders_button_is_debug_only() {
    let mut gui = Gui::new(true);
    gui.screen = Screen::VideoSettings;
    let controls = buttons(&gui, 320., 240.);
    assert_eq!(
        controls.iter().any(|b| b.label == "Shaders"),
        cfg!(debug_assertions)
    );
    #[cfg(debug_assertions)]
    for parent in [Screen::Main, Screen::Pause] {
        gui.options_parent = parent;
        gui.screen = Screen::VideoSettings;
        let button = controls
            .iter()
            .find(|b| b.action == Action::Shaders)
            .unwrap();
        assert_eq!(
            gui.click([button.rect[0] + 5., button.rect[1] + 5.], (320, 240)),
            Some(Action::Shaders)
        );
        gui.screen = Screen::Shaders;
        assert_eq!(gui.shows_world(), parent == Screen::Pause);
        let controls = buttons(&gui, 320., 240.);
        for (i, a) in controls.iter().enumerate() {
            for b in &controls[i + 1..] {
                assert!(
                    a.rect[0] + a.rect[2] <= b.rect[0]
                        || b.rect[0] + b.rect[2] <= a.rect[0]
                        || a.rect[1] + a.rect[3] <= b.rect[1]
                        || b.rect[1] + b.rect[3] <= a.rect[1]
                );
            }
        }
        gui.settings_back();
        assert_eq!(gui.screen, Screen::VideoSettings);
    }
}

#[test]
fn hmi_screens_match_layout() {
    use super::*;
    use crate::recipe_viewer::TabKind;

    let mut gui = Gui::new(false);
    let size = (854, 480);
    let (scale, (w, h)) = gui_size(size);
    let at = |gui: &Gui, action| {
        buttons(gui, w, h)
            .into_iter()
            .find(|button| button.action == action)
            .map(|button| (button.rect, button.label, button.enabled))
    };
    // Oxide Settings opens HMI's options beside the minimap's.
    gui.screen = Screen::OxideSettings;
    let (rect, label, _) = at(&gui, Action::ItemsSettings).unwrap();
    assert_eq!(
        (rect, label.as_str()),
        ([w / 2. + 5., h / 6. + 10., 150., 20.], "HowManyItems...")
    );
    assert_eq!(
        at(&gui, Action::MinimapSettings).unwrap().0,
        [w / 2. - 155., h / 6. + 10., 150., 20.]
    );
    // GuiOptionsHMI: six GuiSmallButtons in two columns, then Keybinds, the viewer's
    // settings and Done.
    gui.screen = Screen::ItemsOptions;
    let (left, top) = ((w / 2.).floor() - 155., (h / 6.).floor());
    for i in 0..6u8 {
        let (rect, ..) = at(&gui, Action::ItemsToggle(i)).unwrap();
        let (column, row) = (f32::from(i % 2), f32::from(i / 2));
        assert_eq!(rect, [left + column * 160., top + row * 24., 150., 20.]);
    }
    assert_eq!(
        at(&gui, Action::ItemsToggle(0)).unwrap().1,
        "Mode: Recipe Mode"
    );
    gui.items.cheats = true;
    assert_eq!(
        at(&gui, Action::ItemsToggle(0)).unwrap().1,
        "Mode: Cheat Mode"
    );
    assert_eq!(at(&gui, Action::ItemsControls).unwrap().0[1], top + 108.);
    assert_eq!(at(&gui, Action::ItemsTabs).unwrap().0[1], top + 132.);
    assert_eq!(at(&gui, Action::ItemsDone).unwrap().0[1], top + 168.);
    let [x, y, bw, bh] = at(&gui, Action::ItemsToggle(3)).unwrap().0;
    let pointer = [(x + bw / 2.) * scale, (y + bh / 2.) * scale];
    assert_eq!(gui.click(pointer, size), Some(Action::ItemsToggle(3)));
    // GuiControlsHMI: the waiting key shows between arrows.
    gui.screen = Screen::ItemsControls;
    gui.item_binding = Some(4);
    assert_eq!(at(&gui, Action::ItemsRebind(4)).unwrap().1, "> DELETE <");
    assert_eq!(at(&gui, Action::ItemsRebind(3)).unwrap().1, "NONE");
    assert_eq!(
        at(&gui, Action::ItemsRebind(1)).unwrap().0,
        control_rect(1, w, h)
    );
    // GuiTabOrder: an arrow works only on an enabled row, never off the list's ends.
    gui.screen = Screen::ItemsTabs;
    gui.item_tabs = [(TabKind::Crafting, true), (TabKind::Smelting, true)];
    let enabled = |gui: &Gui, i, down| at(gui, Action::ItemsTabMove(i, down)).unwrap().2;
    assert!(!enabled(&gui, 0, false) && enabled(&gui, 0, true));
    assert!(enabled(&gui, 1, false) && !enabled(&gui, 1, true));
    gui.item_tabs[1].1 = false;
    assert!(!enabled(&gui, 1, false));
    let (rect, label, _) = at(&gui, Action::ItemsTabToggle(1)).unwrap();
    assert_eq!(rect, [(w / 2.).floor() - 113., 57., 268., 20.]);
    assert_eq!(label, "HowManyItems - Furnace: Disabled");
    assert_eq!(
        at(&gui, Action::ItemsViewerSize).unwrap().1,
        "Gui Size: Auto"
    );
    // In the world the options draw over it; from the title screen, over dirt.
    gui.items_parent = Screen::Game;
    assert!(gui.shows_world());
    gui.items_parent = Screen::OxideSettings;
    gui.options_parent = Screen::Main;
    assert!(!gui.shows_world());
}

#[test]
fn missing_textures_buttons_fit_and_offer_legacypack() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::MissingTextures;
    // The smallest GUI-scaled window, as the title screen sees it.
    let (w, h) = (320., 240.);
    let bs = buttons(&gui, w, h);
    assert_eq!(bs[0].action, Action::UseLegacyPack);
    assert_eq!(bs[0].label, "Use Legacypack\nby nSpace");
    assert_eq!(
        gui.click([160., 165.], (320, 240)),
        Some(Action::UseLegacyPack)
    );
    for (i, a) in bs.iter().enumerate() {
        assert!(a.rect[1] + a.rect[3] <= h, "{:?} is off screen", a.action);
        for b in bs.iter().skip(i + 1) {
            assert!(
                a.rect[0] + a.rect[2] <= b.rect[0]
                    || b.rect[0] + b.rect[2] <= a.rect[0]
                    || a.rect[1] + a.rect[3] <= b.rect[1]
                    || b.rect[1] + b.rect[3] <= a.rect[1],
                "{:?} overlaps {:?}",
                a.action,
                b.action
            );
        }
    }
}

#[test]
fn a_listed_server_keeps_its_selection_as_others_come_and_go() {
    use super::*;
    let server = |name: &str| crate::servers::Server::new(name, &format!("{name}.net"));
    let size = (320, 240);
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.saved = vec![server("saved")];
    gui.servers.found_for_test(&[server("a"), server("b")]);
    gui.poll_servers(size);
    assert_eq!(gui.servers.len(), 5);
    gui.server_selected = Some(4);
    gui.server_action(Action::ServerDetails(4)).unwrap();
    // It can be joined, and is not the player's to change.
    let enabled = |gui: &Gui, action| {
        let buttons = buttons(gui, 320., 240.);
        buttons.iter().find(|b| b.action == action).unwrap().enabled
    };
    assert!(enabled(&gui, Action::ServerJoin));
    assert!(!enabled(&gui, Action::ServerEdit) && !enabled(&gui, Action::ServerDelete));
    assert!(gui.server_action(Action::ServerEdit).is_err());

    gui.servers
        .found_for_test(&[server("c"), server("d"), server("b")]);
    gui.poll_servers(size);
    assert_eq!(
        (gui.server_selected, gui.server_expanded),
        (Some(5), Some(5))
    );
    // Gone offline: nothing is selected in its place.
    gui.scroll_servers(100, size);
    gui.servers.found_for_test(&[server("c")]);
    gui.poll_servers(size);
    assert_eq!((gui.server_selected, gui.server_expanded), (None, None));
    assert!(gui.server_scroll <= gui.server_max_scroll(240.));
    // A saved one's stays where it is.
    gui.server_selected = Some(2);
    gui.servers.found_for_test(&[]);
    gui.poll_servers(size);
    assert_eq!(gui.server_selected, Some(2));
}

#[test]
fn server_connection_bars_say_how_the_tracker_fares() {
    use super::*;
    let profile = |cached| {
        crate::servers::Status::Profile(std::sync::Arc::new(crate::server_directory::Profile {
            description: "A server".into(),
            version: "Beta 1.7.3".into(),
            online: 1,
            max: 20,
            cached,
            hydra: false,
            icon: None,
            players: vec!["Alice".into()],
        }))
    };
    let mut gui = Gui::new(true);
    gui.screen = Screen::Multiplayer;
    gui.servers.saved = (0..2)
        .map(|i| crate::servers::Server::new(&format!("Saved {i}"), "localhost"))
        .collect();
    gui.servers.statuses = vec![
        profile(false),
        profile(true),
        crate::servers::Status::NotListed,
        crate::servers::Status::Pending,
    ];
    // All five bars for a server the tracker lists, three for its answer from before, none
    // for one it does not list.
    assert_eq!(gui.server_signal(0), (5, false));
    assert_eq!(gui.server_signal(1), (3, false));
    assert_eq!(gui.server_signal(2), (0, false));
    // While it is asked, between one and five; with no answer at all, crossed out.
    let (polling, crossed) = gui.server_signal(3);
    assert!((1..=5).contains(&polling) && !crossed);
    assert_eq!(gui.server_signal(9), (0, true));
    // The bars are ten pixels by eight at the slot's top right: 205 into it. Over them, and
    // four pixels about them, a note says which it is; elsewhere there is none.
    let widths = [6; 256];
    let size = (320, 240);
    let plain = gui.build(size, [1., 1.], &widths, None).vertices.len();
    for row in 0..4 {
        let top = 36. + row as f32 * 36.;
        let over = gui.build(size, [50. + 2. + 208., top + 3.], &widths, None);
        assert!(over.vertices.len() > plain, "slot {row} has no note");
        let near = gui.build(size, [50. + 2. + 202., top - 3.], &widths, None);
        assert!(near.vertices.len() > plain);
    }
    let name = gui.build(size, [120., 40.], &widths, None).vertices.len();
    assert_eq!(name, plain);
    // The title is GuiMultiplayer's, and the list's bands of dirt are GuiSlot's.
    let mesh = gui.build(size, [1., 1.], &widths, None);
    assert!(
        mesh.vertices
            .iter()
            .any(|v| v.mode == 24. && v.tint == [32. / 255.; 3])
    );
}

#[test]
fn oxide_settings_says_when_discord_has_nothing_to_show() {
    use super::*;
    let mut gui = Gui::new(true);
    gui.screen = Screen::OxideSettings;
    let widths = [6; 256];
    let discord = buttons(&gui, 320., 240.)
        .into_iter()
        .find(|button| button.action == Action::Change(Setting::DiscordPresence))
        .unwrap()
        .rect;
    let over = [discord[0] + 2., discord[1] + 2.];
    let quiet = gui.build((320, 240), over, &widths, None).vertices.len();
    // With no Discord application to show a status as, the pointer over Discord Status says
    // so, where the buttons leave no room for it on the screen itself.
    gui.discord_unconfigured = true;
    let said = gui.build((320, 240), over, &widths, None);
    assert!(said.vertices.len() > quiet);
    gui.discord_unconfigured = false;
    let away = gui
        .build((320, 240), [1., 1.], &widths, None)
        .vertices
        .len();
    gui.discord_unconfigured = true;
    assert_eq!(
        gui.build((320, 240), [1., 1.], &widths, None)
            .vertices
            .len(),
        away,
        "nothing is said away from the button"
    );
}

#[test]
fn mods_button_shares_the_texture_packs_row() {
    use super::*;
    let gui = Gui::new(true);
    let controls = buttons(&gui, 320., 240.);
    let rect = |action| controls.iter().find(|b| b.action == action).unwrap().rect;
    // The two halves of the row Texture Packs had to itself, as Options and Quit share theirs.
    assert_eq!(rect(Action::TexturePacks), [60., 156., 98., 20.]);
    assert_eq!(rect(Action::Mods), [162., 156., 98., 20.]);
    assert_eq!(rect(Action::Options), [60., 192., 98., 20.]);
    assert_eq!(rect(Action::Quit), [162., 192., 98., 20.]);
    let mut gui = Gui::new(true);
    assert_eq!(gui.click([170., 160.], (320, 240)), Some(Action::Mods));
    assert_eq!(
        gui.click([150., 160.], (320, 240)),
        Some(Action::TexturePacks)
    );
}

#[test]
fn the_pause_menu_opens_the_mods_in_beta_s_empty_row() {
    use super::*;
    let mut gui = Gui::new(false);
    gui.screen = Screen::Pause;
    let controls = buttons(&gui, 320., 240.);
    let rect = |action| controls.iter().find(|b| b.action == action).unwrap().rect;
    // Between Achievements and Statistics' row and Options and Texture Packs'.
    assert_eq!(rect(Action::Achievements), [60., 92., 98., 20.]);
    assert_eq!(rect(Action::Mods), [60., 116., 200., 20.]);
    assert_eq!(rect(Action::Options), [60., 140., 98., 20.]);
    assert_eq!(gui.click([160., 120.], (320, 240)), Some(Action::Mods));
    // Opened from there, the Mods screen and Get Mods show the world behind and go back to it.
    gui.mods_parent = Screen::Pause;
    for screen in [Screen::Mods, Screen::ModCatalog] {
        gui.screen = screen;
        assert!(gui.shows_world(), "{screen:?}");
    }
    gui.mods_parent = Screen::Main;
    assert!(!gui.shows_world());
}

#[test]
fn get_mods_installs_the_chosen_mod() {
    use super::*;
    use crate::menus::{CatalogRow, CatalogState};
    let row = |name: &str, state| CatalogRow {
        name: name.into(),
        version: "1.0.0".into(),
        description: String::new(),
        detail: String::new(),
        state,
    };
    let mut gui = Gui::new(true);
    gui.screen = Screen::ModCatalog;
    let install = |gui: &Gui| {
        buttons(gui, 320., 240.)
            .into_iter()
            .find(|b| b.action == Action::CatalogInstall)
            .map(|b| (b.label, b.enabled))
            .unwrap()
    };
    // Nothing chosen, nothing to install.
    assert_eq!(install(&gui), ("Install".into(), false));
    gui.catalog = vec![
        row("A", CatalogState::New),
        row("B", CatalogState::Update),
        row("C", CatalogState::Installed),
        row("D", CatalogState::Unusable),
    ];
    for (chosen, expected) in [
        (0, ("Install", true)),
        (1, ("Update", true)),
        (2, ("Reinstall", true)),
        (3, ("Install", false)),
    ] {
        gui.catalog_selected = Some(chosen);
        assert_eq!(
            install(&gui),
            (expected.0.into(), expected.1),
            "row {chosen}"
        );
    }
    // Nothing more is started while a list or a download is under way.
    gui.catalog_selected = Some(0);
    gui.catalog_busy = true;
    assert_eq!(install(&gui), ("Install".into(), false));
    let refresh = buttons(&gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == Action::CatalogRefresh)
        .unwrap();
    assert!(!refresh.enabled);
    assert_eq!(
        gui.click([160., 220.], (320, 240)),
        Some(Action::CatalogBack)
    );
}

#[test]
fn mods_screen_ticks_and_switches() {
    use super::*;
    let row = |id: &str, on: bool, usable: bool| crate::menus::ModRow {
        id: id.into(),
        name: id.to_uppercase(),
        version: "1.0.0".into(),
        on,
        usable,
        failed: !usable,
        ..Default::default()
    };
    let states = |gui: &Gui| -> Vec<(String, bool)> {
        buttons(gui, 320., 240.)
            .iter()
            .map(|b| (b.label.clone(), b.enabled))
            .collect()
    };
    let labelled = |pairs: &[(&str, bool)]| -> Vec<(String, bool)> {
        pairs
            .iter()
            .map(|(label, on)| ((*label).to_owned(), *on))
            .collect()
    };
    let mut gui = Gui::new(true);
    gui.screen = Screen::Mods;
    assert!(!gui.shows_world());
    // With no mods there is nothing to tick or switch, but the folder can be opened.
    assert_eq!(
        states(&gui),
        labelled(&[
            ("Enable", false),
            ("Disable", false),
            ("Select all", false),
            ("Open folder", true),
            ("Get Mods...", true),
            ("Done", true),
        ])
    );
    let controls = buttons(&gui, 320., 240.);
    assert_eq!(controls[0].rect, [6., 188., 100., 20.]);
    assert_eq!(controls[1].rect, [110., 188., 100., 20.]);
    assert_eq!(controls[2].rect, [214., 188., 100., 20.]);
    assert_eq!(controls[3].rect, [6., 212., 100., 20.]);
    assert_eq!(controls[4].rect, [110., 212., 100., 20.]);
    assert_eq!(controls[5].rect, [214., 212., 100., 20.]);
    assert_eq!(
        gui.click([80., 220.], (320, 240)),
        Some(Action::OpenModsFolder)
    );
    assert_eq!(
        gui.click([160., 220.], (320, 240)),
        Some(Action::OpenCatalog)
    );
    assert_eq!(gui.click([240., 220.], (320, 240)), Some(Action::ModsDone));
    assert_eq!(gui.click([20., 195.], (320, 240)), None);

    // More rows than the list shows at once, so it starts from its top.
    gui.mods = vec![
        row("on", true, true),
        row("off", false, true),
        row("broken", false, false),
    ];
    gui.mods
        .extend((0..7).map(|n| row(&format!("more{n}"), true, true)));
    // A click anywhere on a row is a tick for that row, and may be made on several.
    assert_eq!(
        gui.click([100., 40.], (320, 240)),
        Some(Action::CheckMod(0))
    );
    assert_eq!(
        gui.click([200., 76.], (320, 240)),
        Some(Action::CheckMod(1))
    );
    assert_eq!(
        gui.click([100., 112.], (320, 240)),
        Some(Action::CheckMod(2))
    );
    // Nothing ticked: nothing to switch.
    assert_eq!(
        states(&gui)[..3],
        labelled(&[("Enable", false), ("Disable", false), ("Select all", true)])
    );
    // Enable is for ticked mods that are off, Disable for ticked mods that are on.
    gui.mods[0].checked = true;
    assert_eq!(
        states(&gui)[..2],
        labelled(&[("Enable", false), ("Disable", true)])
    );
    assert_eq!(
        gui.click([150., 195.], (320, 240)),
        Some(Action::SwitchMods(false))
    );
    assert_eq!(gui.click([50., 195.], (320, 240)), None);
    gui.mods[1].checked = true;
    assert_eq!(
        states(&gui)[..2],
        labelled(&[("Enable", true), ("Disable", true)])
    );
    assert_eq!(
        gui.click([50., 195.], (320, 240)),
        Some(Action::SwitchMods(true))
    );
    gui.mods[0].checked = false;
    assert_eq!(
        states(&gui)[..2],
        labelled(&[("Enable", true), ("Disable", false)])
    );
    // The third button ticks them all, and clears them once they all are. A mod that cannot
    // run does not count.
    assert_eq!(
        gui.click([260., 195.], (320, 240)),
        Some(Action::CheckAllMods)
    );
    for row in gui.mods.iter_mut().filter(|row| row.usable) {
        row.checked = true;
    }
    assert_eq!(states(&gui)[2], ("Select none".to_owned(), true));
}

/// The Voice Chat screen, from Oxide Settings: every button on a 320 by 240 screen, none over
/// another, and back again by its Done; its players page by six.
#[test]
fn voice_screens_fit_and_lead_back() {
    use super::*;
    use crate::settings::{MIC_MUTE_BINDING, PUSH_TO_TALK_BINDING, Setting};
    let mut gui = Gui::new(true);
    gui.screen = Screen::OxideSettings;
    let oxide = buttons(&gui, 320., 240.);
    let open = oxide
        .iter()
        .find(|button| button.action == Action::VoiceChat)
        .expect("a Voice Chat button");
    assert_eq!(open.rect, [165., 170., 150., 20.], "beside raytraced audio");
    gui.voice.players = (0..14)
        .map(|i| PlayerRow {
            name: format!("Player{i}"),
            talking: i == 3,
        })
        .collect();
    for screen in [Screen::VoiceChat, Screen::VoicePlayers] {
        gui.screen = screen;
        let controls = buttons(&gui, 320., 240.);
        for (index, button) in controls.iter().enumerate() {
            let [x, y, width, height] = button.rect;
            assert!(
                x >= 0. && y >= 0. && x + width <= 320. && y + height <= 240.,
                "{screen:?}: {} at {:?}",
                button.label,
                button.rect
            );
            for other in &controls[index + 1..] {
                let [ox, oy, ow, oh] = other.rect;
                assert!(
                    x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y,
                    "overlapping {screen:?} buttons: {} and {}",
                    button.label,
                    other.label
                );
            }
        }
    }
    gui.screen = Screen::VoiceChat;
    let controls = buttons(&gui, 320., 240.);
    let actions: Vec<_> = controls.iter().map(|button| button.action).collect();
    for setting in Setting::VOICE {
        assert!(actions.contains(&Action::Change(setting)), "{setting:?}");
    }
    for action in [
        Action::Rebind(PUSH_TO_TALK_BINDING),
        Action::Rebind(MIC_MUTE_BINDING),
        Action::VoiceTest,
        Action::VoicePlayers,
        Action::Change(Setting::VoiceMicMute),
    ] {
        assert!(actions.contains(&action), "{action:?}");
    }
    // The devices wait for their list.
    let device = |controls: &[Button]| {
        controls
            .iter()
            .find(|button| button.action == Action::VoiceInputDevice)
            .unwrap()
            .enabled
    };
    assert!(!device(&controls));
    gui.voice.inputs = Some(vec!["USB Mic".into()]);
    gui.voice.outputs = Some(Vec::new());
    assert!(device(&buttons(&gui, 320., 240.)));

    gui.screen = Screen::VoicePlayers;
    let controls = buttons(&gui, 320., 240.);
    let mutes = controls
        .iter()
        .filter(|button| matches!(button.action, Action::VoicePlayerMute(_)))
        .count();
    assert_eq!(mutes, PLAYERS_PER_PAGE);
    let next = controls
        .iter()
        .find(|button| button.action == Action::VoicePlayersPage(true))
        .unwrap();
    assert!(next.enabled, "14 players are three pages");
    gui.voice.page = 2;
    let last = buttons(&gui, 320., 240.);
    assert_eq!(
        last.iter()
            .filter(|button| matches!(button.action, Action::VoicePlayerMute(_)))
            .map(|button| button.action)
            .collect::<Vec<_>>(),
        [Action::VoicePlayerMute(12), Action::VoicePlayerMute(13)]
    );

    gui.settings_back();
    assert_eq!(gui.screen, Screen::VoiceChat);
    gui.settings_back();
    assert_eq!(gui.screen, Screen::OxideSettings);
}

/// The device buttons go round the list, the default first; a device gone is the default again.
#[test]
fn voice_devices_go_round() {
    use super::*;
    let devices = vec!["A".to_owned(), "B".to_owned()];
    assert_eq!(next_device(&devices, ""), "A");
    assert_eq!(next_device(&devices, "A"), "B");
    assert_eq!(next_device(&devices, "B"), "");
    assert_eq!(next_device(&devices, "Unplugged"), "");
    assert_eq!(next_device(&[], ""), "");
}

#[test]
fn mod_keys_have_a_page_of_the_controls_screen() {
    use super::*;
    let mut gui = Gui::new(true);
    let size = (640, 480);
    let (_, (w, h)) = gui_size(size);
    gui.screen = Screen::Controls;
    // With no mods that have keys the screen is as it always was.
    let plain = buttons(&gui, w, h);
    assert!(!plain.iter().any(|b| b.action == Action::ModControls));
    gui.mod_keys = (0..20)
        .map(|n| crate::menus::ModKey {
            owner: format!("mod{}", n / 5),
            id: format!("key{n}"),
            label: format!("Does thing number {n}"),
            from: "A mod with rather a long name".into(),
            key: "NONE".into(),
        })
        .collect();
    let with = buttons(&gui, w, h);
    assert_eq!(with.len(), plain.len() + 1);
    assert!(with.iter().any(|b| b.action == Action::ModControls));
    gui.screen = Screen::ModControls;
    let first = buttons(&gui, w, h);
    assert!(first.iter().any(|b| b.action == Action::RebindMod(0)));
    assert!(
        !first
            .iter()
            .any(|b| b.action == Action::RebindMod(MOD_KEYS_SHOWN))
    );
    assert!(first.iter().all(|b| b.rect[1] + b.rect[3] <= h));
    gui.mod_keys_page = 1;
    gui.pending_mod_key = Some(15);
    let second = buttons(&gui, w, h);
    assert_eq!(
        second
            .iter()
            .find(|b| b.action == Action::RebindMod(15))
            .unwrap()
            .label,
        "> NONE <"
    );
    // Back goes to the Controls screen, not past it.
    gui.settings_back();
    assert_eq!(gui.screen, Screen::Controls);
}

/// Without a name the title screen is out of reach until one is typed; the one typed last time
/// is ready in the field.
#[test]
fn a_name_is_asked_for_before_the_title_screen() {
    let size = (320, 240);
    let mut gui = Gui::new(true);
    gui.open_title();
    assert_eq!(gui.screen, Screen::Main, "a name was given at launch");
    gui.ask_username = true;
    gui.open_title();
    assert_eq!(gui.screen, Screen::Username);
    assert!(gui.screen.accepts_text() && !gui.shows_world());
    let center = |gui: &Gui, action| {
        let (scale, (w, h)) = gui_size(size);
        let button = buttons(gui, w, h).into_iter().find(|b| b.action == action);
        let [x, y, bw, bh] = button.unwrap().rect;
        assert!(
            x >= 0. && y + bh <= h,
            "the buttons fit the smallest screen"
        );
        [(x + bw / 2.) * scale, (y + bh / 2.) * scale]
    };
    // No name, no way on.
    assert_eq!(gui.click(center(&gui, Action::UsernameDone), size), None);
    assert_eq!(gui.finish_username(), None);
    assert_eq!(gui.screen, Screen::Username);
    // Only what a Beta name is made of can be typed or pasted, and sixteen of it.
    gui.text("Leo Hen-n\u{e9}ssy_17!");
    assert_eq!(gui.input, "LeoHennssy_17");
    gui.text("12345678");
    assert_eq!(gui.input, "LeoHennssy_17123");
    assert_eq!(
        gui.click(center(&gui, Action::UsernameDone), size),
        Some(Action::UsernameDone)
    );
    assert_eq!(gui.finish_username().as_deref(), Some("LeoHennssy_17123"));
    assert_eq!(gui.screen, Screen::Main);
    assert!(gui.input.is_empty());
    assert_eq!(gui.options.username, "LeoHennssy_17123");
    gui.open_title();
    assert_eq!(gui.screen, Screen::Main, "it is asked for once");
    // The next launch offers it.
    gui.ask_username = true;
    gui.open_title();
    assert_eq!(gui.input, "LeoHennssy_17123");
}

/// Launched with OpenGL, the game waits for that to be acknowledged: before the title, after a
/// name is asked for, or over a game joined at launch.
#[test]
fn opengl_is_acknowledged_at_launch() {
    let size = (320, 240);
    let click = |gui: &mut Gui, action: Action| {
        let button = (buttons(gui, 320., 240.).into_iter())
            .find(|b| b.action == action)
            .unwrap();
        let [x, y, w, h] = button.rect;
        assert!(y + h <= 240.);
        assert_eq!(gui.click([x + w / 2., y + h / 2.], size), Some(action));
    };
    let mut gui = Gui::new(true);
    gui.warn_of_opengl_launch();
    assert_eq!(gui.screen, Screen::OpenGlWarning);
    assert!(!gui.shows_world());
    click(&mut gui, Action::OpenGlWarningToggle);
    click(&mut gui, Action::OpenGlWarningDone);
    gui.finish_opengl_warning();
    assert_eq!(gui.screen, Screen::Main);
    gui.open_title();
    assert_eq!(gui.screen, Screen::Main, "once a launch is enough");

    let mut gui = Gui::new(true);
    gui.ask_username = true;
    gui.open_title();
    gui.warn_of_opengl_launch();
    assert_eq!(gui.screen, Screen::Username);
    gui.text("Leo");
    gui.finish_username();
    assert_eq!(gui.screen, Screen::OpenGlWarning);
    gui.finish_opengl_warning();
    assert_eq!(gui.screen, Screen::Main);

    let mut gui = Gui::new(false);
    gui.warn_of_opengl_launch();
    assert_eq!(gui.screen, Screen::OpenGlWarning);
    assert!(gui.shows_world());
    gui.finish_opengl_warning();
    assert_eq!(gui.screen, Screen::Game);

    let mut gui = Gui::new(true);
    gui.options.opengl_warning = false;
    gui.warn_of_opengl_launch();
    assert_eq!(gui.screen, Screen::Main, "asked not to be told");
}

/// Every key there is can be bound somewhere, and only in one place: the Controls screen's two
/// pages, the minimap's page and the Voice Chat screen.
#[test]
fn every_key_has_a_place_to_be_bound() {
    use crate::settings::{CONTROLS, MIC_MUTE_BINDING, MINIMAP_BINDINGS, PUSH_TO_TALK_BINDING};
    let mut places: Vec<usize> = CONTROL_ORDER
        .into_iter()
        .chain(MORE_CONTROLS)
        .chain(MINIMAP_BINDINGS)
        .chain([PUSH_TO_TALK_BINDING, MIC_MUTE_BINDING])
        .collect();
    places.sort_unstable();
    assert_eq!(places, (0..CONTROLS.len()).collect::<Vec<_>>());
    let mut gui = Gui::new(true);
    gui.screen = Screen::Controls;
    gui.more_controls = true;
    let shown = buttons(&gui, 320., 240.);
    let label = |action| {
        let button = shown.iter().find(|b| b.action == action);
        button.map(|b| b.label.as_str())
    };
    assert_eq!(
        label(Action::Rebind(crate::settings::SCREENSHOT_BINDING)),
        Some("F2")
    );
    assert_eq!(label(Action::Rebind(35)), Some("9"));
    assert_eq!(
        label(Action::Rebind(crate::settings::ORBIT_BINDING)),
        Some("F6")
    );
    assert_eq!(label(Action::MoreControls), Some("Main Keys"));
    assert!(shown.iter().all(|b| b.rect[1] + b.rect[3] <= 240.));
}

/// The screens for playing with friends in every state they have, each with a name.
fn friends_screens() -> Vec<(&'static str, super::Gui)> {
    use super::*;
    let long = "a long line of another player's words ".repeat(20);
    let gui = |screen, direct| {
        let mut gui = Gui::new(true);
        gui.screen = screen;
        gui.friends.returns = Some(Screen::Pause);
        gui.options.p2p_direct = direct;
        gui
    };
    let hosting = |guests, waiting| Hosting {
        status: long.clone(),
        invite_ready: true,
        shut: (guests == 0).then(|| long.clone()),
        guests: (0..guests)
            .map(|id| GuestRow {
                id: id + 100,
                name: format!("Guest{id}WithALongNameThatGoesOnAndOnAndOn"),
                detail: long.clone(),
            })
            .collect(),
        waiting: (0..waiting).map(|i| format!("Knocker{i}")).collect(),
    };
    let mods = |count| Joining::Mods {
        world: long.clone(),
        mods: (0..count)
            .map(|i| (format!("Mod {i} {long}"), format!("1.0.{i}, 12 KB {long}")))
            .collect(),
    };
    let mut screens = Vec::new();
    for direct in [true, false] {
        screens.push(("warning", gui(Screen::P2pWarning, direct)));
        screens.push(("host form", gui(Screen::HostGame, direct)));
        screens.push(("connection", gui(Screen::FriendsConnection, direct)));
        screens.push(("join form, empty", gui(Screen::JoinFriend, direct)));
        let mut join = gui(Screen::JoinFriend, direct);
        join.friends.invite = format!("OXP1-{}", "Ab9_".repeat(149));
        join.focus(false);
        screens.push(("join form", join));
        let mut relayed = gui(Screen::JoinFriend, direct);
        relayed.friends.invite = "OXP1-abc".into();
        relayed.friends.by = Some("relay.example.org:25571".into());
        screens.push(("join form, relayed", relayed));
        for (guests, waiting) in [(0, 0), (2, 1), (16, 16)] {
            let mut host = gui(Screen::HostGame, direct);
            host.friends.hosting = Some(hosting(guests, waiting));
            screens.push(("hosting", host));
        }
        screens.push(("no progress yet", gui(Screen::JoinProgress, direct)));
        for fraction in [None, Some(0.4), Some(7.), Some(f32::NAN)] {
            let mut progress = gui(Screen::JoinProgress, direct);
            progress.friends.joining = Some(Joining::Progress {
                title: long.clone(),
                detail: long.clone(),
                fraction,
            });
            screens.push(("progress", progress));
        }
        for count in [0, 1, 40] {
            let mut consent = gui(Screen::ModConsent, direct);
            consent.friends.joining = Some(mods(count));
            screens.push(("consent", consent));
        }
    }
    // Each once more with as much gone wrong as there is room for.
    let with_notice = screens.len();
    for i in 0..with_notice {
        let (name, from) = &screens[i];
        let mut gui = gui(from.screen, from.options.p2p_direct);
        gui.friends.hosting = from.friends.hosting.clone();
        gui.friends.joining = from.friends.joining.clone();
        gui.friends.invite = from.friends.invite.clone();
        gui.friends.by = from.friends.by.clone();
        gui.friends.notice = long.clone();
        screens.push((name, gui));
    }
    screens
}

/// Every button and line of the friends' screens is on the smallest screen, and none is over
/// another, whatever the other players' games send.
#[test]
fn friends_screens_fit() {
    use super::*;
    let widths = [6; 256];
    for (name, gui) in friends_screens() {
        for (w, h) in [(320., 240.), (427., 240.), (640., 480.)] {
            let controls = buttons(&gui, w, h);
            assert!(!controls.is_empty(), "{name} has no way out");
            for (index, button) in controls.iter().enumerate() {
                let [x, y, width, height] = button.rect;
                assert!(
                    x >= 0. && y >= 0. && x + width <= w && y + height <= h,
                    "{name}: {} at {:?}",
                    button.label,
                    button.rect
                );
                assert!(button.label.len() as f32 * 6. <= width, "{}", button.label);
                for other in &controls[index + 1..] {
                    let [ox, oy, ow, oh] = other.rect;
                    assert!(
                        x + width <= ox || ox + ow <= x || y + height <= oy || oy + oh <= y,
                        "{name}: {} is over {}",
                        button.label,
                        other.label
                    );
                }
            }
            let mut b = Builder {
                mesh: Mesh::default(),
                scale: 1.,
                glyph_widths: &widths,
            };
            gui.draw_friends(&mut b, w, h);
            assert!(!b.mesh.vertices.is_empty(), "{name} draws nothing");
            // Left, top, right, bottom, and whether it is plain colour and no letter.
            let quads: Vec<[f32; 4]> = b
                .mesh
                .vertices
                .chunks(4)
                .map(|quad| {
                    let edge = |axis: usize, pick: fn(f32, f32) -> f32| {
                        quad.iter().map(|v| v.position[axis]).reduce(pick).unwrap()
                    };
                    [
                        edge(0, f32::min),
                        edge(1, f32::min),
                        edge(0, f32::max),
                        edge(1, f32::max),
                    ]
                })
                .collect();
            let letters: Vec<bool> = b
                .mesh
                .vertices
                .chunks(4)
                .map(|quad| quad[0].mode != 8.)
                .collect();
            for (i, quad) in quads.iter().enumerate() {
                let [left, top, right, bottom] = *quad;
                assert!(
                    left >= 0. && top >= 0. && right <= w && bottom <= h,
                    "{name}: something is drawn off a {w} by {h} screen at {quad:?}"
                );
                for button in &controls {
                    let [x, y, width, height] = button.rect;
                    assert!(
                        right <= x || x + width <= left || bottom <= y || y + height <= top,
                        "{name}: something is drawn at {quad:?}, under {}",
                        button.label
                    );
                }
                for (other, letter) in quads[i + 1..].iter().zip(&letters[i + 1..]) {
                    // A letter's shadow is a pixel down; lines are nine apart.
                    let apart = (other[1] - top).abs();
                    assert!(
                        !letters[i]
                            || !letter
                            || apart <= 1.
                            || apart >= 8.
                            || right <= other[0]
                            || other[2] <= left,
                        "{name}: lines run into each other at {quad:?} and {other:?}"
                    );
                }
            }
            // And the whole screen is built, with its background and buttons.
            gui.build((w as u32, h as u32), [0.; 2], &widths, None);
        }
    }
}

/// The button that does `action`, if the screen has one that can be pressed.
fn friends_button(gui: &super::Gui, action: super::Action) -> Option<bool> {
    super::buttons(gui, 320., 240.)
        .into_iter()
        .find(|b| b.action == action)
        .map(|b| b.enabled)
}

#[test]
fn friends_open_from_the_pause_menu_and_multiplayer() {
    use super::*;
    let open = Action::Friends(FriendsAction::OpenHost);
    let mut gui = Gui::new(false);
    // Neither a server's world nor one played through the server JAR is this client's own.
    gui.pause(false);
    assert_eq!(friends_button(&gui, open), None);
    gui.pause(true);
    let label = |gui: &Gui| {
        let button = buttons(gui, 320., 240.)
            .into_iter()
            .find(|b| b.action == open)
            .unwrap();
        assert_eq!(button.rect, [162., 116., 98., 20.]);
        button.label
    };
    assert_eq!(label(&gui), "Open to Friends");
    gui.friends.hosting = Some(Hosting::default());
    assert_eq!(label(&gui), "Friends: 0 here");
    let guest = |id| GuestRow {
        id,
        name: "Bob".into(),
        detail: String::new(),
    };
    gui.friends.hosting.as_mut().unwrap().guests = vec![guest(2), guest(3)];
    assert_eq!(label(&gui), "Friends: 2 here");
    assert_eq!(gui.click([210., 126.], (320, 240)), Some(open));
    // Leaving stays the menu's last button, and nothing is below it.
    let last = |gui: &Gui| {
        let all = buttons(gui, 320., 240.);
        let lowest = all.iter().max_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
        lowest.unwrap().action
    };
    assert_eq!(last(&gui), Action::Disconnect);
    gui.screen = Screen::Multiplayer;
    let join = Action::Friends(FriendsAction::OpenJoin);
    assert_eq!(friends_button(&gui, join), Some(true));
}

#[test]
fn the_warning_comes_once_before_playing_with_friends() {
    use super::*;
    use winit::keyboard::KeyCode;
    let size = (320, 240);
    for (from, to) in [
        (Screen::Pause, Screen::HostGame),
        (Screen::Multiplayer, Screen::JoinFriend),
    ] {
        let mut gui = Gui::new(true);
        gui.screen = from;
        gui.open_friends(to);
        assert_eq!(gui.screen, Screen::P2pWarning);
        assert_eq!(gui.shows_world(), from == Screen::Pause);
        let accept = Action::Friends(FriendsAction::AcceptWarning);
        let back = Action::Friends(FriendsAction::Back);
        assert_eq!(gui.click([110., 220.], size), Some(accept));
        assert_eq!(gui.click([210., 220.], size), Some(back));
        assert_eq!(gui.friends_key(KeyCode::Escape, size), Some(Some(back)));
        assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(accept)));
        // Not accepted: back, and it comes again.
        gui.close_friends();
        assert_eq!(gui.screen, from);
        assert!(!gui.options.p2p_warned);
        gui.open_friends(to);
        assert_eq!(gui.screen, Screen::P2pWarning);
        gui.accept_friends_warning();
        assert_eq!(gui.screen, to);
        assert!(gui.options.p2p_warned);
        gui.close_friends();
        assert_eq!(gui.screen, from);
        // Read once, it stays away.
        gui.open_friends(to);
        assert_eq!(gui.screen, to);
        gui.close_friends();
        assert_eq!(gui.screen, from);
    }
}

/// A held Enter repeats: it reads the warning away, and must not then open the world.
#[test]
fn enter_held_on_the_warning_opens_nothing_more() {
    use super::*;
    use winit::keyboard::KeyCode;
    let size = (320, 240);
    let mut gui = Gui::new(false);
    gui.pause(true);
    gui.open_friends(Screen::HostGame);
    let accept = Action::Friends(FriendsAction::AcceptWarning);
    let start = Action::Friends(FriendsAction::StartHosting);
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(accept)));
    gui.accept_friends_warning();
    assert_eq!(gui.screen, Screen::HostGame);
    for _ in 0..3 {
        assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    }
    // Let go of and pressed again later.
    gui.friends.entered = Instant::now().checked_sub(std::time::Duration::from_secs(2));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(start)));
}

#[test]
fn friends_boxes_take_what_is_typed_and_pasted() {
    use super::*;
    use winit::keyboard::KeyCode;
    let size = (320, 240);
    let mut gui = Gui::new(true);
    gui.options.p2p_warned = true;
    gui.options.p2p_direct = false;
    gui.options.p2p_relay = "relay.example".into();
    let address = gui.address.clone();
    let start = Action::Friends(FriendsAction::StartHosting);
    let join = Action::Friends(FriendsAction::Join);

    // Hosting itself asks for nothing: the relay has a screen of its own.
    gui.screen = Screen::Pause;
    gui.open_friends(Screen::HostGame);
    assert!(!gui.screen.accepts_text());
    assert_eq!(gui.friends_key(KeyCode::KeyA, size), Some(None));
    let connection = Action::Friends(FriendsAction::OpenConnection);
    assert_eq!(friends_button(&gui, connection), Some(true));
    gui.open_friends(Screen::FriendsConnection);
    assert!(gui.screen.accepts_text());
    assert_eq!(gui.friends.relay, "relay.example", "the one kept");
    assert_eq!(gui.friends_key(KeyCode::KeyA, size), None);
    gui.text(":25571\n");
    assert_eq!(gui.friends.relay, "relay.example:25571");
    let back = Action::Friends(FriendsAction::Back);
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(back)));
    assert_eq!(gui.friends_key(KeyCode::Escape, size), Some(Some(back)));
    assert!(gui.keep_relay());
    assert_eq!(gui.options.p2p_relay, "relay.example:25571");
    assert!(!gui.keep_relay());
    let select = Some(Action::Friends(FriendsAction::Select));
    assert_eq!(gui.click([160., 115.], size), select);
    // Its Done leads to the hosting screen, and that one's Back to the pause menu.
    gui.close_friends();
    assert_eq!(gui.screen, Screen::HostGame);
    assert_eq!(friends_button(&gui, start), Some(true));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(start)));
    // Relay only and no relay: nothing to start with, and it says where to give one.
    gui.open_friends(Screen::FriendsConnection);
    gui.select_all();
    gui.backspace();
    assert!(gui.keep_relay());
    gui.close_friends();
    assert_eq!(friends_button(&gui, start), Some(false));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    assert_eq!(
        gui.friends_privacy(),
        "Relay Only needs a relay address. Set it under Connection."
    );
    gui.options.p2p_direct = true;
    assert_eq!(friends_button(&gui, start), Some(true));
    assert_eq!(
        gui.friends_privacy(),
        "Guests and the meeting server see your IP address."
    );
    gui.options.p2p_relay = "relay.example".into();
    assert_eq!(gui.friends_privacy(), "Guests can see your IP address.");
    gui.options.p2p_relay.clear();
    gui.open_friends(Screen::FriendsConnection);
    gui.text(&"r".repeat(200));
    assert_eq!(gui.friends.relay.len(), 120);
    assert!(gui.friends.invite.is_empty());
    gui.close_friends();
    gui.close_friends();
    assert_eq!(gui.screen, Screen::Pause);

    gui.screen = Screen::Multiplayer;
    gui.open_friends(Screen::JoinFriend);
    assert!(gui.screen.accepts_text());
    assert_eq!(friends_button(&gui, join), Some(false));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    // A new one pasted over an old one, not behind it.
    gui.text("OXP1-old");
    // Pasted out of a message that had wrapped it.
    gui.text("  OXP1-abc\n def ");
    assert_eq!(gui.friends.invite, "OXP1-abcdef");
    assert_eq!(gui.friends.relay.len(), 120, "the other box is left alone");
    assert_eq!(friends_button(&gui, join), Some(true));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(Some(join)));
    assert_eq!(gui.click([160., 65.], size), select);
    // Direct or by a relay is asked only where the invite names a relay, or Relay Only is set.
    let toggle = Action::Friends(FriendsAction::ToggleDirect);
    assert_eq!(friends_button(&gui, toggle), None);
    gui.friends.by = Some("relay.example:25571".into());
    assert_eq!(friends_button(&gui, toggle), Some(true));
    gui.friends.by = None;
    gui.options.p2p_direct = false;
    assert_eq!(friends_button(&gui, toggle), Some(true));
    gui.text(&"x".repeat(700));
    gui.text("END");
    assert_eq!(gui.friends.invite.len(), 600);
    // A long invite shows its end, where the cursor is.
    gui.backspace();
    gui.text("Z");
    let shown = gui.shown_field(&gui.friends.invite, 31, false);
    assert!(shown.len() == 31 && shown.ends_with("xZ"));
    assert_eq!(gui.address, address);
}

#[test]
fn hosting_lists_its_guests_and_scrolls() {
    use super::*;
    use winit::keyboard::KeyCode;
    let size = (320, 240);
    let mut gui = Gui::new(false);
    gui.options.p2p_warned = true;
    gui.pause(true);
    gui.open_friends(Screen::HostGame);
    gui.friends.hosting = Some(Hosting {
        guests: (0..16)
            .map(|id| GuestRow {
                id: id + 100,
                name: format!("Guest{id}"),
                detail: "Direct, 20 ms".into(),
            })
            .collect(),
        ..Default::default()
    });
    let friend = Action::Friends;
    let copy = friend(FriendsAction::CopyInvite);
    assert_eq!(friends_button(&gui, copy), Some(false), "no way in yet");
    gui.friends.hosting.as_mut().unwrap().invite_ready = true;
    assert_eq!(friends_button(&gui, copy), Some(true));
    for action in [FriendsAction::NewInvite, FriendsAction::StopHosting] {
        assert_eq!(friends_button(&gui, friend(action)), Some(true));
    }
    let listed = |gui: &Gui| -> Vec<i32> {
        buttons(gui, 320., 240.)
            .into_iter()
            .filter_map(|b| match b.action {
                Action::Friends(FriendsAction::Kick(id)) => Some(id),
                _ => None,
            })
            .collect()
    };
    assert_eq!(listed(&gui), [100, 101, 102, 103, 104]);
    let ban = friend(FriendsAction::Ban(101));
    assert_eq!(gui.click([270., 115.], size), Some(ban));
    gui.wheel(-1., size);
    assert_eq!(listed(&gui)[0], 101);
    gui.wheel(1., size);
    assert_eq!(gui.friends_key(KeyCode::ArrowDown, size), Some(None));
    assert_eq!(gui.friends_key(KeyCode::PageDown, size), Some(None));
    assert_eq!(listed(&gui)[0], 106);
    gui.wheel(-100., size);
    assert_eq!(listed(&gui), [111, 112, 113, 114, 115]);
    // The bar's thumb taken from its foot up to its top, past the end.
    assert_eq!(gui.click([307., 190.], size), None);
    gui.drag([307., 0.], size);
    assert_eq!(listed(&gui)[0], 100);
    gui.release();
    gui.drag([307., 190.], size);
    assert_eq!(listed(&gui)[0], 100, "let go of");
    // Guests who left do not leave the list scrolled past its end.
    gui.wheel(-100., size);
    gui.friends.hosting.as_mut().unwrap().guests.truncate(2);
    assert_eq!(listed(&gui), [100, 101]);
    // No key types into the relay's box, which is not there now.
    assert_eq!(gui.friends_key(KeyCode::KeyA, size), Some(None));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    assert_eq!(
        gui.friends_key(KeyCode::Escape, size),
        Some(Some(Action::Resume))
    );
    assert_eq!(gui.click([210., 225.], size), Some(Action::Resume));
}

#[test]
fn joining_a_friend_can_be_cancelled_and_mods_need_a_click() {
    use super::*;
    use winit::keyboard::KeyCode;
    let size = (320, 240);
    let friend = Action::Friends;
    let cancel = friend(FriendsAction::CancelJoin);
    let allow = friend(FriendsAction::AllowMods);
    let mut gui = Gui::new(true);
    gui.screen = Screen::JoinProgress;
    assert_eq!(gui.friends_key(KeyCode::Escape, size), Some(Some(cancel)));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    assert_eq!(friends_button(&gui, cancel), Some(true));
    gui.screen = Screen::ModConsent;
    assert_eq!(friends_button(&gui, allow), Some(false), "nothing to allow");
    gui.friends.joining = Some(Joining::Mods {
        world: "World".into(),
        mods: vec![("BuildCraft".into(), "1.0, 90 KB".into()); 30],
    });
    assert_eq!(friends_button(&gui, allow), Some(true));
    assert_eq!(gui.friends_key(KeyCode::Escape, size), Some(Some(cancel)));
    assert_eq!(gui.friends_key(KeyCode::Enter, size), Some(None));
    assert_eq!(gui.friends_key(KeyCode::PageDown, size), Some(None));
    assert_eq!(gui.friends.scroll, 10);
}
