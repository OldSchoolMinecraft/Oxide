//! Where each screen's buttons are and what they do.

use super::*;

/// Adds a button: its rectangle, label, whether it can be pressed, and what it does.
pub(super) type Add<'a> = dyn FnMut([f32; 4], &str, bool, Action) + 'a;

pub(super) fn buttons(gui: &Gui, w: f32, h: f32) -> Vec<Button> {
    let screen = gui.screen;
    let x = w / 2. - 100.;
    let mut b = Vec::new();
    let mut add = |rect, label: &str, enabled, action| {
        b.push(Button {
            rect,
            label: label.to_owned(),
            enabled,
            action,
        })
    };
    #[cfg(debug_assertions)]
    if screen == Screen::Shaders {
        shader_buttons(gui, &mut add, w, h);
        return b;
    }
    if gui.pending_link.is_some() {
        add(
            [w / 2. - 104., h / 2. + 30., 100., 20.],
            "Open website",
            true,
            Action::OpenChatLink,
        );
        add(
            [w / 2. + 4., h / 2. + 30., 100., 20.],
            "Cancel",
            true,
            Action::CancelChatLink,
        );
        return b;
    }
    if let Some((_, settings)) = screen.minimap_settings() {
        minimap_buttons(gui, &mut add, w, h, settings);
        return b;
    }
    match screen {
        Screen::Sign => add(
            [x, h / 4. + 120., 200., 20.],
            "Done",
            true,
            Action::SignDone,
        ),
        Screen::Main => main_menu_buttons(&mut add, w, h),
        Screen::Username => {
            let y = (h / 4.).floor() + 78.;
            add(
                [x, y, 200., 20.],
                "Continue",
                crate::player_appearance::valid_name(&gui.input),
                Action::UsernameDone,
            );
            add([x, y + 24., 200., 20.], "Quit Game", true, Action::Quit);
        }
        Screen::OpenGlWarning => {
            let y = (h / 4.).floor() + 78.;
            // A tick box and its words (`draw_buttons`), all of it to click.
            add(
                [x + 38., y, 124., 20.],
                "Do not show again",
                true,
                Action::OpenGlWarningToggle,
            );
            add(
                [x, y + 24., 200., 20.],
                "Acknowledge",
                true,
                Action::OpenGlWarningDone,
            );
        }
        Screen::Credits => credits_buttons(&mut add, w, h),
        Screen::Multiplayer => server_list_buttons(gui, &mut add, w, h),
        Screen::SaveLogin => save_login_buttons(&mut add, w, h),
        Screen::LoginSettings => login_settings_buttons(gui, &mut add, w, h),
        Screen::DeleteServer => delete_server_buttons(&mut add, w),
        Screen::EditServer => edit_server_buttons(gui, &mut add, w, h),
        Screen::DirectConnect => direct_connect_buttons(gui, &mut add, w, h),
        Screen::Connecting if gui.connect_stage < 2 => add(
            [x, (h / 4.).floor() + 132., 200., 20.],
            "Cancel",
            true,
            Action::Cancel,
        ),
        Screen::Sleep => add([x, h - 40., 200., 20.], "Leave Bed", true, Action::LeaveBed),
        Screen::Death => death_buttons(&mut add, w, h),
        Screen::Respawning => add(
            [x, h / 4. + 96., 200., 20.],
            "Title menu",
            true,
            Action::Main,
        ),
        Screen::Error => add(
            [x, (h / 4.).floor() + 132., 200., 20.],
            "Back to title screen",
            true,
            Action::Main,
        ),
        Screen::MissingTextures => missing_textures_buttons(&mut add, w, h),
        Screen::Pause => pause_buttons(gui, &mut add, w, h),
        Screen::Options
        | Screen::VideoSettings
        | Screen::MultiplayerSettings
        | Screen::OxideSettings
        | Screen::Performance
        | Screen::Detail => settings_buttons(gui, &mut add, w, h),
        Screen::SoundSettings => sound_buttons(gui, &mut add, w, h),
        Screen::RaytracedAudio => raytraced_buttons(gui, &mut add, w, h),
        Screen::Waypoints => waypoints_buttons(gui, &mut add, w, h),
        Screen::VoiceChat => voice_menu::voice_buttons(gui, &mut add, w, h),
        Screen::VoicePlayers => voice_menu::voice_players_buttons(gui, &mut add, w, h),
        Screen::P2pWarning
        | Screen::HostGame
        | Screen::FriendsConnection
        | Screen::JoinFriend
        | Screen::JoinProgress
        | Screen::ModConsent => friends::friends_buttons(gui, &mut add, w, h),
        Screen::AddWaypoint => add_waypoint_buttons(gui, &mut add, w, h),
        Screen::LogoText => {
            add([x, h - 52., 98., 20.], "Save", true, Action::SaveLogoText);
            add(
                [x + 102., h - 52., 98., 20.],
                "Cancel",
                true,
                Action::CancelLogoText,
            );
        }
        Screen::Pets => {
            let layout = crate::pets_menu::Layout::new(w, h);
            let age = Setting::PetAge;
            // Nothing has an age to set while there is no pet.
            add(
                layout.age(),
                &gui.options.label(age),
                gui.options.pet != crate::pet::Pet::None,
                Action::Change(age),
            );
            add(layout.done(), "Done", true, Action::PetsDone);
        }
        Screen::Dogs => add(
            crate::pets_menu::dogs::Layout::new(w, h).done(),
            "Done",
            true,
            Action::DogsDone,
        ),
        Screen::Controls => controls_buttons(gui, &mut add, w, h),
        Screen::ModControls => mod_controls_buttons(gui, &mut add, w, h),
        Screen::ItemsOptions => item_options_buttons(gui, &mut add, w, h),
        Screen::ItemsControls => item_controls_buttons(gui, &mut add, w, h),
        Screen::ItemsTabs => item_tabs_buttons(gui, &mut add, w, h),
        // GuiSelectWorld.initButtons.
        Screen::Singleplayer => world_list_buttons(gui, &mut add, w, h),
        Screen::TexturePacks => texture_packs_buttons(&mut add, w, h),
        Screen::Mods => mods_buttons(gui, &mut add, w, h),
        Screen::ModCatalog => catalog_buttons(gui, &mut add, w, h),
        // GuiLanguage: Done under the list.
        Screen::Language => add(
            [(w / 2.).floor() - 75., h - 38., 150., 20.],
            "Done",
            true,
            Action::LanguageDone,
        ),
        // GuiCreateWorld and GuiRenameWorld: the first button wants a name.
        Screen::CreateWorld | Screen::RenameWorld => world_form_buttons(gui, &mut add, w, h),
        // GuiYesNo's two GuiSmallButtons.
        Screen::DeleteWorld => delete_world_buttons(&mut add, w, h),
        // GuiStats.func_27130_k: a tab with nothing counted can't be opened.
        Screen::Statistics => statistics_buttons(gui, &mut add, w, h),
        Screen::Achievements => {
            add(
                [(w / 2.).floor() + 24., (h / 2.).floor() + 74., 80., 20.],
                "Done",
                true,
                Action::Resume,
            );
        }
        _ => {}
    }
    b
}

fn main_menu_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    let y = h / 4. + 48.;
    add(
        [x, y, 200., 20.],
        "Singleplayer",
        true,
        Action::Singleplayer,
    );
    add(
        [x, y + 24., 200., 20.],
        "Multiplayer",
        true,
        Action::Multiplayer,
    );
    // Mods share Texture Packs' row. The browser build has no mods, so there the row is
    // Texture Packs' alone, as in Beta.
    if cfg!(target_arch = "wasm32") {
        add(
            [x, y + 48., 200., 20.],
            "Texture Packs",
            true,
            Action::TexturePacks,
        );
    } else {
        add(
            [x, y + 48., 98., 20.],
            "Texture Packs",
            true,
            Action::TexturePacks,
        );
        add([x + 102., y + 48., 98., 20.], "Mods", true, Action::Mods);
    }
    add([x, y + 84., 98., 20.], "Options...", true, Action::Options);
    add(
        [x + 102., y + 84., 98., 20.],
        "Quit Game",
        true,
        Action::Quit,
    );
}

fn credits_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2.;
    for (row, (label, url)) in [
        ("Leo Hennessy (LeowFlow)", "https://github.com/LeowFlow"),
        (
            "Alex King (moderatorman)",
            "https://github.com/moderatorman",
        ),
        (
            "AlphaPlace-Official",
            "https://github.com/AlphaPlace-Official",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        add(
            [x - 122., 43. + row as f32 * 29., 244., 25.],
            label,
            true,
            Action::OpenCredit(url),
        );
    }
    // Below the contributors, with the other third-party credits; wider, for its long URL.
    add(
        [x - 145., 132., 290., 25.],
        "Legacypack by nSpace",
        true,
        Action::OpenCredit("https://modrinth.com/resourcepack/legacypack"),
    );
    add(
        [x - 100., h - 40., 200., 20.],
        "Done",
        true,
        Action::CreditsDone,
    );
}

fn server_list_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    for (i, top, _) in gui.server_layout(h) {
        // The slot's box, as GuiSlot selects by it; the arrow that opens its description is
        // between the box and the scroll bar.
        add(
            [
                w / 2. - SERVER_HALF_WIDTH,
                top - 2.,
                SERVER_HALF_WIDTH * 2.,
                SERVER_ROW_HEIGHT,
            ],
            "",
            true,
            Action::ServerSelect(i),
        );
        add(
            [w / 2. + SERVER_HALF_WIDTH + 1., top + 7., 12., 18.],
            "",
            true,
            Action::ServerDetails(i),
        );
        if gui.server_expanded == Some(i) {
            add(
                [
                    w / 2. + SERVER_HALF_WIDTH - 104.,
                    top + gui.server_height(i) - 26.,
                    100.,
                    20.,
                ],
                "Auto Login...",
                true,
                Action::LoginSettings(i),
            );
        }
    }
    // GuiMultiplayer.initGuiControls has Join, Direct Connect and Add in a row 52 from the foot,
    // then Edit, Delete, Refresh and Cancel 28 from it. Here the first row has every way into a
    // game, a friend's too, and Add is with what else is done to the list. The browser cannot
    // join a friend, and keeps the original's rows.
    let friends = !cfg!(target_arch = "wasm32");
    let editable = gui
        .server_selected
        .and_then(|i| gui.servers.saved_index(i))
        .is_some();
    let left = w / 2. - 154.;
    let mut ways = vec![
        (
            "Join Server",
            gui.server_selected.is_some(),
            Action::ServerJoin,
        ),
        ("Direct Connect", true, Action::DirectConnect),
    ];
    let mut list = vec![
        ("Edit", editable, Action::ServerEdit),
        ("Delete", editable, Action::ServerDelete),
        ("Refresh", true, Action::ServerRefresh),
        ("Cancel", true, Action::Main),
    ];
    if friends {
        let join = Action::Friends(FriendsAction::OpenJoin);
        ways.push(("Join a Friend", true, join));
        list.insert(0, ("Add", true, Action::ServerAdd));
    } else {
        ways.push(("Add server", true, Action::ServerAdd));
    }
    for (i, (label, enabled, action)) in ways.into_iter().enumerate() {
        let x = left + i as f32 * 104.;
        add([x, h - 52., 100., 20.], label, enabled, action);
    }
    let (step, width) = if friends { (62., 58.) } else { (78., 74.) };
    for (i, (label, enabled, action)) in list.into_iter().enumerate() {
        let x = left + i as f32 * step;
        // The last one ends where the row above does.
        let width = if action == Action::Main {
            left + 308. - x
        } else {
            width
        };
        add([x, h - 28., width, 20.], label, enabled, action);
    }
}

fn save_login_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    add(
        [x, h / 6. + 128., 98., 20.],
        "Save Password",
        true,
        Action::LoginAccept,
    );
    add(
        [x + 102., h / 6. + 128., 98., 20.],
        "Not Now",
        true,
        Action::LoginDecline,
    );
}

fn login_settings_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    add(
        [x, 122., 200., 20.],
        if gui.login_enabled {
            "Auto Login: ON"
        } else {
            "Auto Login: OFF"
        },
        true,
        Action::LoginToggle,
    );
    add(
        [x, h - 48., 64., 20.],
        "Save",
        gui.login_saved || !gui.input.is_empty(),
        Action::LoginSave,
    );
    add(
        [x + 68., h - 48., 64., 20.],
        "Delete",
        gui.login_saved,
        Action::LoginDelete,
    );
    add(
        [x + 136., h - 48., 64., 20.],
        "Cancel",
        true,
        Action::LoginBack,
    );
}

fn delete_server_buttons(add: &mut Add<'_>, w: f32) {
    let x = w / 2. - 100.;
    add(
        [x, 120., 98., 20.],
        "Delete",
        true,
        Action::ServerDeleteConfirm,
    );
    add(
        [x + 102., 120., 98., 20.],
        "Cancel",
        true,
        Action::ServerBack,
    );
}

fn edit_server_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    let version = gui
        .server_version
        .map_or("Auto", crate::protocol::Version::name);
    add(
        [x, h / 2. + 24., 200., 20.],
        &format!("Version: {version}"),
        true,
        Action::ServerVersion,
    );
    add(
        [x, h / 2. + 48., 98., 20.],
        "Done",
        !gui.server_name.trim().is_empty() && !gui.address.trim().is_empty(),
        Action::ServerSave,
    );
    add(
        [x + 102., h / 2. + 48., 98., 20.],
        "Cancel",
        true,
        Action::ServerBack,
    );
}

fn direct_connect_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    let top = (h / 4.).floor();
    add(
        [x, top + 108., 200., 20.],
        "Connect",
        !gui.address.trim().is_empty(),
        Action::Connect,
    );
    add(
        [x, top + 132., 200., 20.],
        "Cancel",
        true,
        Action::ServerBack,
    );
}

fn death_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    add(
        [x, h / 4. + 72., 200., 20.],
        "Respawn",
        true,
        Action::Respawn,
    );
    add(
        [x, h / 4. + 96., 200., 20.],
        "Title menu",
        true,
        Action::Main,
    );
}

fn pause_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    let y = h / 4. - 16.;
    add(
        [x, y + 24., 200., 20.],
        "Back to game",
        true,
        Action::Resume,
    );
    add(
        [x, y + 48., 98., 20.],
        "Achievements",
        true,
        Action::Achievements,
    );
    add(
        [x + 102., y + 48., 98., 20.],
        "Statistics",
        true,
        Action::Statistics,
    );
    // Beta leaves this row empty; the browser build has no mods.
    if !cfg!(target_arch = "wasm32") {
        // A world of this client's own can be opened to friends, from where later versions
        // have Open to LAN.
        let width = if gui.own_world { 98. } else { 200. };
        add([x, y + 72., width, 20.], "Mods...", true, Action::Mods);
        if gui.own_world {
            add(
                [x + 102., y + 72., 98., 20.],
                &friends::pause_label(gui),
                true,
                Action::Friends(FriendsAction::OpenHost),
            );
        }
    }
    add([x, y + 96., 98., 20.], "Options...", true, Action::Options);
    add(
        [x + 102., y + 96., 98., 20.],
        "Texture Packs...",
        true,
        Action::TexturePacks,
    );
    add(
        [x, y + 120., 200., 20.],
        if gui.own_world {
            "Save and quit to title"
        } else {
            "Disconnect"
        },
        true,
        Action::Disconnect,
    );
}

/// GuiScreenOptionsSounds.initGui (release 1.8.9): the master volume across both columns, the
/// other categories two to a row under it.
fn sound_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    use crate::{settings::Setting, sound_rules::Category};
    let (middle, top) = ((w / 2.).floor(), (h / 6.).floor());
    for (i, category) in Category::ALL.into_iter().enumerate() {
        // The master volume takes both of the first row's cells.
        let cell = if i == 0 { 0 } else { i + 1 };
        let setting = Setting::Volume(category);
        add(
            [
                middle - 155. + (cell % 2) as f32 * 160.,
                top - 12. + (cell / 2) as f32 * 24.,
                if i == 0 { 310. } else { 150. },
                20.,
            ],
            &gui.options.label(setting),
            true,
            Action::Change(setting),
        );
    }
    add(
        [middle - 100., top + 168., 200., 20.],
        "Done",
        true,
        Action::SettingsDone,
    );
}

/// The Raytraced Audio screen: its switch, and the sliders, which do something while it is on.
fn raytraced_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    use crate::settings::Setting;
    let (left, top) = ((w / 2.).floor() - 155., (h / 6.).floor());
    let switch = Setting::RaytracedAudio;
    add(
        [left, top, 310., 20.],
        &gui.options.label(switch),
        true,
        Action::Change(switch),
    );
    for (i, setting) in Setting::RAYTRACED.into_iter().enumerate() {
        add(
            [
                left + (i % 2) as f32 * 160.,
                top + 24. + (i / 2) as f32 * 24.,
                150.,
                20.,
            ],
            &gui.options.label(setting),
            gui.options.raytraced_audio,
            Action::Change(setting),
        );
    }
    add(
        [left + 55., top + 168., 200., 20.],
        "Done",
        true,
        Action::SettingsDone,
    );
}

fn settings_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let screen = gui.screen;
    let x = w / 2. - 100.;
    let settings: &[crate::settings::Setting] = match screen {
        Screen::Options => &crate::settings::Setting::GENERAL,
        Screen::VideoSettings => &crate::settings::Setting::VIDEO,
        Screen::OxideSettings => &crate::settings::Setting::OXIDE,
        Screen::MultiplayerSettings => &crate::settings::Setting::MULTIPLAYER,
        Screen::Detail => &crate::settings::Setting::DETAIL,
        _ => &crate::settings::Setting::PERFORMANCE,
    };
    let top = match screen {
        // Seven rows of buttons each: they start higher than Beta's own screens do.
        Screen::VideoSettings | Screen::OxideSettings => h / 6. - 14.,
        Screen::Performance => performance_grid_top(h),
        _ => h / 6.,
    };
    for (i, setting) in settings.iter().enumerate() {
        // Performance... takes the second slider row's right cell, under
        // Playermodel FOV.
        if screen == Screen::VideoSettings && i == 3 {
            add(
                [w / 2. + 5., top + 24., 150., 20.],
                "Performance...",
                true,
                Action::Performance,
            );
        }
        // Distance & Detail... is beside Render Distance, which is on that screen too.
        if screen == Screen::Performance && i == 1 {
            add(
                [w / 2. + 5., top, 150., 20.],
                "Distance & Detail...",
                true,
                Action::Detail,
            );
        }
        let index = match screen {
            Screen::VideoSettings if i >= 3 => i + 1,
            Screen::Performance if i >= 1 => i + 1,
            // Oxide Settings: Logo beside its editor, the mod menus, F3 Watermark
            // beside Credits, the pets beside Discord, Classic Walk beside the item
            // tooltips, the Creative menu beside the dropped items, and Chat Omega and
            // Invert Front View on the eighth row, under the audio screens.
            Screen::OxideSettings if i >= 7 => i + 7,
            Screen::OxideSettings if i >= 2 => i + 5,
            Screen::OxideSettings if i == 1 => 4,
            _ => i,
        };
        let label = gui.options.label(*setting);
        let column = index % 2;
        let row = (index / 2) as f32;
        let (center, top) = if *setting == Setting::Sensitivity {
            // GuiOptions.initGui: integer division for the slider's origin.
            ((w / 2.).floor(), top.floor())
        } else {
            (w / 2., top)
        };
        add(
            [
                center - 155. + column as f32 * 160.,
                top + row * 24.,
                150.,
                20.,
            ],
            &label,
            // These two are of the land Distant Land draws.
            gui.options.distant_land
                || !matches!(setting, Setting::FullDetail | Setting::LandDetail),
            if *setting == crate::settings::Setting::SmoothLighting {
                Action::ToggleSmoothLighting
            } else {
                Action::Change(*setting)
            },
        );
    }
    if screen == Screen::Performance {
        let setting = crate::settings::Setting::GraphicsQuality;
        add(
            [w / 2. - 155., performance_slider_y(h), 310., 20.],
            &gui.options.label(setting),
            true,
            Action::Change(setting),
        );
    }
    let mut done_y = h - 40.;
    if screen == Screen::Options {
        add(
            [w / 2. - 155., h / 6. + 72., 150., 20.],
            "Video Settings...",
            true,
            Action::VideoSettings,
        );
        add(
            [w / 2. + 5., h / 6. + 72., 150., 20.],
            "Oxide Settings...",
            true,
            Action::OxideSettings,
        );
        add(
            [w / 2. - 155., h / 6. + 96., 150., 20.],
            "Controls...",
            true,
            Action::Controls,
        );
        add(
            [w / 2. + 5., h / 6. + 96., 150., 20.],
            "Multiplayer Settings...",
            true,
            Action::MultiplayerSettings,
        );
        // Release 1.6.4's GuiOptions has it in the same corner.
        add(
            [w / 2. - 155., h / 6. + 120., 150., 20.],
            "Language...",
            true,
            Action::Language,
        );
        add(
            [w / 2. + 5., h / 6. + 120., 150., 20.],
            "Music & Sounds...",
            true,
            Action::SoundSettings,
        );
    } else if screen == Screen::VideoSettings {
        // The row above Done is the renderer notices'; the debug-only button is beside Done.
        let next_row = top + (settings.len() + 1).div_ceil(2) as f32 * 24.;
        done_y = done_y.max(next_row + 24.);
        #[cfg(debug_assertions)]
        add(
            [w / 2. + 104., done_y, 51., 20.],
            "Shaders",
            true,
            Action::Shaders,
        );
    }
    if screen == Screen::OxideSettings {
        add(
            [w / 2. + 5., top, 150., 20.],
            "Edit 3D Logo Text...",
            true,
            Action::EditLogoText,
        );
    }
    if screen == Screen::MultiplayerSettings {
        let setting = crate::settings::Setting::DisableOsmCosmetics;
        add(
            [w / 2. + 5., top + 136., 150., 20.],
            &gui.options.label(setting),
            true,
            Action::Change(setting),
        );
        add(
            [w / 2. - 155., top + 136., 150., 20.],
            if gui.appearance_cache_busy {
                "Clearing Cache..."
            } else {
                "Clear Skin/Cloak Cache"
            },
            !gui.appearance_cache_busy,
            Action::ClearAppearanceCache,
        );
        done_y = h - 22.;
    }
    if screen == Screen::OxideSettings {
        add(
            [w / 2. - 155., top + 24., 150., 20.],
            "Minimap Settings...",
            true,
            Action::MinimapSettings,
        );
        add(
            [w / 2. + 5., top + 24., 150., 20.],
            "HowManyItems...",
            true,
            Action::ItemsSettings,
        );
        add(
            [w / 2. + 5., top + 48., 150., 20.],
            "Credits...",
            true,
            Action::Credits,
        );
        add(
            [w / 2. - 155., top + 72., 150., 20.],
            "Pets...",
            true,
            Action::Pets,
        );
        add(
            [w / 2. - 155., top + 144., 150., 20.],
            "Raytraced Audio...",
            true,
            Action::RaytracedAudio,
        );
        // Beside raytraced audio, which its voices are played through. The browser has no
        // voice chat.
        #[cfg(not(target_arch = "wasm32"))]
        add(
            [w / 2. + 5., top + 144., 150., 20.],
            "Voice Chat...",
            true,
            Action::VoiceChat,
        );
        // Under the eighth row.
        done_y = h - 22.;
    }
    add(
        match screen {
            Screen::Performance => [x, performance_slider_y(h) + 24., 200., 20.],
            Screen::Options => [x, (h / 6.).floor() + 168., 200., 20.],
            _ => [x, done_y, 200., 20.],
        },
        "Done",
        true,
        Action::SettingsDone,
    );
}

fn waypoints_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    for (row, _) in gui
        .waypoint_rows
        .iter()
        .skip(gui.waypoint_page * 5)
        .take(5)
        .enumerate()
    {
        add(
            [w / 2. + 78., 42. + row as f32 * 23., 64., 20.],
            "Delete",
            true,
            Action::DeleteWaypoint(gui.waypoint_page * 5 + row),
        );
    }
    add(
        [x, h - 68., 48., 20.],
        "<",
        gui.waypoint_page > 0,
        Action::WaypointPage(false),
    );
    add(
        [x + 52., h - 68., 96., 20.],
        "Add...",
        true,
        Action::AddWaypoint,
    );
    add(
        [x + 152., h - 68., 48., 20.],
        ">",
        (gui.waypoint_page + 1) * 5 < gui.waypoint_rows.len(),
        Action::WaypointPage(true),
    );
    add([x, h - 40., 200., 20.], "Done", true, Action::SettingsDone);
}

fn add_waypoint_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    add(
        [x, h - 52., 98., 20.],
        "Add",
        !gui.input.trim().is_empty(),
        Action::SaveWaypoint,
    );
    add(
        [x + 102., h - 52., 98., 20.],
        "Cancel",
        true,
        Action::CancelWaypoint,
    );
}

fn controls_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    for (row, &index) in gui.control_page().iter().enumerate() {
        let key = key_name(gui.options.bindings[index]);
        let text = if gui.pending_binding == Some(index) {
            format!("> {key} <")
        } else {
            key
        };
        add(controls_rect(row, w, h), &text, true, Action::Rebind(index));
    }
    // Under the eighth row, where Beta's Done is under the seventh.
    let (x, y) = (
        (w / 2.).floor() - 100.,
        (h / 6.).floor() + 192. - CONTROLS_RAISE,
    );
    let other = if gui.more_controls {
        "Main Keys"
    } else {
        "More Keys"
    };
    if gui.mod_keys.is_empty() {
        add([x, y, 98., 20.], other, true, Action::MoreControls);
        add([x + 102., y, 98., 20.], "Done", true, Action::SettingsDone);
    } else {
        add([x, y, 64., 20.], other, true, Action::MoreControls);
        add(
            [x + 68., y, 64., 20.],
            "Mod Keys...",
            true,
            Action::ModControls,
        );
        add([x + 136., y, 64., 20.], "Done", true, Action::SettingsDone);
    }
}

/// The mods' keys, laid out as the game's own are.
fn mod_controls_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let first = gui.mod_keys_page * MOD_KEYS_SHOWN;
    let shown = gui.mod_keys.iter().enumerate().skip(first);
    for (row, (index, key)) in shown.take(MOD_KEYS_SHOWN).enumerate() {
        let text = if gui.pending_mod_key == Some(index) {
            format!("> {} <", key.key)
        } else {
            key.key.clone()
        };
        add(
            control_rect(row, w, h),
            &text,
            true,
            Action::RebindMod(index),
        );
    }
    let (x, y) = ((w / 2.).floor() - 100., (h / 6.).floor() + 168.);
    if gui.mod_keys.len() > MOD_KEYS_SHOWN {
        let more = first + MOD_KEYS_SHOWN < gui.mod_keys.len();
        add([x, y, 20., 20.], "<", first > 0, Action::ModKeysPage(false));
        add(
            [x + 180., y, 20., 20.],
            ">",
            more,
            Action::ModKeysPage(true),
        );
        add(
            [x + 24., y, 152., 20.],
            "Done",
            true,
            Action::ModControlsDone,
        );
    } else {
        add([x, y, 200., 20.], "Done", true, Action::ModControlsDone);
    }
}

/// GuiOptionsHMI's switch labels, in its order.
pub(super) fn item_option_labels(items: &crate::item_browser::Config) -> [String; 6] {
    let on = |b: bool| if b { "ON" } else { "OFF" };
    [
        format!(
            "Mode: {}",
            if items.cheats {
                "Cheat Mode"
            } else {
                "Recipe Mode"
            }
        ),
        format!("Item IDs: {}", on(items.item_ids)),
        format!("Centred Search Bar: {}", on(items.centred_search)),
        format!("Fast Search: {}", on(items.fast_search)),
        format!("Hide Items Mode: {}", on(items.hide_mode)),
        format!("Flip Scroll Direction: {}", on(items.scroll_inverted)),
    ]
}

/// GuiOptionsHMI.initGui: six GuiSmallButtons, then three below.
fn item_options_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let (left, top) = ((w / 2.).floor() - 155., (h / 6.).floor());
    for (i, label) in item_option_labels(&gui.items).iter().enumerate() {
        let rect = [
            left + (i % 2) as f32 * 160.,
            top + (i / 2) as f32 * 24.,
            150.,
            20.,
        ];
        add(rect, label, true, Action::ItemsToggle(i as u8));
    }
    let x = (w / 2.).floor() - 100.;
    add(
        [x, top + 108., 200., 20.],
        "Keybinds...",
        true,
        Action::ItemsControls,
    );
    add(
        [x, top + 132., 200., 20.],
        "Recipe Viewer Settings...",
        true,
        Action::ItemsTabs,
    );
    add([x, top + 168., 200., 20.], "Done", true, Action::ItemsDone);
}

/// GuiControlsHMI.initGui: 70-wide key buttons, two to a row, as GuiControls has them.
fn item_controls_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    for i in 0..crate::item_browser::KEYS.len() {
        let key = crate::key_names::name(gui.items.keys[i]);
        let label = if gui.item_binding == Some(i) {
            format!("> {key} <")
        } else {
            key.to_owned()
        };
        add(control_rect(i, w, h), &label, true, Action::ItemsRebind(i));
    }
    add(
        [(w / 2.).floor() - 100., (h / 6.).floor() + 168., 200., 20.],
        "Done",
        true,
        Action::ItemsDone,
    );
}

/// GuiTabOrder: each row's up and down arrows and its switch, then the size and Done.
fn item_tabs_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let left = (w / 2.).floor() - 155.;
    let last = gui.item_tabs.len() - 1;
    for (i, (tab, on)) in gui.item_tabs.iter().enumerate() {
        let y = 36. + i as f32 * 21.;
        add(
            [left, y, 20., 20.],
            "",
            *on && i > 0,
            Action::ItemsTabMove(i, false),
        );
        add(
            [left + 21., y, 20., 20.],
            "",
            *on && i < last,
            Action::ItemsTabMove(i, true),
        );
        let label = format!(
            "HowManyItems - {}: {}",
            tab.name(),
            if *on { "Enabled" } else { "Disabled" }
        );
        add(
            [left + 42., y, 268., 20.],
            &label,
            true,
            Action::ItemsTabToggle(i),
        );
    }
    let size = if gui.items.draggable_viewer {
        "Gui Size: Draggable"
    } else {
        "Gui Size: Auto"
    };
    let y = h - 39.;
    add(
        [(w / 2.).floor() - 154., y, 150., 20.],
        size,
        true,
        Action::ItemsViewerSize,
    );
    add(
        [(w / 2.).floor() + 4., y, 150., 20.],
        "Done",
        true,
        Action::ItemsDone,
    );
}

fn world_list_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let (middle, chosen) = ((w / 2.).floor(), gui.selected.is_some());
    add(
        [middle - 154., h - 52., 150., 20.],
        "Play Selected World",
        chosen,
        Action::PlayWorld,
    );
    add(
        [middle - 154., h - 28., 70., 20.],
        "Rename",
        chosen,
        Action::RenameWorld,
    );
    add(
        [middle - 74., h - 28., 70., 20.],
        "Delete",
        chosen,
        Action::DeleteWorld,
    );
    add(
        [middle + 4., h - 52., 150., 20.],
        "Create New World",
        true,
        Action::CreateWorld,
    );
    add(
        [middle + 4., h - 28., 72., 20.],
        if gui.importing_world {
            "Importing..."
        } else {
            "Import..."
        },
        !gui.importing_world,
        Action::ImportWorld,
    );
    add(
        [middle + 82., h - 28., 72., 20.],
        "Cancel",
        true,
        Action::Main,
    );
}

fn texture_packs_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let middle = (w / 2.).floor();
    add(
        [middle - 154., h - 48., 150., 20.],
        "Open texture pack folder",
        true,
        Action::OpenPackFolder,
    );
    add(
        [middle + 4., h - 48., 150., 20.],
        "Done",
        true,
        Action::PackDone,
    );
}

/// The Mods screen: Enable and Disable for the ticked mods and a button that ticks or clears
/// them all, then the mods folder and Done.
fn mods_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let middle = (w / 2.).floor();
    let ticked = || gui.mods.iter().filter(|row| row.usable && row.checked);
    let usable = gui.mods.iter().filter(|row| row.usable).count();
    add(
        [middle - 154., h - 52., 100., 20.],
        "Enable",
        ticked().any(|row| !row.on),
        Action::SwitchMods(true),
    );
    add(
        [middle - 50., h - 52., 100., 20.],
        "Disable",
        ticked().any(|row| row.on),
        Action::SwitchMods(false),
    );
    add(
        [middle + 54., h - 52., 100., 20.],
        if usable > 0 && ticked().count() == usable {
            "Select none"
        } else {
            "Select all"
        },
        usable > 0,
        Action::CheckAllMods,
    );
    add(
        [middle - 154., h - 28., 100., 20.],
        "Open folder",
        true,
        Action::OpenModsFolder,
    );
    add(
        [middle - 50., h - 28., 100., 20.],
        "Get Mods...",
        true,
        Action::OpenCatalog,
    );
    add(
        [middle + 54., h - 28., 100., 20.],
        "Done",
        true,
        Action::ModsDone,
    );
}

/// The Get Mods screen: install the chosen mod (or update it, or put it back as the repository
/// has it), read the list again, and back to the Mods screen.
fn catalog_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    use crate::menus::CatalogState;
    let middle = (w / 2.).floor();
    let chosen = gui.catalog_selected.and_then(|row| gui.catalog.get(row));
    let label = match chosen.map(|row| row.state) {
        Some(CatalogState::Update) => "Update",
        Some(CatalogState::Installed) => "Reinstall",
        _ => "Install",
    };
    add(
        [middle - 154., h - 52., 150., 20.],
        label,
        !gui.catalog_busy && chosen.is_some_and(|row| row.state != CatalogState::Unusable),
        Action::CatalogInstall,
    );
    add(
        [middle + 4., h - 52., 150., 20.],
        "Refresh",
        !gui.catalog_busy,
        Action::CatalogRefresh,
    );
    add(
        [middle - 100., h - 28., 200., 20.],
        "Done",
        true,
        Action::CatalogBack,
    );
}

/// Nothing here leads into the game: only a texture pack (or the download) lets it continue.
fn missing_textures_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let (x, y) = (w / 2. - 100., (h / 4.).floor() + 90.);
    // Taller than the rest: two lines of colored text (`draw_two_line_button`).
    add(
        [x, y, 200., 30.],
        "Use Legacypack\nby nSpace",
        true,
        Action::UseLegacyPack,
    );
    add(
        [x, y + 34., 98., 20.],
        "Open folder",
        true,
        Action::OpenPackFolder,
    );
    add(
        [x + 102., y + 34., 98., 20.],
        "Try again",
        true,
        Action::RetryTextures,
    );
    add([x, y + 58., 200., 20.], "Quit game", true, Action::Quit);
}

fn world_form_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let screen = gui.screen;
    let (left, top) = ((w / 2.).floor() - 100., (h / 4.).floor());
    // Creating a world, release 1.6.4's Game Mode button comes first and the others move down.
    let below = if screen == Screen::CreateWorld {
        add(
            [left, top + 108., 200., 20.],
            if gui.world_creative {
                "Game Mode: Creative"
            } else {
                "Game Mode: Survival"
            },
            true,
            Action::WorldMode,
        );
        add(
            [left, top + 132., 200., 20.],
            "Create New World",
            !gui.world_name.is_empty(),
            Action::CreateConfirm,
        );
        24.
    } else {
        add(
            [left, top + 108., 200., 20.],
            "Rename",
            !gui.world_name.trim().is_empty(),
            Action::RenameConfirm,
        );
        0.
    };
    add(
        [left, top + 132. + below, 200., 20.],
        "Cancel",
        true,
        Action::Singleplayer,
    );
}

fn delete_world_buttons(add: &mut Add<'_>, w: f32, h: f32) {
    let (left, top) = ((w / 2.).floor() - 155., (h / 6.).floor() + 96.);
    add(
        [left, top, 150., 20.],
        "Delete",
        true,
        Action::DeleteConfirm,
    );
    add(
        [left + 160., top, 150., 20.],
        "Cancel",
        true,
        Action::Singleplayer,
    );
}

fn statistics_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let middle = (w / 2.).floor();
    add(
        [middle + 4., h - 28., 150., 20.],
        "Done",
        true,
        Action::Pause,
    );
    add(
        [middle - 154., h - 52., 100., 20.],
        "General",
        true,
        Action::StatsTab(0),
    );
    add(
        [middle - 46., h - 52., 100., 20.],
        "Blocks",
        !gui.stats.blocks.is_empty(),
        Action::StatsTab(1),
    );
    add(
        [middle + 62., h - 52., 100., 20.],
        "Items",
        !gui.stats.items.is_empty(),
        Action::StatsTab(2),
    );
}

#[cfg(debug_assertions)]
fn shader_buttons(gui: &Gui, add: &mut Add<'_>, w: f32, h: f32) {
    let x = w / 2. - 100.;
    let menu = &gui.debug_shaders;
    let busy = menu.busy();
    for (index, entry) in menu
        .entries
        .iter()
        .enumerate()
        .skip(menu.page * crate::debug_shaders::PAGE_ROWS)
        .take(crate::debug_shaders::PAGE_ROWS)
    {
        let row = index % crate::debug_shaders::PAGE_ROWS;
        let label = if entry.name.chars().count() > 42 {
            format!("{}...", entry.name.chars().take(39).collect::<String>())
        } else {
            entry.name.clone()
        };
        add(
            [w / 2. - 150., 88. + row as f32 * 24., 300., 20.],
            &label,
            !busy,
            Action::ShaderSelect(index),
        );
    }
    add([x, h - 76., 98., 20.], "Off", true, Action::ShaderOff);
    add(
        [x + 102., h - 76., 98., 20.],
        "Reload",
        !busy && menu.active.is_some(),
        Action::ShaderReload,
    );
    add(
        [x, h - 52., 46., 20.],
        "<",
        !busy && menu.page > 0,
        Action::ShaderPage(false),
    );
    add(
        [x + 50., h - 52., 100., 20.],
        "Refresh",
        !busy,
        Action::ShaderRefresh,
    );
    add(
        [x + 154., h - 52., 46., 20.],
        ">",
        !busy && (menu.page + 1) * crate::debug_shaders::PAGE_ROWS < menu.entries.len(),
        Action::ShaderPage(true),
    );
    add([x, h - 28., 200., 20.], "Done", true, Action::SettingsDone);
}

fn minimap_buttons(
    gui: &Gui,
    add: &mut Add<'_>,
    w: f32,
    h: f32,
    settings: &[crate::settings::Setting],
) {
    let screen = gui.screen;
    use crate::settings::Setting;
    let hub = screen == Screen::MinimapSettings;
    let row = minimap_row_height(screen);
    let [x, y, width, _] = minimap_panel(w, h, settings, screen);
    let mut y = y + 22.;
    if screen == Screen::MinimapControls {
        for i in crate::settings::MINIMAP_BINDINGS {
            let key = key_name(gui.options.bindings[i]);
            let key = if gui.pending_binding == Some(i) {
                format!("> {key} <")
            } else {
                key
            };
            let label = format!("{}: {key}", crate::settings::CONTROLS[i].0);
            add(
                [x + 10., y, width - 20., row - 1.],
                &label,
                true,
                Action::Rebind(i),
            );
            y += row;
        }
    }
    let radar = gui.minimap_access.is_none_or(|access| access.radar());
    for &setting in settings {
        let height = minimap_setting_row(screen, setting);
        let enabled = match setting {
            Setting::MapCave => gui.minimap_access.is_none_or(|access| access.cave()),
            Setting::MapRadar => radar,
            _ => setting.radar_category().is_none_or(|(flag, _)| {
                gui.minimap_access
                    .is_none_or(|access| access.radar_category(flag))
            }),
        };
        let label = if setting == Setting::MapCave && !enabled {
            "Map layer: Surface only".into()
        } else {
            gui.options.label(setting)
        };
        let left = x + 10.;
        let arrow_width = 18.;
        let control_width = width - 20.;
        let label_width = if setting.is_player_marker() {
            control_width - 2. * (arrow_width + 1.)
        } else {
            control_width
        };
        add(
            [left, y, label_width, height - 1.],
            &label,
            enabled,
            Action::Change(setting),
        );
        if setting.is_player_marker() {
            let previous = left + label_width + 1.;
            add(
                [previous, y, arrow_width, height - 1.],
                "<",
                enabled,
                Action::PreviousPlayerMarker(setting),
            );
            add(
                [previous + arrow_width + 1., y, arrow_width, height - 1.],
                ">",
                enabled,
                Action::Change(setting),
            );
        }
        y += height;
    }
    if hub {
        for (label, action) in MINIMAP_DESTINATIONS {
            add(
                [x + 10., y, width - 20., row - 1.],
                label,
                action != Action::MinimapRadar || radar,
                action,
            );
            y += row;
        }
        let button_width = (width - 24.) / 2.;
        add(
            [x + 10., y + 4., button_width, 15.],
            "Waypoints",
            gui.shows_world(),
            Action::Waypoints,
        );
        add(
            [x + 14. + button_width, y + 4., button_width, 15.],
            "Done",
            true,
            Action::SettingsDone,
        );
    } else {
        add(
            [x + width - 68., y + 4., 58., 15.],
            "Back",
            true,
            Action::SettingsDone,
        );
    }
}
