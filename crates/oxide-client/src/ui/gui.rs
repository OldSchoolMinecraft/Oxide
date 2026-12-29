//! Native client menus, editable fields, controls and paged lists.
use crate::{
    hud::{Builder, fit, gui_size},
    mesh::Mesh,
    settings::Setting,
};
use std::collections::VecDeque;
use web_time::Instant;
/// GuiMultiplayer's list, as release 1.6.4's GuiSlotServer has it: from 32 pixels down to 64
/// from the foot, slots 36 high of which 32 are drawn, in a list 220 wide with its scroll bar
/// 124 right of the middle.
const SERVER_LIST_TOP: f32 = 32.;
const SERVER_LIST_FOOT: f32 = 64.;
const SERVER_ROW_HEIGHT: f32 = 36.;
const SERVER_HALF_WIDTH: f32 = 110.;
const SERVER_BAR_X: f32 = 124.;
/// A server's description, opened under its slot: four lines of it, so that at the smallest
/// size the slot above or below stays in view.
const SERVER_DETAILS_HEIGHT: f32 = 72.;
const SERVER_DETAIL_LINES: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Game,
    Main,
    /// Asks for the player's name, before the title screen, when none was given at launch.
    Username,
    Credits,
    Multiplayer,
    DirectConnect,
    EditServer,
    DeleteServer,
    Connecting,
    Saving,
    Pause,
    Options,
    /// Release 1.8.9's GuiScreenOptionsSounds: a volume for each category of sounds.
    SoundSettings,
    /// Oxide Settings > Raytraced Audio...: its switch, and how strongly its parts play.
    RaytracedAudio,
    VideoSettings,
    MultiplayerSettings,
    #[cfg(debug_assertions)]
    Shaders,
    OxideSettings,
    MinimapSettings,
    MinimapDisplay,
    MinimapSurface,
    MinimapRadar,
    MinimapControls,
    Waypoints,
    AddWaypoint,
    LogoText,
    /// Oxide's Pets screen: the pets to pick from, and the chosen one's name and age
    /// (`pets_menu`).
    Pets,
    /// The Dogs screen, which the Pets screen's Dog square opens: the breeds of the dogs'
    /// pack and their skins (`pets_menu::dogs`).
    Dogs,
    LoginSettings,
    SaveLogin,
    Performance,
    /// Performance > Distance & Detail...: how far the world is drawn, and how finely.
    Detail,
    Controls,
    /// The Controls screen's page of the mods' keys.
    ModControls,
    TexturePacks,
    /// The Lua mods: which are installed, and which are on.
    Mods,
    /// The Mods screen's Get Mods...: the mods in Oxide's repository, to install with a click.
    ModCatalog,
    /// Release 1.6.4's GuiLanguage.
    Language,
    Singleplayer,
    CreateWorld,
    RenameWorld,
    DeleteWorld,
    Statistics,
    Achievements,
    Death,
    Respawning,
    Chat,
    Sleep,
    Sign,
    Error,
    /// The default texture pack is missing and nothing replaced it: the game waits for a pack.
    MissingTextures,
    /// The game was launched with OpenGL: it says what that can do to
    /// performance and waits to be acknowledged.
    OpenGlWarning,
    /// LoadingScreenRenderer while singleplayer builds the terrain after a portal.
    Travelling,
    /// HowManyItems' GuiOptionsHMI, GuiControlsHMI and GuiTabOrder.
    ItemsOptions,
    ItemsControls,
    ItemsTabs,
    /// Oxide's emote editor, over the world: it draws and takes input itself
    /// (`emote_editor`), so this screen has no buttons of its own.
    EmoteEditor,
    /// A Lua mod's screen, over the world: the mod draws it and is given its input
    /// (`app::mods`), so this screen has no buttons of its own.
    Mod,
    /// Oxide Settings > Voice Chat..., and its players (`voice_menu`).
    VoiceChat,
    VoicePlayers,
    /// Playing with friends without a server (`friends`): what it shows of the player, said
    /// once before the first of the others; this player's world opened to friends; an invite
    /// typed or pasted; its joining under way; and the mods the friend's world would run here.
    P2pWarning,
    HostGame,
    /// How friends reach this player's world: straight, or by a relay, and by which.
    FriendsConnection,
    JoinFriend,
    JoinProgress,
    ModConsent,
}
impl Screen {
    fn is_shaders(self) -> bool {
        #[cfg(debug_assertions)]
        {
            self == Self::Shaders
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }

    fn minimap_settings(self) -> Option<(&'static str, &'static [crate::settings::Setting])> {
        use crate::settings::Setting;
        Some(match self {
            Self::MinimapSettings => ("Oxide Minimap", &Setting::MAP[..]),
            Self::MinimapDisplay => ("Minimap Options", &Setting::MAP_DISPLAY[..]),
            Self::MinimapSurface => ("Surface Map Options", &Setting::MAP_SURFACE[..]),
            Self::MinimapRadar => ("Entity Radar Options", &Setting::MAP_RADAR[..]),
            Self::MinimapControls => ("Minimap Controls", &[][..]),
            _ => return None,
        })
    }

    /// Screens whose keyboard events edit a text field, including ordinary typing and paste.
    pub fn accepts_text(self) -> bool {
        matches!(
            self,
            Self::Chat
                | Self::Sleep
                | Self::DirectConnect
                | Self::EditServer
                | Self::CreateWorld
                | Self::RenameWorld
                | Self::LoginSettings
                | Self::LogoText
                | Self::Pets
                | Self::AddWaypoint
                | Self::Username
                | Self::FriendsConnection
                | Self::JoinFriend
        )
    }
}
/// ScreenShotHelper's chat line, ahead of the file name.
pub const SCREENSHOT_SAVED: &str = "Saved screenshot as ";
/// What a screenshot's file name links to in `chat_link_hits`; never a web address.
const SCREENSHOT_LINK: &str = "screenshots:";
/// What a click in chat landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatLink {
    /// A website, now waiting in `pending_link`.
    Web,
    /// A saved screenshot's name: the screenshots folder.
    Screenshots,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    OpenChatLink,
    CancelChatLink,
    Credits,
    CreditsDone,
    OpenCredit(&'static str),
    Multiplayer,
    ServerSelect(usize),
    ServerDetails(usize),
    ServerJoin,
    ServerAdd,
    ServerEdit,
    ServerSave,
    ServerVersion,
    ServerDelete,
    ServerDeleteConfirm,
    ServerRefresh,
    ServerBack,
    DirectConnect,
    Quit,
    Connect,
    Main,
    Resume,
    SignDone,
    Respawn,
    LeaveBed,
    Disconnect,
    Cancel,
    Options,
    /// Release 1.8.9's GuiScreenOptionsSounds: a volume for each category of sounds.
    SoundSettings,
    /// Oxide Settings > Raytraced Audio...: its switch, and how strongly its parts play.
    RaytracedAudio,
    VideoSettings,
    MultiplayerSettings,
    #[cfg(debug_assertions)]
    Shaders,
    #[cfg(debug_assertions)]
    ShaderSelect(usize),
    #[cfg(debug_assertions)]
    ShaderOff,
    #[cfg(debug_assertions)]
    ShaderReload,
    #[cfg(debug_assertions)]
    ShaderRefresh,
    #[cfg(debug_assertions)]
    ShaderPage(bool),
    OxideSettings,
    /// Opens the Voice Chat screen; its device buttons choose the next microphone or output;
    /// the test plays the microphone back; Players... lists who can be muted or turned down.
    VoiceChat,
    VoiceInputDevice,
    VoiceOutputDevice,
    VoiceTest,
    VoicePlayers,
    VoicePlayerMute(usize),
    VoicePlayerVolume(usize, bool),
    VoicePlayersPage(bool),
    MinimapSettings,
    MinimapDisplay,
    MinimapSurface,
    MinimapRadar,
    MinimapControls,
    Waypoints,
    AddWaypoint,
    SaveWaypoint,
    CancelWaypoint,
    DeleteWaypoint(usize),
    WaypointPage(bool),
    /// Takes the name typed on the Username screen.
    UsernameDone,
    /// Whether the OpenGL warning is shown at the next launch too.
    OpenGlWarningToggle,
    OpenGlWarningDone,
    EditLogoText,
    SaveLogoText,
    CancelLogoText,
    /// Opens the Pets screen, and leaves it, keeping the name typed there.
    Pets,
    PetsDone,
    /// Opens the Dogs screen from the Pets screen, and goes back to it.
    Dogs,
    DogsDone,
    PickPet(crate::pet::Pet),
    /// A click on a color under the pet's name: the digit that follows its `&`.
    PetColor(char),
    SettingsDone,
    ClearAppearanceCache,
    LoginSettings(usize),
    LoginSave,
    LoginDelete,
    LoginToggle,
    LoginBack,
    LoginAccept,
    LoginDecline,
    ToggleSmoothLighting,
    Change(crate::settings::Setting),
    PreviousPlayerMarker(crate::settings::Setting),
    SetSlider(Setting, f32),
    Performance,
    Detail,
    Controls,
    Rebind(usize),
    /// The Controls screen's other page of keys, and back.
    MoreControls,
    /// The mods' keys: their page, a key to choose anew, the next or the last of them, and
    /// back to the Controls screen.
    ModControls,
    RebindMod(usize),
    ModKeysPage(bool),
    ModControlsDone,
    TexturePacks,
    PackDone,
    OpenPackFolder,
    /// The Mods screen. A click on a mod ticks its box or clears it; Enable and Disable (the
    /// flag) switch every ticked mod; the last three tick or clear them all, show the folder
    /// mods are put in, and go back to the title.
    Mods,
    CheckMod(usize),
    SwitchMods(bool),
    CheckAllMods,
    OpenModsFolder,
    ModsDone,
    /// The Mods screen's Get Mods...; on its screen, a mod of the list chosen, the chosen one
    /// installed (or updated), the list read again, and back to the Mods screen.
    OpenCatalog,
    CatalogInstall,
    CatalogRefresh,
    CatalogBack,
    /// The missing-textures screen: download the default pack again, then look for added packs.
    RetryTextures,
    /// The missing-textures screen: install the bundled Legacypack and continue with it.
    UseLegacyPack,
    Singleplayer,
    ImportWorld,
    CreateWorld,
    CreateConfirm,
    /// The Create New World screen's Game Mode button: Survival or Creative.
    WorldMode,
    /// Options > Language..., a language of its list, and its Done.
    Language,
    PickLanguage(usize),
    LanguageDone,
    DeleteWorld,
    DeleteConfirm,
    PlayWorld,
    RenameWorld,
    RenameConfirm,
    Select(usize),
    Statistics,
    /// GuiStats' General, Blocks and Items.
    StatsTab(usize),
    /// A column header sorted the list: nothing more to do than click.
    StatsSort,
    Achievements,
    Pause,
    /// HowManyItems' options, from Oxide Settings.
    ItemsSettings,
    /// One of GuiOptionsHMI's six switches.
    ItemsToggle(u8),
    ItemsControls,
    ItemsRebind(usize),
    ItemsTabs,
    /// GuiTabOrder: a tab a row up, or (true) down.
    ItemsTabMove(usize, bool),
    ItemsTabToggle(usize),
    ItemsViewerSize,
    ItemsDone,
    /// The screens for playing with friends (`friends`).
    Friends(FriendsAction),
}
pub struct SignEdit {
    pub pos: glam::IVec3,
    pub lines: [String; 4],
    pub line: usize,
}
pub struct Gui {
    #[cfg(debug_assertions)]
    pub debug_shaders: crate::debug_shaders::Menu,
    pub pending_link: Option<String>,
    /// The pets the Pets screen draws.
    pub pet_showcase: crate::pets_menu::Showcase,
    /// The first line the Dogs screen's list of breeds shows.
    pub dog_scroll: usize,
    /// File names of the screenshots chat has announced: only these lines link to the folder,
    /// so a server's look-alike message stays plain text.
    pub screenshots: Vec<String>,
    chat_link_hits: std::cell::RefCell<Vec<([f32; 4], String)>>,
    chat_max_scroll: std::cell::Cell<usize>,
    splash: String,
    opened: Instant,
    pub sign: Option<SignEdit>,
    pub screen: Screen,
    pub address: String,
    pub servers: crate::servers::Browser,
    pub server_name: String,
    pub server_edit: Option<usize>,
    /// The version being edited, then the one the next join speaks.
    pub server_version: Option<crate::protocol::Version>,
    pub server_selected: Option<usize>,
    pub server_scroll: usize,
    server_expanded: Option<usize>,
    server_detail_scroll: usize,
    server_scroll_grab: Option<f32>,
    player_list_row: Option<usize>,
    player_list_scroll: usize,
    server_last_click: Option<(usize, Instant)>,
    pub input: String,
    pub error: String,
    pub connect_stage: u8,
    /// The travel screen's title and percentage.
    pub travel: (&'static str, u8),
    pub connect_failed: bool,
    pub name_focus: bool,
    pub scroll: usize,
    pub options_parent: Screen,
    pub minimap_parent: Screen,
    pub minimap_access: Option<crate::minimap::Access>,
    pub waypoint_parent: Screen,
    pub waypoint_location: Option<([i32; 3], i8)>,
    pub waypoint_rows: Vec<String>,
    /// What the voice screens show (`voice_menu`).
    pub voice: VoicePanel,
    /// What the screens for playing with friends show (`friends`).
    pub friends: Friends,
    pub waypoint_page: usize,
    pub pack_parent: Screen,
    /// The screen the Mods screen goes back to: the title screen or the pause menu.
    pub mods_parent: Screen,
    /// HowManyItems' config, and the screen its options go back to.
    pub items: crate::item_browser::Config,
    pub items_parent: Screen,
    /// GuiTabOrder's rows, applied when it closes.
    pub item_tabs: [(crate::recipe_viewer::TabKind, bool); 2],
    pub item_binding: Option<usize>,
    /// GuiOptionsHMI's tooltip: where the pointer last moved more than 5, and when.
    item_still: std::cell::Cell<([i32; 2], Instant)>,
    pub options: crate::settings::Settings,
    pub startup_graphics_backend: crate::settings::GraphicsBackend,
    pub startup_integrated_gpu: bool,
    pub active_mesh_threads: Option<u8>,
    pub graphics_backend_override: Option<crate::settings::GraphicsBackend>,
    /// Whether the game is drawn with OpenGL now, chosen or as all that Auto could open.
    pub opengl_active: bool,
    pub packs: Vec<crate::assets::TexturePack>,
    pub selected: Option<usize>,
    pub pending_binding: Option<usize>,
    /// The Controls screen shows its second page, `MORE_CONTROLS`.
    pub more_controls: bool,
    pub world_name: String,
    pub world_seed: String,
    /// The new world starts in Creative mode (release 1.6.4's GuiCreateWorld).
    pub world_creative: bool,
    /// The Language screen's list, and what it says under it while a language is fetched.
    pub languages: Vec<crate::lang::Language>,
    pub language_notice: String,
    /// GuiSelectWorld's list and its scrolling.
    pub importing_world: bool,
    pub world_rows: Vec<crate::menus::WorldRow>,
    pub list: crate::menus::Slots,
    pub stats: crate::menus::Stats,
    pub map: crate::menus::Map,
    /// The world behind the pause menu is this client's own, not a server's.
    pub own_world: bool,
    pub settings_error: String,
    /// The Mods screen's rows, and the line under them when something needs saying.
    pub mods: Vec<crate::menus::ModRow>,
    pub mods_notice: String,
    /// The Get Mods screen: the repository's mods, the one chosen, what it says under them
    /// (true for a failure), and whether a list or an install is under way.
    pub catalog: Vec<crate::menus::CatalogRow>,
    pub catalog_selected: Option<usize>,
    pub catalog_notice: (String, bool),
    pub catalog_busy: bool,
    /// The mods' keys, the page of them shown, and the one waiting for a key.
    pub mod_keys: Vec<crate::menus::ModKey>,
    pub mod_keys_page: usize,
    pub pending_mod_key: Option<usize>,
    /// Discord Status is on but this build has no Discord application to show it as
    /// (`discord::Presence::needs_application`): Oxide Settings says so.
    pub discord_unconfigured: bool,
    /// The player is on a server that has not given them `oxide.pets`, so there is no pet with
    /// them there: the Pets screen says so.
    pub pet_unpermitted: bool,
    /// Why the default textures are missing, for the missing-textures screen.
    pub textures_problem: String,
    /// The player has yet to say what they are called (`Screen::Username`).
    pub ask_username: bool,
    /// The player has yet to acknowledge that the game runs with OpenGL (`Screen::OpenGlWarning`).
    ask_opengl: bool,
    /// That screen is over the game, not before the title: a server was joined at launch.
    opengl_over_game: bool,
    /// The server given at launch is joined once the warning is acknowledged.
    pub connect_after_warning: bool,
    pub login_server: String,
    pub login_username: String,
    pub login_saved: bool,
    pub login_enabled: bool,
    pub login_notice: String,
    pub login_return: Screen,
    pub appearance_cache_busy: bool,
    pub appearance_cache_notice: String,
    active_slider: Option<(Setting, [f32; 4])>,
    history: Vec<String>,
    history_index: usize,
    /// The name Tab last put in the chat line, so that Tab again puts the next.
    name_completion: Option<NameCompletion>,
    edit_cursor: usize,
    selection: Option<usize>,
}
impl Gui {
    /// Whether Video Settings warns of what OpenGL does to performance: it is in use, or chosen for next time.
    fn warns_of_opengl(&self) -> bool {
        self.opengl_active
            || self.options.graphics_backend == crate::settings::GraphicsBackend::OpenGl
    }

    fn performance_notices(&self) -> [Option<&'static str>; 2] {
        [
            (self.options.prefer_integrated_gpu != self.startup_integrated_gpu)
                .then_some("GPU: restart required"),
            self.active_mesh_threads
                .is_some_and(|threads| threads != self.options.mesh_threads)
                .then_some("Threads: rejoin required"),
        ]
    }

    pub fn reset_sign_blink(&mut self) {
        self.opened = Instant::now();
    }
    pub fn shows_world(&self) -> bool {
        match self.screen {
            Screen::Game
            | Screen::Waypoints
            | Screen::AddWaypoint
            | Screen::SaveLogin
            | Screen::Pause
            | Screen::Sign
            | Screen::Chat
            | Screen::Sleep
            | Screen::Statistics
            | Screen::Achievements
            | Screen::Death
            | Screen::Respawning
            | Screen::EmoteEditor
            | Screen::HostGame
            | Screen::FriendsConnection
            | Screen::Mod => true,
            Screen::P2pWarning => self.friends.returns == Some(Screen::Pause),
            Screen::OpenGlWarning => self.opengl_over_game,
            screen if screen.minimap_settings().is_some() => {
                self.minimap_parent == Screen::Game || self.options_parent != Screen::Main
            }
            screen if screen.is_shaders() => self.options_parent != Screen::Main,
            Screen::ItemsOptions | Screen::ItemsControls | Screen::ItemsTabs => {
                self.items_parent == Screen::Game || self.options_parent != Screen::Main
            }
            Screen::Mods | Screen::ModCatalog => self.mods_parent != Screen::Main,
            Screen::TexturePacks => {
                self.pack_parent != Screen::Main
                    && (self.pack_parent != Screen::Options || self.options_parent != Screen::Main)
            }
            Screen::Options
            | Screen::SoundSettings
            | Screen::RaytracedAudio
            | Screen::VideoSettings
            | Screen::MultiplayerSettings
            | Screen::OxideSettings
            | Screen::Credits
            | Screen::LogoText
            | Screen::Pets
            | Screen::Dogs
            | Screen::Performance
            | Screen::Detail
            | Screen::Language
            | Screen::VoiceChat
            | Screen::VoicePlayers
            | Screen::ModControls
            | Screen::Controls => self.options_parent != Screen::Main,
            _ => false,
        }
    }
    pub fn open_texture_packs(&mut self) {
        self.pack_parent = self.screen;
        self.screen = Screen::TexturePacks;
    }
    pub fn close_texture_packs(&mut self) {
        self.screen = self.pack_parent;
    }
    pub fn open_options(&mut self) {
        self.options_parent = self.screen;
        self.screen = Screen::Options;
    }
    pub fn settings_back(&mut self) {
        if self.screen.is_shaders() {
            self.screen = Screen::VideoSettings;
            return;
        }
        match self.screen {
            Screen::VoiceChat | Screen::RaytracedAudio => {
                self.screen = Screen::OxideSettings;
                return;
            }
            Screen::VoicePlayers => {
                self.screen = Screen::VoiceChat;
                return;
            }
            Screen::Detail => {
                self.screen = Screen::Performance;
                return;
            }
            Screen::ModControls => {
                self.screen = Screen::Controls;
                return;
            }
            _ => {}
        }
        self.screen = if matches!(
            self.screen,
            Screen::SoundSettings
                | Screen::VideoSettings
                | Screen::MultiplayerSettings
                | Screen::OxideSettings
                | Screen::Performance
                | Screen::Controls
        ) {
            Screen::Options
        } else {
            self.options_parent
        };
    }
    /// The title screen, or first the Username screen while there is no name to play under (the
    /// name typed there last time is ready in its field), then any warning of OpenGL.
    pub fn open_title(&mut self) {
        if self.ask_username {
            self.screen = Screen::Username;
            self.input = self.options.username.clone();
            self.focus(false);
        } else if self.ask_opengl {
            self.opengl_over_game = false;
            self.screen = Screen::OpenGlWarning;
        } else {
            self.screen = Screen::Main;
        }
    }
    /// The game was launched with OpenGL: warns of it now, over the title or the game, or once
    /// the screens before the title are done with. Nothing if the player asked not to be told.
    pub fn warn_of_opengl_launch(&mut self) {
        if !self.options.opengl_warning {
            return;
        }
        self.ask_opengl = true;
        match self.screen {
            Screen::Main => self.open_title(),
            Screen::Game => {
                self.opengl_over_game = true;
                self.screen = Screen::OpenGlWarning;
            }
            _ => {}
        }
    }
    /// The warning was acknowledged: on to the title, or back to the game.
    pub fn finish_opengl_warning(&mut self) {
        self.ask_opengl = false;
        if self.opengl_over_game {
            self.screen = Screen::Game;
        } else {
            self.open_title();
        }
    }
    /// Takes the name typed on the Username screen and goes on to the title screen; None, and
    /// nothing happens, while it is no name a server would have.
    pub fn finish_username(&mut self) -> Option<String> {
        if !crate::player_appearance::valid_name(&self.input) {
            return None;
        }
        let name = std::mem::take(&mut self.input);
        self.options.username = name.clone();
        self.ask_username = false;
        self.open_title();
        self.focus(false);
        Some(name)
    }
    pub fn edit_logo_text(&mut self) {
        self.screen = Screen::LogoText;
        self.input = self.options.classic_logo_text.clone();
        self.focus(false);
    }
    /// Opens the Pets screen, with the pet's name for typing as it was typed: its color
    /// codes too.
    pub fn open_pets(&mut self) {
        self.screen = Screen::Pets;
        self.input = self.options.pet_name.clone();
        self.pet_showcase.reset();
        self.focus(false);
    }
    /// Opens the Dogs screen over the Pets screen, whose typed name waits there. With no
    /// dog chosen yet the first of the first breed is, and the list shows the chosen dog's
    /// breed. Without the dogs' pack there is no such screen to open.
    pub fn open_dogs(&mut self, size: (u32, u32)) {
        let breeds = crate::pet::dog::breeds();
        let Some(first) = breeds.first().and_then(|breed| breed.skins.first()) else {
            return;
        };
        let breed = crate::pets_menu::dogs::breed_of(&breeds, self.options.pet);
        if breed.is_none() {
            self.options.pet = crate::pet::Pet::Dog(*first);
        }
        let (_, (w, h)) = gui_size(size);
        let layout = crate::pets_menu::dogs::Layout::new(w, h);
        self.dog_scroll = layout.showing(self.dog_scroll, breed.unwrap_or(0), breeds.len());
        self.screen = Screen::Dogs;
    }
    /// Goes through the Dogs screen's list: `lines` further on, or back when negative.
    pub fn scroll_dogs(&mut self, lines: i32, size: (u32, u32)) {
        let (_, (w, h)) = gui_size(size);
        let most = crate::pets_menu::dogs::Layout::new(w, h).most(crate::pet::dog::breeds().len());
        let scroll = self.dog_scroll.min(most) as i32 + lines;
        self.dog_scroll = scroll.clamp(0, most as i32) as usize;
    }
    /// Leaves the Pets screen for Oxide Settings, keeping the name typed there. The pet and
    /// its age were set as they were chosen.
    pub fn close_pets(&mut self) {
        self.options.pet_name = crate::pet::clean_name(&self.input);
        self.input.clear();
        self.screen = Screen::OxideSettings;
        self.focus(false);
    }
    pub fn finish_logo_text(&mut self, save: bool) {
        if save {
            self.options.classic_logo_text = crate::settings::logo_text(&self.input);
        }
        self.input.clear();
        self.screen = Screen::OxideSettings;
        self.focus(false);
    }
    pub fn new(main: bool) -> Self {
        Self {
            #[cfg(debug_assertions)]
            debug_shaders: Default::default(),
            pending_link: None,
            pet_showcase: Default::default(),
            dog_scroll: 0,
            screenshots: Vec::new(),
            chat_link_hits: Default::default(),
            chat_max_scroll: Default::default(),
            splash: menu_splash(),
            opened: Instant::now(),
            sign: None,
            screen: if main { Screen::Main } else { Screen::Game },
            address: "127.0.0.1:25565".into(),
            servers: crate::servers::Browser::default(),
            server_name: String::new(),
            server_edit: None,
            server_version: None,
            server_selected: None,
            server_last_click: None,
            server_scroll: 0,
            server_expanded: None,
            server_detail_scroll: 0,
            server_scroll_grab: None,
            player_list_row: None,
            player_list_scroll: 0,
            input: String::new(),
            error: String::new(),
            connect_stage: 0,
            travel: ("", 0),
            connect_failed: false,
            name_focus: false,
            scroll: 0,
            options_parent: Screen::Main,
            minimap_parent: Screen::Main,
            minimap_access: None,
            waypoint_parent: Screen::Game,
            waypoint_location: None,
            waypoint_rows: Vec::new(),
            voice: VoicePanel::default(),
            friends: Friends::default(),
            waypoint_page: 0,
            pack_parent: Screen::Main,
            mods_parent: Screen::Main,
            items: Default::default(),
            items_parent: Screen::Game,
            item_tabs: crate::item_browser::Config::default().tab_rows(),
            item_binding: None,
            item_still: std::cell::Cell::new(([0; 2], Instant::now())),
            options: crate::settings::Settings::default(),
            startup_graphics_backend: Default::default(),
            opengl_active: false,
            startup_integrated_gpu: false,
            active_mesh_threads: None,
            graphics_backend_override: None,
            packs: Vec::new(),
            selected: None,
            pending_binding: None,
            more_controls: false,
            world_name: "New World".into(),
            world_seed: String::new(),
            world_creative: false,
            languages: Vec::new(),
            language_notice: String::new(),
            importing_world: false,
            world_rows: Vec::new(),
            list: Default::default(),
            stats: Default::default(),
            map: crate::menus::Map::new([false; 16]),
            own_world: false,
            settings_error: String::new(),
            mods: Vec::new(),
            mods_notice: String::new(),
            catalog: Vec::new(),
            catalog_selected: None,
            catalog_notice: (String::new(), false),
            catalog_busy: false,
            mod_keys: Vec::new(),
            mod_keys_page: 0,
            pending_mod_key: None,
            discord_unconfigured: false,
            pet_unpermitted: false,
            textures_problem: String::new(),
            login_server: String::new(),
            ask_username: false,
            ask_opengl: false,
            opengl_over_game: false,
            connect_after_warning: false,
            login_username: String::new(),
            login_saved: false,
            login_enabled: false,
            login_notice: String::new(),
            login_return: Screen::Game,
            appearance_cache_busy: false,
            appearance_cache_notice: String::new(),
            active_slider: None,
            history: Vec::new(),
            history_index: 0,
            name_completion: None,
            edit_cursor: 0,
            selection: None,
        }
    }
}
fn draw_minimap_button(b: &mut Builder<'_>, button: &Button, mouse: [f32; 2]) {
    let [x, y, w, h] = button.rect;
    let (background, color) = if !button.enabled {
        ([0.08, 0.13, 0.15], [0.56, 0.63, 0.65])
    } else if inside(mouse, button.rect) {
        ([0.16, 0.34, 0.36], [0.92, 1., 1.])
    } else {
        ([0.09, 0.19, 0.22], [0.81, 0.91, 0.92])
    };
    b.solid(button.rect, background);
    let text_y = (y + (h - 8.) / 2.).floor();
    if let Some((label, value)) = button.label.split_once(": ") {
        let value_width = b.width(value);
        let label = fit(label, b, w - value_width - 22.);
        b.text(&label, x + 7., text_y, color);
        b.text(value, x + w - value_width - 7., text_y, color);
    } else if matches!(button.label.as_str(), "<" | ">") {
        b.center(&button.label, x + w / 2., text_y, color);
    } else {
        let label = fit(&button.label, b, w - 14.);
        b.center(&label, x + w / 2., text_y, color);
    }
}

fn draw_button(
    b: &mut Builder<'_>,
    button: &Button,
    mouse: [f32; 2],
    slider: Option<f32>,
    expanded_server: Option<usize>,
) {
    let hover = button.enabled && inside(mouse, button.rect);
    let [x, y, bw, bh] = button.rect;
    let sy = if !button.enabled || slider.is_some() {
        46.
    } else if hover {
        86.
    } else {
        66.
    };
    b.sprite([x, y, bw / 2., bh], [0., sy, bw / 2., 20.], 4.);
    b.sprite(
        [x + bw / 2., y, bw / 2., bh],
        [200. - bw / 2., sy, bw / 2., 20.],
        4.,
    );
    if let Some(value) = slider {
        let offset = value * (bw - 8.);
        // GuiSlider.mouseDragged: truncate the thumb's offset to a GUI pixel.
        let knob = x + if button.action == Action::Change(Setting::Sensitivity) {
            offset.trunc()
        } else {
            offset
        };
        b.sprite([knob, y, 4., bh], [0., 66., 4., 20.], 4.);
        b.sprite([knob + 4., y, 4., bh], [196., 66., 4., 20.], 4.);
    }
    if let Action::ServerDetails(index) = button.action {
        let expanded = expanded_server == Some(index);
        let color = if hover {
            [1., 1., 160. / 255.]
        } else {
            [224. / 255.; 3]
        };
        for dx in -3i32..=3 {
            let dy = 2. - dx.abs() as f32;
            let rect = [
                x + bw / 2. - 0.5 + dx as f32,
                y + bh / 2. - 1. + if expanded { -dy } else { dy },
                1.,
                2.,
            ];
            b.solid([rect[0] + 1., rect[1] + 1., rect[2], rect[3]], [0.2; 3]);
            b.solid(rect, color);
        }
        return;
    }
    // Gui.drawCenteredString: integer division of the text width before subtraction.
    b.text(
        &button.label,
        x + (bw / 2.).floor() - (b.width(&button.label) / 2.).floor(),
        y + 6.,
        if !button.enabled {
            [160. / 255.; 3]
        } else if hover {
            [1., 1., 160. / 255.]
        } else {
            [224. / 255.; 3]
        },
    );
}

/// A button taller than the 20-pixel sprite, with one colored line of label per `\n`. The
/// sprite's top and bottom bevels keep their size; only its interior is stretched.
fn draw_two_line_button(b: &mut Builder<'_>, button: &Button, mouse: [f32; 2]) {
    let hover = button.enabled && inside(mouse, button.rect);
    let [x, y, bw, bh] = button.rect;
    let sy = if !button.enabled {
        46.
    } else if hover {
        86.
    } else {
        66.
    };
    for (dy, dh, v, vh) in [
        (0., 3., 0., 3.),
        (3., bh - 6., 3., 14.),
        (bh - 3., 3., 17., 3.),
    ] {
        b.sprite([x, y + dy, bw / 2., dh], [0., sy + v, bw / 2., vh], 4.);
        b.sprite(
            [x + bw / 2., y + dy, bw / 2., dh],
            [200. - bw / 2., sy + v, bw / 2., vh],
            4.,
        );
    }
    // Gold and aqua, as formatting codes §6 and §b; yellow and white under the mouse.
    let colors = if !button.enabled {
        [[160. / 255.; 3]; 2]
    } else if hover {
        [[1., 1., 85. / 255.], [1.; 3]]
    } else {
        [[1., 170. / 255., 0.], [85. / 255., 1., 1.]]
    };
    let lines: Vec<_> = button.label.split('\n').collect();
    let mut text_y = (y + (bh - lines.len() as f32 * 10. + 2.) / 2.).floor();
    for (i, line) in lines.iter().enumerate() {
        b.center(line, x + bw / 2., text_y, colors[i.min(1)]);
        text_y += 10.;
    }
}

fn chat_alpha(age: f32, open: bool) -> u8 {
    if open {
        255
    } else {
        let ticks = (age * 20.).floor() as u32;
        let fade = ((1. - f64::from(ticks) / 200.) * 10.).clamp(0., 1.);
        (255. * fade * fade) as u8
    }
}
fn menu_splash() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    let text = include_str!("../../../../assets/title-splashes.txt").to_owned();
    // The web build embeds no game text; the splashes come from the player's jar.
    #[cfg(target_arch = "wasm32")]
    let text = crate::assets::jar_splashes();
    let seed = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as i64;
    choose_splash(
        &text,
        local_month_day(),
        &mut crate::biome::JavaRandom::new(seed),
    )
}
fn holiday_splash(date: Option<(u16, u16)>) -> Option<&'static str> {
    match date {
        Some((11, 9)) => Some("Happy birthday, ez!"),
        Some((6, 1)) => Some("Happy birthday, Notch!"),
        Some((12, 6)) => Some("Happy birthday, moderator_man!"),
        Some((12, 9)) => Some("Happy birthday, LeowFlow!"),
        Some((12, 24)) => Some("Merry X-mas!"),
        Some((1, 1)) => Some("Happy new year!"),
        _ => None,
    }
}
fn choose_splash(
    text: &str,
    date: Option<(u16, u16)>,
    random: &mut crate::biome::JavaRandom,
) -> String {
    if let Some(holiday) = holiday_splash(date) {
        return holiday.into();
    }
    if random.int(2) == 0 {
        return "Now in Rust!".into();
    }
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !matches!(
                    *s,
                    "Now in Rust!"
                        | "Merry X-mas!"
                        | "Happy new year!"
                        | "Happy birthday, ez!"
                        | "Happy birthday, Notch!"
                )
        })
        .collect();
    if lines.is_empty() {
        "missingno".into()
    } else {
        lines[random.int(lines.len() as u32)].into()
    }
}
#[cfg(windows)]
pub(crate) fn local_month_day() -> Option<(u16, u16)> {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut time = SystemTime::default();
    // GetLocalTime fills the Win32 SYSTEMTIME structure using the OS timezone.
    unsafe {
        GetLocalTime(&mut time);
    }
    Some((time.month, time.day))
}
#[cfg(not(windows))]
pub(crate) fn local_month_day() -> Option<(u16, u16)> {
    let result = std::process::Command::new("date")
        .arg("+%m-%d")
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    let value = std::str::from_utf8(&result.stdout).ok()?.trim();
    let (month, day) = value.split_once('-')?;
    Some((month.parse().ok()?, day.parse().ok()?))
}

fn classic_logo(b: &mut Builder<'_>, width: f32, text: &str) {
    use glam::{Mat4, Vec3};
    let rows = logo_rows(text);
    let columns = rows[0].len();
    let stretch = (38. / columns as f32).min(2.) * (width / 320.).min(1.);
    let place = Mat4::from_translation(Vec3::new(0.4, 0.6, -13.));
    let letters = Mat4::from_scale(Vec3::new(1., -1., 1.))
        * Mat4::from_rotation_x(15_f32.to_radians())
        * Mat4::from_scale(Vec3::new(0.89 * stretch, 1., 0.4))
        * Mat4::from_translation(Vec3::new(-(columns as f32) * 0.5, -2.5, 0.));
    // GuiMainMenu.drawLogo's passes: a black copy 0.4 lower and a little narrower, then
    // the stone, which the shader adds to itself as the third pass does.
    let shadow =
        Mat4::from_translation(Vec3::new(0., -0.4, 0.)) * Mat4::from_scale(Vec3::new(0.98, 1., 1.));
    for (transform, mode) in [(place * shadow * letters, 8.), (place * letters, 51.)] {
        let mut logo = Mesh::default();
        for (y, row) in rows.iter().enumerate() {
            for (x, filled) in row.iter().enumerate() {
                if !filled {
                    continue;
                }
                for face in &crate::mesh::FACES {
                    // RenderBlocks.func_1238_a: the underside, which the flip turns up, is
                    // the bright face.
                    let shade = match face.normal {
                        glam::IVec3::NEG_Y => 1.,
                        glam::IVec3::Y => 0.5,
                        normal if normal.x != 0 => 0.6,
                        _ => 0.8,
                    };
                    let base = logo.vertices.len() as u32;
                    for corner in face.corners {
                        let uv = crate::mesh::face_uv(face.normal, Vec3::from_array(corner));
                        // Each block is centred on its place in the grid.
                        let p = transform.transform_point3(
                            Vec3::new(x as f32, y as f32, 0.) + Vec3::from_array(corner)
                                - Vec3::splat(0.5),
                        );
                        let f = 60. / 35_f32.to_radians().tan();
                        logo.vertices.push(crate::mesh::Vertex {
                            #[cfg(debug_assertions)]
                            prism: Default::default(),
                            position_low: [0.; 3],
                            position: [
                                (width / 2. + p.x * f / -p.z) * b.scale,
                                (60. - p.y * f / -p.z) * b.scale,
                                p.z,
                            ],
                            uv,
                            tint: if mode == 8. { [0.; 3] } else { [1.; 3] },
                            shade,
                            mode,
                            tile: 1,
                        });
                    }
                    logo.indices
                        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                }
            }
        }
        let mut faces = logo.indices.as_chunks::<6>().0.to_vec();
        faces.sort_by(|a, b| {
            let depth = |f: &[u32; 6]| {
                f.iter()
                    .map(|&i| logo.vertices[i as usize].position[2])
                    .sum::<f32>()
            };
            depth(a).total_cmp(&depth(b))
        });
        logo.indices = faces.into_iter().flatten().collect();
        b.mesh.append(logo);
    }
}
// Retain the previous logo's proportional M/I/N widths, leading column and one-column gaps.
fn logo_rows(text: &str) -> [Vec<bool>; 5] {
    let mut rows = std::array::from_fn(|_| vec![false]);
    for (index, c) in crate::settings::logo_text(text).chars().enumerate() {
        let glyph = logo_glyph(c);
        let width = match c.to_ascii_uppercase() {
            'M' | 'N' => 5,
            'I' => 1,
            _ => 3,
        };
        for (y, row) in rows.iter_mut().enumerate() {
            if index > 0 {
                row.push(false);
            }
            row.extend((0..width).map(|x| glyph[y] & (1 << (width - 1 - x)) != 0));
        }
    }
    rows
}
// Extend the previous block-letter alphabet independently of texture-pack fonts.
fn logo_glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        'A' => [7, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [7, 4, 4, 4, 7],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [7, 4, 5, 5, 7],
        'H' => [5, 5, 7, 5, 5],
        'I' => [1, 1, 1, 1, 1],
        'J' => [1, 1, 1, 5, 7],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [17, 27, 21, 17, 17],
        'N' => [17, 25, 21, 19, 17],
        'O' => [7, 5, 5, 5, 7],
        'P' => [7, 5, 7, 4, 4],
        'Q' => [7, 5, 5, 7, 1],
        'R' => [7, 5, 6, 5, 5],
        'S' => [7, 4, 7, 1, 7],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 2, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        '-' => [0, 0, 7, 0, 0],
        '.' => [0, 0, 0, 0, 2],
        '!' => [2, 2, 2, 0, 2],
        '?' => [7, 1, 2, 0, 2],
        _ => [0; 5],
    }
}

fn tail(s: &str, n: usize) -> String {
    s.chars()
        .skip(s.chars().count().saturating_sub(n))
        .collect()
}
fn wrap(s: &str, b: &Builder<'_>, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut color = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            if let Some(code) = chars.next() {
                line.push(c);
                line.push(code);
                color = Some(code);
            }
            continue;
        }
        if c == '\n' || b.width(&line) + b.width(&c.to_string()) > width {
            lines.push(std::mem::take(&mut line));
            if let Some(code) = color {
                line.push('§');
                line.push(code);
            }
            if c == '\n' {
                continue;
            }
        }
        line.push(c);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
/// Breaks a chat message between words so no line is wider than `width`, keeping its spaces
/// but those it breaks at, and each line starts in the colour the one before ended in. A word
/// that would leave most of a line empty, such as a long address, is broken where the line is
/// full instead.
fn wrap_chat(message: &str, b: &Builder<'_>, width: f32) -> Vec<String> {
    fn start(color: Option<char>) -> String {
        color.map_or_else(String::new, |code| format!("§{code}"))
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut wide = 0.;
    let mut color = None;
    // Where the line's last word starts, and the colour it starts in.
    let mut word: Option<(usize, Option<char>)> = None;
    // Whether the line starts at a break, whose spaces are not drawn.
    let mut broken = false;
    let mut chars = message.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            if let Some(code) = chars.next() {
                line.extend([c, code]);
                color = Some(code);
            }
            continue;
        }
        if c == '\n' {
            lines.push(std::mem::replace(&mut line, start(color)));
            (wide, word, broken) = (0., None, false);
            continue;
        }
        if broken && c == ' ' {
            continue;
        }
        broken = false;
        let advance = b.width(c.encode_utf8(&mut [0; 4]));
        if wide > 0. && wide + advance > width {
            if c == ' ' {
                lines.push(std::mem::replace(&mut line, start(color)));
                (wide, word, broken) = (0., None, true);
                continue;
            }
            let rest = match word.take() {
                Some((at, color)) => start(color) + &line.split_off(at),
                None => start(color),
            };
            lines.push(std::mem::replace(&mut line, rest));
            wide = b.width(&line);
        }
        line.push(c);
        wide += advance;
        if c == ' ' && wide >= width / 3. {
            word = Some((line.len(), color));
        }
    }
    if !line.is_empty() && !broken {
        lines.push(line);
    }
    lines
}
/// Breaks `text` between words so no line is wider than `width`.
fn wrap_words(text: &str, b: &Builder<'_>, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() {
                word.into()
            } else {
                format!("{line} {word}")
            };
            if b.width(&candidate) <= width {
                line = candidate;
            } else {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let mut chunks = wrap(word, b, width);
                line = chunks.pop().unwrap_or_default();
                lines.extend(chunks);
            }
        }
        lines.push(line);
    }
    lines
}
/// Where the list ends: GuiSlotServer's bottom.
fn server_list_bottom(h: f32) -> f32 {
    h - SERVER_LIST_FOOT
}
/// GuiSlotServer's connection icon, drawn here: Beta's icons.png has no place for it. Five
/// bars rising to the right, ten pixels by eight, `lit` of them green, and crossed out in red
/// where there is no connection.
fn signal_bars(b: &mut Builder<'_>, x: f32, y: f32, lit: usize, crossed: bool) {
    for bar in 0..5 {
        let height = 3. + bar as f32;
        let (color, shade) = if bar < lit {
            ([0., 1., 0.13], [0., 0.35, 0.05])
        } else {
            ([0.33; 3], [0.13; 3])
        };
        let (left, top) = (x + bar as f32 * 2., y + 8. - height);
        b.solid([left + 1., top, 1., height], shade);
        b.solid([left, top, 1., height], color);
    }
    if crossed {
        for step in 0..5 {
            let step = step as f32;
            b.solid([x + 2. + step, y + 1. + step, 1., 1.], [1., 0.2, 0.2]);
            b.solid([x + 6. - step, y + 1. + step, 1., 1.], [1., 0.2, 0.2]);
        }
    }
}
fn player_count(profile: &crate::server_directory::Profile) -> String {
    format!("{}/{}", profile.online, profile.max)
}
fn player_rows(h: f32) -> usize {
    ((h - 24.) / 10.).clamp(1., 20.) as usize
}
fn player_tooltip(
    b: &mut Builder<'_>,
    profile: &crate::server_directory::Profile,
    scroll: usize,
    mouse: [f32; 2],
    w: f32,
    h: f32,
) {
    let rows = player_rows(h);
    let capacity = rows * 2;
    let start = scroll.min(profile.players.len().saturating_sub(capacity));
    let shown: Vec<_> = profile.players.iter().skip(start).take(capacity).collect();
    let body_rows = shown.len().min(rows).max(1);
    let scrolling = profile.players.len() > capacity;
    let columns = if shown.len() > rows { 2. } else { 1. };
    let empty = if profile.online == 0 {
        "No players online"
    } else {
        "Player list unavailable"
    };
    let column_width = if shown.is_empty() {
        b.width(empty)
    } else {
        shown
            .iter()
            .map(|n| b.width(n).min(136.))
            .fold(40., f32::max)
    } + 8.;
    let width = columns * column_width + 8. + if scrolling { 6. } else { 0. };
    let height = body_rows as f32 * 10. + 8.;
    let left = (mouse[0] + 8.).min(w - width - 4.).max(4.);
    let top = (mouse[1] + 12.).min(h - height - 4.).max(4.);
    // The box every tooltip has, about the names four pixels inside this one.
    crate::tooltip::frame(b, [left + 4., top + 4., width - 8., height - 8.]);
    if shown.is_empty() {
        b.text(empty, left + 4., top + 4., [0.8; 3]);
    }
    for (i, name) in shown.iter().enumerate() {
        b.text(
            &fit(name, b, column_width - 8.),
            left + 4. + (i / rows) as f32 * column_width,
            top + 4. + (i % rows) as f32 * 10.,
            [1.; 3],
        );
    }
    if scrolling {
        let track = height - 8.;
        let thumb = (track * capacity as f32 / profile.players.len() as f32).max(5.);
        let y = top
            + 4.
            + (track - thumb) * start as f32
                / profile.players.len().saturating_sub(capacity).max(1) as f32;
        b.solid([left + width - 5., top + 4., 2., track], [0.2; 3]);
        b.solid([left + width - 5., y, 2., thumb], [0.7; 3]);
    }
}

/// Pixel star drawn directly so it also works with Beta's limited font atlas.
fn featured_star(b: &mut Builder<'_>, x: f32, y: f32) {
    const ROWS: [u16; 9] = [
        0b000010000,
        0b000111000,
        0b111111111,
        0b011111110,
        0b001111100,
        0b001111100,
        0b011101110,
        0b011000110,
        0b010000010,
    ];
    for (offset, color) in [(1., [0.25, 0.21, 0.075]), (0., [1., 0.85, 0.3])] {
        for (row, bits) in ROWS.iter().enumerate() {
            for column in 0..9 {
                if bits & (1 << (8 - column)) != 0 {
                    b.solid(
                        [x + column as f32 + offset, y + row as f32 + offset, 1., 1.],
                        color,
                    );
                }
            }
        }
    }
}

fn inside(p: [f32; 2], r: [f32; 4]) -> bool {
    p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
}

fn sensitivity_pointer(cursor: [f32; 2], size: (u32, u32), (w, h): (f32, f32)) -> [f32; 2] {
    // GuiScreen.handleMouseInput: scale integer window pixels using the rounded-up GUI size.
    let width = i64::from(size.0.max(1));
    let height = i64::from(size.1.max(1));
    let [x, y] = cursor.map(|v| i64::from(v as i32));
    let y_from_bottom = height - 1 - y;
    [
        (x * w as i64 / width) as f32,
        (h as i64 - 1 - y_from_bottom * h as i64 / height) as f32,
    ]
}

struct Button {
    rect: [f32; 4],
    label: String,
    enabled: bool,
    action: Action,
}

const MINIMAP_DESTINATIONS: [(&str, Action); 4] = [
    ("Minimap Options", Action::MinimapDisplay),
    ("Surface Map Options", Action::MinimapSurface),
    ("Entity Radar Options", Action::MinimapRadar),
    ("Minimap Controls", Action::MinimapControls),
];

fn minimap_row_height(screen: Screen) -> f32 {
    if screen == Screen::MinimapDisplay {
        12.
    } else {
        14.
    }
}

fn minimap_setting_row(screen: Screen, setting: crate::settings::Setting) -> f32 {
    if setting.is_player_marker() {
        16.
    } else {
        minimap_row_height(screen)
    }
}

fn minimap_panel(
    w: f32,
    h: f32,
    settings: &[crate::settings::Setting],
    screen: Screen,
) -> [f32; 4] {
    let width = (w - 16.).min(226.);
    let row = minimap_row_height(screen);
    let height = settings
        .iter()
        .map(|&setting| minimap_setting_row(screen, setting))
        .sum::<f32>()
        + 48.
        + match screen {
            Screen::MinimapSettings => row * MINIMAP_DESTINATIONS.len() as f32 + 16.,
            // The controls page lists the minimap keys instead of settings.
            Screen::MinimapControls => row * crate::settings::MINIMAP_BINDINGS.len() as f32,
            _ => 0.,
        };
    [
        ((w - width) / 2.).floor(),
        ((h - height) / 2.).floor(),
        width,
        height,
    ]
}
// GuiControls.initGui and GameSettings.keyBindings; custom keys follow vanilla. List Players
// follows Open Chat, as in release 1.6.4.
const CONTROL_ORDER: [usize; 16] = [
    0,
    2,
    1,
    3,
    4,
    5,
    7,
    6,
    crate::settings::CHAT_BINDING,
    crate::settings::LIST_BINDING,
    9,
    10,
    crate::settings::FLIGHT_SPEED_BINDING,
    crate::settings::ZOOM_BINDING,
    crate::settings::EMOTE_BINDING,
    crate::settings::COMMAND_BINDING,
];
/// The second page, for which the first has no room: what the function keys do, and the hotbar.
const MORE_CONTROLS: [usize; 15] = [
    crate::settings::SCREENSHOT_BINDING,
    crate::settings::HIDE_HUD_BINDING,
    crate::settings::CAMERA_BINDING,
    crate::settings::ORBIT_BINDING,
    crate::settings::DEBUG_BINDING,
    crate::settings::FULLSCREEN_BINDING,
    27,
    28,
    29,
    30,
    31,
    32,
    33,
    34,
    35,
];
/// The mods' keys shown at a time: as many rows as the Controls screen has.
pub(crate) const MOD_KEYS_SHOWN: usize = 14;
fn control_rect(row: usize, w: f32, h: f32) -> [f32; 4] {
    [
        (w / 2.).floor() - 155. + (row % 2) as f32 * 160.,
        (h / 6.).floor() + (row / 2) as f32 * 24.,
        70.,
        20.,
    ]
}
/// How far up the Controls screen's keys start from where Beta's do: its eight rows and Done
/// fit a screen 240 high, as the Video Settings' seven and the row above Done do.
const CONTROLS_RAISE: f32 = 12.;
/// A key on the Controls screen itself.
fn controls_rect(row: usize, w: f32, h: f32) -> [f32; 4] {
    let [x, y, width, height] = control_rect(row, w, h);
    [x, y - CONTROLS_RAISE, width, height]
}
pub(crate) fn key_name(key: winit::keyboard::KeyCode) -> String {
    use winit::keyboard::KeyCode::*;
    let name = match key {
        Enter => "RETURN",
        ShiftLeft => "LSHIFT",
        ShiftRight => "RSHIFT",
        ControlLeft => "LCONTROL",
        ControlRight => "RCONTROL",
        AltLeft => "LMENU",
        AltRight => "RMENU",
        CapsLock => "CAPITAL",
        PageUp => "PRIOR",
        PageDown => "NEXT",
        ArrowUp => "UP",
        ArrowDown => "DOWN",
        ArrowLeft => "LEFT",
        ArrowRight => "RIGHT",
        Backquote => "GRAVE",
        Equal => "EQUALS",
        BracketLeft => "LBRACKET",
        BracketRight => "RBRACKET",
        Quote => "APOSTROPHE",
        NumpadAdd => "ADD",
        NumpadSubtract => "SUBTRACT",
        NumpadMultiply => "MULTIPLY",
        NumpadDivide => "DIVIDE",
        NumpadDecimal => "DECIMAL",
        _ => {
            return format!("{key:?}")
                .trim_start_matches("Key")
                .trim_start_matches("Digit")
                .to_uppercase();
        }
    };
    name.into()
}

/// What a Performance option does and which way it moves the frame rate,
/// shown while the pointer is over its button.
fn performance_hint(setting: crate::settings::Setting) -> Option<&'static str> {
    use crate::settings::Setting::*;
    Some(match setting {
        MeshThreads => {
            "CPU threads that build chunks. More load terrain sooner; too many can cut \
             FPS on small CPUs. Auto uses half your cores, up to 4. Rejoin to apply."
        }
        ChunkBudget => {
            "Auto follows Render Distance in singleplayer. Low, Medium and High cap \
             loading at 9, 11 and 13 chunks to save memory."
        }
        GpuPreference => {
            "Which graphics card to use when there are two. Discrete is usually much \
             faster; Integrated saves power. Restart to apply."
        }
        RenderDistance => {
            "How far terrain is drawn. In a singleplayer Overworld what lies past Full \
             Detail is drawn more simply. Servers have a setting of their own, Far to Tiny."
        }
        DistantLand => {
            "Draws the land past Full Detail more simply, in singleplayer. OFF draws every \
             chunk in full, up to 32 chunks: nothing changes shape as you fly, for a lower FPS."
        }
        FullDetail => {
            "How much of the view is drawn block for block, with its mobs. More hides the \
             change to simpler land when flying, and costs FPS and memory."
        }
        LandDetail => {
            "How far off Distant Land stays fine. High and Ultra help past 32 chunks and \
             need a strong graphics card with memory to spare. Low is faster."
        }
        EntityDistance => {
            "How far off mobs, items and other entities are drawn. Beta hides small ones \
             soon: a chicken at 21 blocks, a pig at 58. Further costs FPS near many."
        }
        FrameLimit => {
            "Caps the frame rate. It cannot raise FPS, but a cap keeps the machine \
             cooler and quieter."
        }
        LowLatency => {
            "ON shows your input one frame sooner. OFF lets the CPU work a frame ahead, \
             which can raise FPS on slower machines."
        }
        ChunkUploads => {
            "Chunks handed to the graphics card each frame. Lower smooths stutter while \
             terrain loads; higher fills terrain in sooner."
        }
        FrustumCulling => {
            "Skips terrain that is off screen or hidden behind other terrain. Keep ON: \
             OFF draws everything and lowers FPS."
        }
        EntityShadows => {
            "Round shadows under mobs, players and items. OFF is a small FPS gain, \
             larger near many entities."
        }
        Clouds => {
            "OFF stops drawing clouds. A clear FPS gain on integrated graphics, \
             little on a fast card."
        }
        Particles => {
            "Reduced spawns half as many particles and Off none. Helps most in rain \
             and near torches, fire and explosions."
        }
        Animations => {
            "Moving water, lava, fire and portal textures. OFF freezes them for a small \
             FPS gain."
        }
        DebugPerformance => {
            "Adds frame timings to F3, and a breakdown on Shift+F3, to measure what \
             each option does. Almost free while F3 is closed."
        }
        GraphicsQuality => {
            "Sets World Resolution, Render Distance, Particles, Graphics, Smooth \
             Lighting, Clouds and Entity Shadows at once. Low is fastest."
        }
        _ => return None,
    })
}

/// What each Video Settings option does, for the button under the pointer.
fn video_hint(setting: Setting) -> Option<&'static str> {
    use Setting::*;
    Some(match setting {
        CloudHeight => {
            "How high the clouds are drawn. 108 is where Beta has them; higher keeps \
             them clear of tall builds."
        }
        HandFov => {
            "Field of view of your own hand and the item in it, apart from the world's. \
             Higher makes them look smaller and further away."
        }
        Brightness => {
            "Lightens what is dark. Moody is Beta's own lighting; Bright makes caves and \
             night easier to see."
        }
        SmoothZoom => {
            "While you hold the zoom key, the view glides after the mouse rather than \
             following it exactly."
        }
        Renderer => {
            "The graphics API the game draws with. Auto picks the best your system has; \
             try another if you see glitches. OpenGL can lower or improve \
             performance depending on your hardware. Restart to apply."
        }
        Graphics => {
            "Fancy has see-through leaves, thick clouds and darkened screen edges. Fast \
             is plainer and quicker."
        }
        RenderDistance => return performance_hint(RenderDistance),
        SmoothLighting => {
            "Shades blocks softly where they meet. OFF lights each block evenly, and is \
             a little quicker while terrain loads."
        }
        Anaglyph => "Draws the world for red and cyan 3D glasses. Leave it OFF without them.",
        ViewBobbing => "Sways the view and your hand as you walk. OFF keeps them still.",
        GuiScale => {
            "The size of menus, the HUD and text. Auto is the largest that fits the \
             window."
        }
        Fullscreen => {
            "Fills the whole screen with the game. Its key under Controls, F11 at first, switches it too."
        }
        VSync => {
            "Draws each frame in step with your monitor. It stops tearing, but holds FPS \
             to the monitor's rate and can delay input a little."
        }
        _ => return None,
    })
}

/// What a button of the Raytraced Audio screen does.
fn raytraced_hint(setting: Setting) -> Option<&'static str> {
    Some(match setting {
        Setting::RaytracedAudio => {
            "Sounds are muffled by the blocks in the way and ring in the space around you, music too. OFF \
             plays them as Beta 1.7.3 does."
        }
        Setting::RaytracedEchoes => {
            "How loud the first echoes off the nearest walls are. Small rooms and tunnels are \
             mostly these."
        }
        Setting::RaytracedReverb => {
            "How loud the ringing after the echoes is. Caves and large halls are mostly this."
        }
        Setting::RaytracedLength => "How long caves and rooms go on ringing after a sound.",
        Setting::RaytracedMuffling => {
            "How much walls and water dull and quieten the sounds behind them. OFF lets them \
             through. Rain is always heard through the roof."
        }
        _ => return None,
    })
}

/// What a button of a screen with hints says of itself while the pointer is on it.
fn button_hint(screen: Screen, action: Action) -> Option<&'static str> {
    match (screen, action) {
        (Screen::Performance | Screen::Detail, Action::Change(setting)) => {
            performance_hint(setting)
        }
        (Screen::Performance, Action::Detail) => Some(
            "How far land and mobs are drawn and how finely, and whether distant land is \
             drawn more simply.",
        ),
        (Screen::VideoSettings, Action::Change(setting)) => video_hint(setting),
        (Screen::RaytracedAudio, Action::Change(setting)) => raytraced_hint(setting),
        (Screen::OxideSettings, Action::Change(Setting::ChatOxideMark)) => Some(
            "Start the chat lines of players on Oxide with \u{e000}, before their rank and \
             name. The tab list and nameplates always show it.",
        ),
        (Screen::OxideSettings, Action::Change(Setting::InvertFrontMouse)) => Some(
            "Turn the mouse's up and down round in the camera view that faces you, emotes \
             included. The other views keep to Invert Mouse.",
        ),
        (Screen::VideoSettings, Action::ToggleSmoothLighting) => {
            video_hint(Setting::SmoothLighting)
        }
        (Screen::VideoSettings, Action::Performance) => Some(
            "Adjust the frame limit, chunk loading, particles and more. Hover over \
             each option to see how it affects performance.",
        ),
        (Screen::HostGame, Action::Friends(FriendsAction::NewInvite)) => {
            Some("Make a new invite. The old ones stop working; guests who are here stay.")
        }
        _ => None,
    }
}

/// How wide a button's hint is before it goes onto another line: later Minecraft's 170
/// (Tooltip.MAX_WIDTH).
const HINT_WIDTH: f32 = 170.;

/// The hint of the button under the pointer, on the Performance and Raytraced Audio screens
/// and in Video Settings, in lines no wider than `HINT_WIDTH`. `tooltip::draw` puts them beside the
/// pointer, which they follow as later Minecraft's tooltips do: there is none while a
/// slider is dragged, which the pointer is busy with.
fn hint_lines(gui: &Gui, b: &Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) -> Option<Vec<String>> {
    if !matches!(
        gui.screen,
        Screen::Performance
            | Screen::Detail
            | Screen::VideoSettings
            | Screen::RaytracedAudio
            | Screen::OxideSettings
            | Screen::HostGame
    ) || gui.active_slider.is_some()
    {
        return None;
    }
    let hint = buttons(gui, w, h).into_iter().find_map(|button| {
        if !inside(mouse, button.rect) {
            return None;
        }
        // Why Discord Status shows nothing, where there is no room for it under the buttons.
        if gui.screen == Screen::OxideSettings
            && gui.discord_unconfigured
            && button.action == Action::Change(Setting::DiscordPresence)
        {
            return Some(
                "Discord Status has nothing to show: no Discord application ID. Put one in \
                 discord-app-id.txt in the data folder (see the README).",
            );
        }
        button_hint(gui.screen, button.action)
    })?;
    Some(wrap_words(hint, b, HINT_WIDTH))
}

fn performance_grid_top(height: f32) -> f32 {
    (height / 6.).min(height - 213.)
}

fn performance_slider_y(height: f32) -> f32 {
    // The options, and the button of the Distance & Detail screen.
    let rows = (crate::settings::Setting::PERFORMANCE.len() + 1).div_ceil(2);
    performance_grid_top(height) + rows as f32 * 24.
}

/// Tab's completion of a name in the chat line ([`Gui::complete_name`]).
#[derive(Clone, Debug)]
struct NameCompletion {
    /// The names that begin with what was typed, in the order Tab goes through them.
    names: Vec<String>,
    /// Which of them is in the line now.
    shown: usize,
    /// Where the name starts in the line.
    start: usize,
    /// The line as Tab left it, cursor and all: changed in any other way, Tab starts again.
    line: String,
    cursor: usize,
}

/// font.txt's character list: Beta chat and signs accept nothing else, and
/// servers kick for other chat characters ("Illegal characters in chat").
pub(crate) fn beta_character(c: char) -> bool {
    (' '..='~').contains(&c) && c != '`'
        || "⌂ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»".contains(c)
}

mod draw;
pub mod friends;
pub use friends::{Friends, FriendsAction};
#[cfg(test)]
use friends::{GuestRow, Hosting, Joining};
mod input;
mod layout;
mod server_list;
use layout::buttons;
mod voice_menu;
// The browser has no voice chat to fill the screens with.
#[cfg_attr(target_arch = "wasm32", allow(unused_imports))]
pub use voice_menu::{PLAYERS_PER_PAGE, PlayerRow, VoicePanel, next_device};

#[cfg(test)]
mod tests;
