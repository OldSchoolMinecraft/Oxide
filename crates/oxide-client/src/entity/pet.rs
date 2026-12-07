//! Pets: an animal that keeps the local player company.
//!
//! The first is the cat, as release 1.6.4 has it: EntityOcelot's four coats, its size and its
//! speeds, drawn by `entity_mesh` as ModelOcelot and RenderOcelot draw it. The others are
//! Beta's own farm animals: a pig, a sheep, a cow and a chicken. A pet is this client's own: it
//! is chosen under Options > Oxide Settings, no server knows of it and, for now, nobody else
//! sees it. It is an ordinary tracked entity all the same, moved through the updates a
//! server's entities are moved through, so that a pet another client announces can later be
//! shown the same way.
//!
//! A pet follows its owner as a tamed cat does (EntityAIFollowOwner): it walks after them,
//! runs when they get ahead, swims, jumps up a block and, left far behind or stuck, appears
//! beside them again. A cat creeps along beside a sneaking owner and sits beside one who stays
//! put. A young pet is drawn as release 1.6.4's models draw a young animal.
//!
//! The mini ghast is Beta's ghast at a fraction of its size. It does not walk: it flies after
//! its owner and hovers beside them, bobbing, and rises over what is in its way.
//!
//! Four are the Aether mod's animals, drawn as its models draw them: the phyg (a flying pig)
//! and the flying cow, which are mini and fly as the ghast does, the sheepuff and the
//! aerbunny, which puff up and float down when they fall. Their textures are the mod's own and
//! are read from `pets/aether` (`Sheet`).
//!
//! Two are dragons: the mini ender dragon is release 1.6.4's EntityDragon at an eighth of its
//! size, drawn as ModelDragon and RenderDragon draw it, and the red dragon is the same in red.
//! They fly as the ghast does (`dragon`).
//!
//! Eight are rabbits, release 1.8.9's: one for each of its furs, drawn as ModelRabbit draws
//! it and going in hops (`rabbit`).
//!
//! Three walk upright, all mini: the mini player, which is its owner over again in their own
//! skin and plays whatever emote they play, in time with them (`Companion::mirror_emote`);
//! Herobrine, the same model in a skin of its own; and release 1.6.4's enderman (`upright`).
//! A young mini player or Herobrine is a baby, with a small body under a large head.
//!
//! Five are parrots, release 1.12's, which fly beside their owner and come down to dance
//! while there is music to hear (`parrot`).
//!
//! A pet can have a name, shown over it as a player's is. `&` before a color's digit colors
//! what follows (`name_text`).
//!
//! Textures. Neither Minecraft's nor the mod's are in the source tree. A coat is read from
//! `pets/cat/{ocelot,black,red,siamese}.png` in the data folder: ModelOcelot's sheet, twice as
//! wide as it is high. Those the folder lacks are downloaded at start-up, as the default
//! textures are (`download`). `import_textures` copies them out of a Minecraft jar, a resource
//! pack or the Aether mod's ZIP instead, and the first time a pet is shown the cats' are looked
//! for in the launcher's installed versions. A coat or a sheet without a file is drawn from a
//! plain one made here.

use crate::{
    emote::model::Texture,
    entities::{Entities, Kind, Metadata, Update, shortest_turn},
    geometry::BoundingBox,
    terrain::Terrain,
};
use anyhow::{Context, Result, ensure};
use glam::{DVec3, IVec3};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
mod download;
pub mod dragon;
pub mod parrot;
pub mod rabbit;
pub mod upright;
#[cfg(not(target_arch = "wasm32"))]
pub use download::start as download_textures;
use parrot::Plumage;
use rabbit::Fur;

/// EntityOcelot's entity id in the releases that have it.
pub const CAT: u8 = 98;
/// EntityRabbit's, likewise.
pub const RABBIT: u8 = 101;
/// And EntityParrot's.
pub const PARROT: u8 = 105;
/// The mini ghast's id: this client's own, which no Minecraft entity has. It is drawn as
/// Beta's ghast is, a fraction of the size.
pub const MINI_GHAST: u8 = 156;
/// The Aether mod's animals, with ids that are this client's own too: the phyg, the flying
/// cow, the sheepuff and the aerbunny.
pub const PHYG: u8 = 157;
pub const FLYING_COW: u8 = 158;
pub const SHEEPUFF: u8 = 159;
pub const AERBUNNY: u8 = 160;
/// The mini ender dragon and the red dragon, with ids that are this client's own as well.
pub const ENDER_DRAGON: u8 = 161;
pub const RED_DRAGON: u8 = 162;
/// The mini Herobrine and the mini enderman, likewise.
pub const HEROBRINE: u8 = 163;
pub const ENDERMAN: u8 = 164;
/// And the mini player.
pub const MINI_PLAYER: u8 = 165;
/// How large the phyg and the flying cow are drawn against the pig and the cow.
pub const MINI: f32 = 0.5;

/// A texture of the Aether mod's that a pet is drawn from, 64 by 32 each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Phyg,
    FlyingCow,
    /// The wings of both.
    Wings,
    Sheepuff,
    SheepuffWool,
    Aerbunny,
}

impl Sheet {
    pub const ALL: [Self; 6] = [
        Self::Phyg,
        Self::FlyingCow,
        Self::Wings,
        Self::Sheepuff,
        Self::SheepuffWool,
        Self::Aerbunny,
    ];

    /// The texture's file name, as the mod has it under `aether/mobs`.
    fn file(self) -> &'static str {
        [
            "Mob_FlyingPigBase.png",
            "Mob_FlyingCowBase.png",
            "Mob_FlyingPigWings.png",
            "sheepuff.png",
            "sheepuff_fur.png",
            "aerbunny.png",
        ][self as usize]
    }

    /// Where the mod's ZIP keeps it, and a jar the mod was put into.
    #[cfg(not(target_arch = "wasm32"))]
    fn archive_names(self) -> [String; 2] {
        [
            format!("Jar/aether/mobs/{}", self.file()),
            format!("aether/mobs/{}", self.file()),
        ]
    }

    /// The color of the plain sheet drawn when the mod's own is not there.
    fn color(self) -> [u8; 3] {
        [
            [240, 165, 162],
            [108, 78, 58],
            [246, 246, 250],
            [226, 214, 196],
            [250, 250, 250],
            [196, 222, 246],
        ][self as usize]
    }
}

/// A cat's coat, in EntityOcelot.getTameSkin's order: its number is DataWatcher 18. After
/// Minecraft's four comes Oxide's own cat, Mr Chonks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coat {
    Ocelot,
    #[default]
    Tuxedo,
    Tabby,
    Siamese,
    /// Mr Chonks: white with blobs of ginger, a ginger and white striped tail and green
    /// eyes, drawn here (`chonks`), on a rounder body than any other cat's.
    Chonks,
}

impl Coat {
    pub const ALL: [Self; 5] = [
        Self::Ocelot,
        Self::Tuxedo,
        Self::Tabby,
        Self::Siamese,
        Self::Chonks,
    ];
    /// The coats that are Minecraft's, whose textures are its own and come from its jar.
    pub const MOJANG: [Self; 4] = [Self::Ocelot, Self::Tuxedo, Self::Tabby, Self::Siamese];

    pub fn from_index(index: u8) -> Self {
        Self::ALL[usize::from(index) % Self::ALL.len()]
    }

    fn key(self) -> &'static str {
        ["ocelot", "tuxedo", "tabby", "siamese", "chonks"][self as usize]
    }

    fn label(self) -> &'static str {
        [
            "Ocelot",
            "Tuxedo Cat",
            "Tabby Cat",
            "Siamese Cat",
            "Mr Chonks",
        ][self as usize]
    }

    /// The texture's file name, as RenderOcelot names it. Mr Chonks's is in no jar: a file of
    /// this name in `pets/cat` is a coat of your own painting for him.
    fn file(self) -> &'static str {
        [
            "ocelot.png",
            "black.png",
            "red.png",
            "siamese.png",
            "mr_chonks.png",
        ][self as usize]
    }

    /// Where a jar or a resource pack keeps the texture: release 1.6 and later, then 1.2 to 1.5.
    #[cfg(not(target_arch = "wasm32"))]
    fn archive_names(self) -> [String; 2] {
        [
            format!("assets/minecraft/textures/entity/cat/{}", self.file()),
            format!(
                "mob/{}",
                [
                    "ozelot.png",
                    "cat_black.png",
                    "cat_red.png",
                    "cat_siamese.png",
                    "mr_chonks.png",
                ][self as usize]
            ),
        ]
    }
}

/// The pet chosen in the options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pet {
    #[default]
    None,
    Cat(Coat),
    Pig,
    Sheep,
    Cow,
    Chicken,
    Rabbit(Fur),
    Parrot(Plumage),
    /// Its owner, mini.
    MiniPlayer,
    Herobrine,
    Enderman,
    Ghast,
    Phyg,
    FlyingCow,
    Sheepuff,
    Aerbunny,
    EnderDragon,
    RedDragon,
}

impl Pet {
    /// Every choice, none first, each kind's together.
    const CYCLE: [Self; 33] = [
        Self::None,
        Self::Cat(Coat::Tuxedo),
        Self::Cat(Coat::Tabby),
        Self::Cat(Coat::Siamese),
        Self::Cat(Coat::Ocelot),
        Self::Cat(Coat::Chonks),
        Self::Pig,
        Self::Sheep,
        Self::Cow,
        Self::Chicken,
        Self::Rabbit(Fur::Brown),
        Self::Rabbit(Fur::White),
        Self::Rabbit(Fur::Black),
        Self::Rabbit(Fur::Splotched),
        Self::Rabbit(Fur::Gold),
        Self::Rabbit(Fur::Salt),
        Self::Rabbit(Fur::Toast),
        Self::Rabbit(Fur::Killer),
        Self::Parrot(Plumage::Red),
        Self::Parrot(Plumage::Blue),
        Self::Parrot(Plumage::Green),
        Self::Parrot(Plumage::Cyan),
        Self::Parrot(Plumage::Grey),
        Self::MiniPlayer,
        Self::Herobrine,
        Self::Enderman,
        Self::Ghast,
        Self::Phyg,
        Self::FlyingCow,
        Self::Sheepuff,
        Self::Aerbunny,
        Self::EnderDragon,
        Self::RedDragon,
    ];

    /// The name the options file keeps.
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Cat(coat) => coat.key(),
            Self::Pig => "pig",
            Self::Sheep => "sheep",
            Self::Cow => "cow",
            Self::Chicken => "chicken",
            Self::Rabbit(fur) => fur.key(),
            Self::Parrot(plumage) => plumage.key(),
            Self::MiniPlayer => "mini_player",
            Self::Herobrine => "herobrine",
            Self::Enderman => "enderman",
            Self::Ghast => "ghast",
            Self::Phyg => "phyg",
            Self::FlyingCow => "flying_cow",
            Self::Sheepuff => "sheepuff",
            Self::Aerbunny => "aerbunny",
            Self::EnderDragon => "ender_dragon",
            Self::RedDragon => "red_dragon",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::CYCLE
            .into_iter()
            .find(|pet| pet.key() == key)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "OFF",
            Self::Cat(coat) => coat.label(),
            Self::Pig => "Pig",
            Self::Sheep => "Sheep",
            Self::Cow => "Cow",
            Self::Chicken => "Chicken",
            Self::Rabbit(fur) => fur.label(),
            Self::Parrot(plumage) => plumage.label(),
            Self::MiniPlayer => "Mini Me",
            Self::Herobrine => "Mini Herobrine",
            Self::Enderman => "Mini Enderman",
            Self::Ghast => "Mini Ghast",
            Self::Phyg => "Flying Pig",
            Self::FlyingCow => "Flying Cow",
            Self::Sheepuff => "Sheepuff",
            Self::Aerbunny => "Aerbunny",
            Self::EnderDragon => "Mini Ender Dragon",
            Self::RedDragon => "Red Dragon",
        }
    }

    /// Every choice, in the order the Pets screen shows them: none first.
    pub fn choices() -> &'static [Self] {
        &Self::CYCLE
    }

    /// Whether two are the one kind of pet: the same animal, whatever its coat, fur or
    /// plumage.
    pub fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// One of each kind, none first: the Pets screen's grid. A cat, a rabbit and a parrot
    /// stand for all of theirs.
    pub fn kinds() -> Vec<Self> {
        let mut kinds: Vec<Self> = Vec::new();
        for pet in Self::CYCLE {
            if !kinds.iter().any(|kind| kind.same_kind(pet)) {
                kinds.push(pet);
            }
        }
        kinds
    }

    /// Every choice of this one's kind: a cat's coats, a rabbit's furs, a parrot's plumages,
    /// and of the others itself alone.
    pub fn variants(self) -> Vec<Self> {
        Self::CYCLE
            .into_iter()
            .filter(|pet| pet.same_kind(self))
            .collect()
    }

    /// What its kind is called, where one stands for all of its kind.
    pub fn kind_label(self) -> &'static str {
        match self {
            Self::None => "No pet",
            Self::Cat(_) => "Cat",
            Self::Rabbit(_) => "Rabbit",
            Self::Parrot(_) => "Parrot",
            _ => self.label(),
        }
    }

    /// The entity that draws it standing still, for a menu to show: the mob and its data.
    pub fn standing(self, young: bool) -> Option<(u8, Metadata)> {
        Some((self.mob()?, self.metadata(young, 0, false)))
    }

    /// The data its entity carries: 12 is a young animal's age (anything but 0). A cat's 0
    /// holds the sneaking (2) and sprinting (8) flags, its 16 sitting (1) and tamed (4), its
    /// 18 the coat. The others' 16 is Beta's own: a sheep's is its wool, white and unshorn.
    fn metadata(self, young: bool, gait: u8, sitting: bool) -> Metadata {
        // A rabbit's 18 is its fur, as EntityRabbit's is its type.
        let coat = match self {
            Self::Cat(coat) => coat,
            Self::Rabbit(fur) => {
                return Metadata::from([(0, 0), (12, u8::from(young)), (16, 0), (18, fur as u8)]);
            }
            // A parrot's 18 is its plumage, as EntityParrot's is its variant, and its 16 is 1
            // while it dances.
            Self::Parrot(plumage) => {
                return Metadata::from([
                    (0, 0),
                    (12, u8::from(young)),
                    (16, u8::from(sitting)),
                    (18, plumage as u8),
                ]);
            }
            _ => return Metadata::from([(0, 0), (12, u8::from(young)), (16, 0), (18, 0)]),
        };
        Metadata::from([
            (0, gait),
            (12, u8::from(young)),
            (16, 4 | u8::from(sitting)),
            (18, coat as u8),
        ])
    }

    /// The mob that draws it: EntityOcelot's id for a cat, Beta's own for the others.
    fn mob(self) -> Option<u8> {
        Some(match self {
            Self::None => return None,
            Self::Cat(_) => CAT,
            Self::Pig => 90,
            Self::Sheep => 91,
            Self::Cow => 92,
            Self::Chicken => 93,
            Self::Rabbit(_) => RABBIT,
            Self::Parrot(_) => PARROT,
            Self::MiniPlayer => MINI_PLAYER,
            Self::Herobrine => HEROBRINE,
            Self::Enderman => ENDERMAN,
            Self::Ghast => MINI_GHAST,
            Self::Phyg => PHYG,
            Self::FlyingCow => FLYING_COW,
            Self::Sheepuff => SHEEPUFF,
            Self::Aerbunny => AERBUNNY,
            Self::EnderDragon => ENDER_DRAGON,
            Self::RedDragon => RED_DRAGON,
        })
    }

    /// Whether it flies beside its owner rather than walking after them.
    pub fn flies(self) -> bool {
        matches!(
            self,
            Self::Ghast
                | Self::Phyg
                | Self::FlyingCow
                | Self::EnderDragon
                | Self::RedDragon
                | Self::Parrot(_)
        )
    }

    /// Whether it dances while there is music to hear: a parrot.
    fn dances(self) -> bool {
        matches!(self, Self::Parrot(_))
    }

    /// Whether it goes in hops rather than walking: a rabbit.
    fn hops(self) -> bool {
        matches!(self, Self::Rabbit(_))
    }

    /// Whether it floats down when it falls: EntityChicken's flutter, and the puffed-up
    /// sheepuff's and aerbunny's.
    fn floats(self) -> bool {
        matches!(self, Self::Chicken | Self::Sheepuff | Self::Aerbunny)
    }

    /// Half its width and its height, as the entity's setSize has them (a chicken's from
    /// release 1.6.4, where it is as tall as it is drawn); a young animal is half the size.
    fn size(self, young: bool) -> (f64, f64) {
        let (width, height) = match self {
            Self::None | Self::Cat(_) => (0.6, 0.8),
            Self::Pig => (0.9, 0.9),
            Self::Sheep | Self::Cow => (0.9, 1.3),
            Self::Chicken => (0.3, 0.7),
            // EntityRabbit.setSize in release 1.8.9.
            Self::Rabbit(_) => (0.6, 0.7),
            // EntityParrot's 0.5 across; its model is 9 pixels high.
            Self::Parrot(_) => (0.5, 0.6),
            // A player's 0.6 by 1.8 and an enderman's 0.6 by 2.9, at half the size.
            Self::MiniPlayer | Self::Herobrine => (0.3, 0.9),
            Self::Enderman => (0.3, 1.45),
            // Its body and what hangs under it, at `GHAST_SCALE`.
            Self::Ghast => (0.6, 0.9),
            // A pig and a cow at `MINI`.
            Self::Phyg => (0.45, 0.5),
            Self::FlyingCow => (0.45, 0.7),
            Self::Sheepuff => (0.9, 1.3),
            Self::Aerbunny => (0.4, 0.5),
            // Its body and legs at `dragon::SCALE`; its wings pass through what they meet.
            Self::EnderDragon | Self::RedDragon => (0.8, 0.6),
        };
        let scale = if young { 0.5 } else { 1. };
        (width / 2. * scale, height * scale)
    }

    /// How far over its feet its name is drawn: a little over the top of its model, which for
    /// a young animal is its full-sized head, set lower.
    pub fn name_height(self, young: bool) -> f32 {
        // The model's top in its pixels, grown and young; a cat is drawn four fifths the size.
        let (grown, small) = match self {
            Self::None | Self::Cat(_) => (9.6, 6.),
            Self::Pig => (16., 12.),
            Self::Sheep => (22.6, 14.6),
            Self::Cow => (26., 18.),
            Self::Chicken => (15., 10.),
            // The tips of its ears; a young one's head is as large, on half the body.
            Self::Rabbit(_) => (17., 12.),
            // The top of its crest.
            Self::Parrot(_) => (12., 7.2),
            // A player's 30 pixels at half the size; the baby's 12 of body and 8 of head, at
            // `upright::BABY`.
            Self::MiniPlayer | Self::Herobrine => (15., 9.),
            // ModelEnderman's 45 pixels at `upright::ENDERMAN_SCALE`.
            Self::Enderman => (22.5, 13.5),
            // 24 pixels of a model drawn at `GHAST_SCALE`.
            Self::Ghast => (14.4, 9.6),
            Self::Phyg => (10., 9.),
            Self::FlyingCow => (13., 10.),
            Self::Sheepuff => (22.6, 14.6),
            Self::Aerbunny => (14., 8.4),
            // The scales on its back, 60 pixels up a model drawn at `dragon::SCALE`.
            Self::EnderDragon | Self::RedDragon => (7.5, 5.1),
        };
        (if young { small } else { grown }) / 16. + 0.45
    }
}

/// The longest name, counted as typed: the color codes too.
pub const NAME_LENGTH: usize = 32;

/// A name as the options keep it: what can be typed, no longer than `NAME_LENGTH`.
pub fn clean_name(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '\u{a7}')
        .take(NAME_LENGTH)
        .collect()
}

/// A name as it is drawn. `&` before a color's digit (`0` to `9`, `a` to `f`) colors what
/// follows, as the section sign does in chat, and `&r` goes back to white; any other `&` is
/// itself.
pub fn name_text(name: &str) -> String {
    let mut text = String::new();
    let name = clean_name(name);
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        let code = chars.peek().map(|code| code.to_ascii_lowercase());
        match code {
            Some(code) if c == '&' && (code.is_ascii_hexdigit() || code == 'r') => {
                chars.next();
                text.push('\u{a7}');
                text.push(if code == 'r' { 'f' } else { code });
            }
            _ => text.push(c),
        }
    }
    text
}

/// Where the pets' textures are read from.
pub fn folder() -> PathBuf {
    crate::settings::root().join("pets")
}

static TEXTURES: Mutex<Option<[Arc<Texture>; 5]>> = Mutex::new(None);

/// A coat's texture, read the first time one is asked for.
pub fn texture(coat: Coat) -> Arc<Texture> {
    let mut textures = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    textures.get_or_insert_with(load_textures)[coat as usize].clone()
}

static SHEETS: Mutex<Option<[Arc<Texture>; 6]>> = Mutex::new(None);

/// One of the Aether mod's textures, read the first time one is asked for: the mod's own from
/// `pets/aether`, or a plain sheet of the animal's color.
pub fn sheet(sheet: Sheet) -> Arc<Texture> {
    let mut sheets = SHEETS.lock().unwrap_or_else(|e| e.into_inner());
    sheets.get_or_insert_with(|| {
        Sheet::ALL.map(|sheet| {
            // Tests draw the plain sheets: they do not read the player's data folder.
            let path = folder().join("aether").join(sheet.file());
            let bytes = (!cfg!(test)).then(|| crate::fs::read(&path).ok()).flatten();
            match bytes.as_deref().map(wide_texture) {
                Some(Ok(texture)) => texture,
                Some(Err(error)) => {
                    eprintln!("Pet texture skipped ({}): {error:#}", path.display());
                    plain(sheet.color())
                }
                None => plain(sheet.color()),
            }
        })
    })[sheet as usize]
        .clone()
}

/// A 64 by 32 sheet of one color, a little darker in a scatter of its pixels.
fn plain([r, g, b]: [u8; 3]) -> Arc<Texture> {
    let image = image::RgbaImage::from_fn(64, 32, |x, y| {
        let shade = if (x * 7 + y * 13) % 5 == 0 { 9 } else { 10 };
        let dim = |c: u8| (u16::from(c) * shade / 10) as u8;
        image::Rgba([dim(r), dim(g), dim(b), 255])
    });
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a sheet made here can be written");
    Texture::from_png(&png).expect("a sheet made here can be read")
}

/// Forgets the textures, so files added to the folder show.
#[cfg(not(target_arch = "wasm32"))]
fn reload_textures() {
    *TEXTURES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *SHEETS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    dragon::forget();
    rabbit::forget();
    parrot::forget();
    upright::forget();
}

fn load_textures() -> [Arc<Texture>; 5] {
    // Tests draw the coats made here: they neither read nor fill the player's data folder.
    if cfg!(test) {
        return Coat::ALL.map(drawn);
    }
    let folder = folder().join("cat");
    #[cfg(not(target_arch = "wasm32"))]
    if Coat::MOJANG
        .iter()
        .any(|coat| !folder.join(coat.file()).is_file())
    {
        discover(&self::folder());
    }
    Coat::ALL.map(|coat| {
        let path = folder.join(coat.file());
        let Ok(bytes) = crate::fs::read(&path) else {
            return drawn(coat);
        };
        wide_texture(&bytes).unwrap_or_else(|error| {
            eprintln!("Pet texture skipped ({}): {error:#}", path.display());
            drawn(coat)
        })
    })
}

/// A model's texture from a PNG: a sheet 64 by 32 or a multiple of it, as ModelOcelot's and
/// Beta's own are.
fn wide_texture(bytes: &[u8]) -> Result<Arc<Texture>> {
    let (width, height) =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .context("not a PNG")?;
    ensure!(
        width >= 64 && width == height * 2,
        "a pet's texture is twice as wide as it is high (64 by 32); this is {width} by {height}"
    );
    Texture::from_png(bytes)
}

/// A plain coat for when the game's own texture is not there: each of ModelOcelot's boxes in
/// the coat's colors, with eyes, a nose and the coat's markings.
fn drawn(coat: Coat) -> Arc<Texture> {
    use image::{Rgba, RgbaImage};
    let [fur, marking, muzzle, socks, tail, eyes] = match coat {
        Coat::Chonks => return chonks(),
        Coat::Ocelot => [
            [226, 186, 84],
            [98, 66, 30],
            [246, 234, 202],
            [226, 186, 84],
            [98, 66, 30],
            [78, 150, 62],
        ],
        Coat::Tuxedo => [
            [34, 34, 38],
            [20, 20, 22],
            [240, 240, 240],
            [240, 240, 240],
            [34, 34, 38],
            [222, 200, 64],
        ],
        Coat::Tabby => [
            [226, 140, 52],
            [172, 92, 30],
            [250, 236, 214],
            [226, 140, 52],
            [172, 92, 30],
            [92, 160, 72],
        ],
        Coat::Siamese => [
            [234, 222, 198],
            [88, 64, 52],
            [88, 64, 52],
            [88, 64, 52],
            [88, 64, 52],
            [92, 150, 222],
        ],
    };
    let mut image = RgbaImage::new(64, 32);
    let mut fill = |x: u32, y: u32, w: u32, h: u32, [r, g, b]: [u8; 3]| {
        for y in y..y + h {
            for x in x..x + w {
                image.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
    };
    // A box unfolded on the sheet is twice its width and depth across, its depth and height
    // down. The boxes: head, nose, ears, body, both halves of the tail, a back and a front leg.
    for (index, [u, v, w, h, d]) in [
        [0, 0, 5, 4, 5],
        [0, 24, 3, 2, 2],
        [0, 10, 1, 1, 2],
        [6, 10, 1, 1, 2],
        [20, 0, 4, 16, 6],
        [0, 15, 1, 8, 1],
        [4, 15, 1, 8, 1],
        [8, 13, 2, 6, 2],
        [40, 0, 2, 10, 2],
    ]
    .into_iter()
    .enumerate()
    {
        let color = match index {
            1 => muzzle,
            2 | 3 => marking,
            6 => tail,
            _ => fur,
        };
        fill(u, v, 2 * (w + d), d + h, color);
        match index {
            // The body lies along its box's height: bands across the tabby, spots on the ocelot.
            4 => {
                for y in v..v + d + h {
                    for x in u..u + 2 * (w + d) {
                        let marked = match coat {
                            Coat::Tabby => y % 4 == 0,
                            Coat::Ocelot => (x * 7 + y * 13) % 11 == 0,
                            _ => false,
                        };
                        if marked {
                            fill(x, y, 1, 1, marking);
                        }
                    }
                }
            }
            // Paws: the last two rows of a leg's sides.
            7 | 8 => fill(u, v + d + h - 2, 2 * (w + d), 2, socks),
            _ => {}
        }
    }
    // The face is the head's front, five by four at (5, 5); the nose's front is at (2, 26).
    fill(5, 6, 1, 1, eyes);
    fill(9, 6, 1, 1, eyes);
    fill(3, 26, 1, 1, [226, 140, 150]);
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a coat made here can be written");
    Texture::from_png(&png).expect("a coat made here can be read")
}

/// Mr Chonks's coat, on ModelOcelot's sheet: white, with blobs of ginger on his back that
/// run down his flanks; a white head, ginger over the top of it and down to his green eyes,
/// with a white blaze between; ginger ears; and a tail in rings of ginger and white. It is
/// Oxide's own, drawn here pixel by pixel.
fn chonks() -> Arc<Texture> {
    use image::{Rgba, RgbaImage};
    const WHITE: [u8; 3] = [247, 245, 240];
    const CREAM: [u8; 3] = [234, 230, 222];
    const GINGER: [u8; 3] = [224, 136, 50];
    const RUST: [u8; 3] = [193, 106, 36];
    const GREEN: [u8; 3] = [88, 198, 76];
    const PINK: [u8; 3] = [236, 150, 160];
    let mut image = RgbaImage::new(64, 32);
    // White fur has a little cream in it and ginger a little rust, in a scatter.
    let shade = |x: u32, y: u32, ginger: bool| {
        let darker = (x * 5 + y * 11).is_multiple_of(7);
        match (ginger, darker) {
            (false, false) => WHITE,
            (false, true) => CREAM,
            (true, false) => GINGER,
            (true, true) => RUST,
        }
    };
    let mut put = |x: u32, y: u32, [r, g, b]: [u8; 3]| image.put_pixel(x, y, Rgba([r, g, b, 255]));
    // Every box white first: head, nose, ears, body, both halves of the tail, a back and a
    // front leg. Unfolded, a box is twice its width and depth across, its depth and height
    // down.
    for [u, v, w, h, d] in [
        [0, 0, 5, 4, 5],
        [0, 24, 3, 2, 2],
        [0, 10, 1, 1, 2],
        [6, 10, 1, 1, 2],
        [20, 0, 4, 16, 6],
        [0, 15, 1, 8, 1],
        [4, 15, 1, 8, 1],
        [8, 13, 2, 6, 2],
        [40, 0, 2, 10, 2],
    ] {
        for y in v..v + d + h {
            for x in u..u + 2 * (w + d) {
                put(x, y, shade(x, y, false));
            }
        }
    }
    // Ginger, as `[left, top, width, height]` on the sheet.
    let ginger: &[[u32; 4]] = &[
        // The top of his head, five square at (5, 0), its last row over his brow: two blobs
        // with the blaze between them.
        [5, 1, 2, 4],
        [8, 0, 2, 5],
        [7, 0, 1, 2],
        // His face, five by four at (5, 5): the blobs come down beside the blaze to his
        // eyes, which are the outermost of the second row.
        [5, 5, 2, 1],
        [8, 5, 2, 1],
        [6, 6, 1, 1],
        [8, 6, 1, 1],
        // The sides of his head, at (0, 5) and (10, 5): the blobs wrap a little way round.
        [2, 5, 3, 1],
        [4, 6, 1, 1],
        [10, 5, 3, 1],
        [10, 6, 1, 1],
        // The back of his head, at (15, 5).
        [16, 5, 3, 2],
        // His ears, whole.
        [0, 10, 6, 3],
        [6, 10, 6, 3],
        // His back is the body's far face, four by sixteen at (36, 6), from his shoulders
        // down to his tail: a small blob at one shoulder and another behind his middle on
        // the other side.
        [36, 8, 2, 3],
        [38, 15, 2, 4],
        [37, 16, 1, 2],
        // The flanks at (20, 6) and (30, 6), six by sixteen: the back is their outer edge,
        // and each blob runs a little way down from it.
        [34, 8, 2, 2],
        [20, 15, 2, 3],
        // His rump, four by six at (30, 0), round the root of his tail.
        [31, 2, 2, 3],
        // The tail's two halves, at (0, 15) and (4, 15): rings two long, ginger first, and
        // a ginger tip.
        [0, 16, 4, 2],
        [0, 20, 4, 2],
        [4, 16, 4, 2],
        [4, 20, 4, 2],
        [4, 15, 4, 1],
    ];
    for &[left, top, width, height] in ginger {
        for y in top..top + height {
            for x in left..left + width {
                put(x, y, shade(x, y, true));
            }
        }
    }
    // His eyes, and his nose on the muzzle's front, three by two at (2, 26).
    put(5, 6, GREEN);
    put(9, 6, GREEN);
    put(3, 26, PINK);
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a coat made here can be written");
    Texture::from_png(&png).expect("a coat made here can be read")
}

/// Copies the pets' textures out of an archive into the data folder, and has them read again:
/// the cats', the rabbits' and the dragon's from a Minecraft jar (release 1.2 or later; the
/// rabbits are in 1.8 and later) or a resource pack, the Aether animals' from the Aether mod's
/// ZIP or a jar it was put into. Returns how many it had.
#[cfg(not(target_arch = "wasm32"))]
pub fn import_textures(source: &std::path::Path) -> Result<usize> {
    let count = import_into(source, &folder())?;
    reload_textures();
    Ok(count)
}

/// Whether a file is a texture of its kind: a dragon's sheet and a parrot's are square,
/// Herobrine's is a player's skin, and the others' are twice as wide as they are high.
#[cfg(not(target_arch = "wasm32"))]
fn valid_texture(kind: &str, bytes: &[u8]) -> Result<()> {
    match kind {
        "dragon" => dragon::check(bytes).map(|_| ()),
        "parrot" => parrot::check(bytes).map(|_| ()),
        "herobrine" => upright::check_skin(bytes).map(|_| ()),
        _ => wide_texture(bytes).map(|_| ()),
    }
}

/// Where a jar or a resource pack keeps one of the enderman's textures: release 1.6 and later,
/// then 1.0 to 1.5.
#[cfg(not(target_arch = "wasm32"))]
fn enderman_archive_names(file: &str) -> [String; 2] {
    [
        format!("assets/minecraft/textures/entity/enderman/{file}"),
        format!("mob/{file}"),
    ]
}

/// Where a jar or a resource pack keeps one of the dragon's textures: release 1.6 and later,
/// then 1.0 to 1.5.
#[cfg(not(target_arch = "wasm32"))]
fn dragon_archive_names(file: &str) -> [String; 2] {
    let old = if file == "dragon.png" {
        "ender.png"
    } else {
        "ender_eyes.png"
    };
    [
        format!("assets/minecraft/textures/entity/enderdragon/{file}"),
        format!("mob/enderdragon/{old}"),
    ]
}

/// Where a jar or a resource pack keeps a rabbit's texture; there has only ever been the one
/// place.
#[cfg(not(target_arch = "wasm32"))]
fn rabbit_archive_names(file: &str) -> [String; 2] {
    let name = format!("assets/minecraft/textures/entity/rabbit/{file}");
    [name.clone(), name]
}

/// `import_textures` into `folder`: the cats' into its `cat`, the Aether animals' into its
/// `aether`, the dragon's into its `dragon`, the rabbits' into its `rabbit`, the enderman's
/// into its `enderman`. Herobrine's skin is in no jar.
#[cfg(not(target_arch = "wasm32"))]
fn import_into(source: &std::path::Path, folder: &std::path::Path) -> Result<usize> {
    use std::io::Read;
    let file = std::fs::File::open(source)
        .with_context(|| format!("Could not open {}", source.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{} is not a jar or a ZIP", source.display()))?;
    let wanted = Coat::MOJANG
        .map(|coat| ("cat", coat.file(), coat.archive_names()))
        .into_iter()
        .chain(Sheet::ALL.map(|sheet| ("aether", sheet.file(), sheet.archive_names())))
        .chain(dragon::FILES.map(|file| ("dragon", file, dragon_archive_names(file))))
        .chain(Fur::ALL.map(|fur| ("rabbit", fur.file(), rabbit_archive_names(fur.file()))))
        .chain(upright::ENDERMAN_FILES.map(|file| ("enderman", file, enderman_archive_names(file))))
        .chain(Plumage::ALL.map(|plumage| {
            // There has only ever been the one place for a parrot's.
            let name = format!("assets/minecraft/textures/entity/parrot/{}", plumage.file());
            ("parrot", plumage.file(), [name.clone(), name])
        }));
    let mut found = 0;
    for (kind, file, names) in wanted {
        for name in names {
            let Ok(entry) = archive.by_name(&name) else {
                continue;
            };
            let mut bytes = Vec::new();
            // A sheet is a few kilobytes; nothing much larger is one.
            if entry.take(4 << 20).read_to_end(&mut bytes).is_err()
                || valid_texture(kind, &bytes).is_err()
            {
                continue;
            }
            let folder = folder.join(kind);
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join(file), bytes)?;
            found += 1;
            break;
        }
    }
    ensure!(
        found > 0,
        "{} has no pet textures: the cats' and the dragon's are in Minecraft 1.2 and later, the rabbits' in 1.8 and later, the Aether animals' in the Aether mod",
        source.display()
    );
    Ok(found)
}

/// Whether a launcher's version is a release from 1.2 to 1.13: one with the cats as they were
/// drawn before 1.14 painted them again.
#[cfg(not(target_arch = "wasm32"))]
fn classic_version(name: &str) -> bool {
    name.strip_prefix("1.")
        .and_then(|rest| rest.split('.').next())
        .and_then(|minor| minor.parse::<u32>().ok())
        .is_some_and(|minor| (2..=13).contains(&minor))
}

/// Looks for the textures in the versions the Minecraft launcher has installed, and copies
/// them from the first that has every coat: a release with the older cats if there is one.
#[cfg(not(target_arch = "wasm32"))]
fn discover(pets: &std::path::Path) {
    let home = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let games = [
        home("APPDATA").map(|path| path.join(".minecraft")),
        home("HOME").map(|path| path.join(".minecraft")),
        home("HOME").map(|path| path.join("Library/Application Support/minecraft")),
    ];
    let mut jars: Vec<(bool, PathBuf)> = games
        .into_iter()
        .flatten()
        .filter_map(|game| std::fs::read_dir(game.join("versions")).ok())
        .flat_map(|entries| entries.flatten())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let jar = entry.path().join(format!("{name}.jar"));
            jar.is_file().then(|| (!classic_version(&name), jar))
        })
        .collect();
    jars.sort();
    for (_, jar) in jars {
        if import_into(&jar, pets).is_ok_and(|count| count >= Coat::MOJANG.len()) {
            println!("Pet textures: copied from {}", jar.display());
            return;
        }
    }
}

/// The pet's id among its own entities.
pub const ID: i32 = 1;
const TICK: Duration = Duration::from_millis(50);
/// EntityOcelot's movement speed; its follow task walks at 1.0 times it.
const SPEED: f64 = 0.3;
/// EntityOcelot.updateAITick: a cat moving at 0.6 sneaks, one at 1.33 sprints.
const SNEAK: f64 = 0.6;
const SPRINT: f64 = 1.33;
/// EntityLiving's stepHeight: what is walked up without a jump.
const STEP: f64 = 0.5;
/// How far the owner gets before the pet comes after them, and how near it then comes. A tamed
/// cat's own are 10 and 5 blocks; a pet that is only for show keeps closer.
const FOLLOW_FROM: f64 = 3.5;
const FOLLOW_TO: f64 = 2.;
/// How far behind it starts to run, and how near it must be again to stop running.
const RUN_FROM: f64 = 7.;
const RUN_TO: f64 = 4.5;
/// EntityAIFollowOwner: 12 blocks behind, it appears beside the owner.
const TELEPORT: f64 = 12.;
/// A rabbit's hop and its bound: how fast it leaves the ground, along and up, in blocks a
/// tick, and the ticks it then stays on the ground before the next.
const HOP: (f64, f64, u8) = (0.5, 0.2, 1);
const HOP_FAR: (f64, f64, u8) = (0.8, 0.3, 0);
/// Ticks without getting anywhere before it appears beside the owner, and ticks at rest
/// before it sits.
const STUCK: u32 = 60;
const SIT_AFTER: u32 = 120;

/// The mini ghast's size against the 16-pixel block its model is made in (Beta's ghast is 4.5),
/// grown and young.
pub const GHAST_SCALE: (f32, f32) = (0.6, 0.4);
/// How far over its owner's feet a pet that flies keeps, how far it bobs about that, and how
/// far to their side it keeps: beside their shoulder, never over their head.
const HOVER: f64 = 1.3;
const BOB: f64 = 0.15;
const KEEP: f64 = 1.75;

/// What a pet follows: the local player.
#[derive(Clone, Copy, Debug)]
pub struct Owner {
    pub feet: DVec3,
    pub sneaking: bool,
    /// There is music for them to hear: a record in a jukebox nearby, or the game's own.
    pub music: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gait {
    Rest,
    Sneak,
    Walk,
    Sprint,
}

/// The pet in the world: where it is and what it is doing, ticked 20 times a second.
#[derive(Debug)]
struct Body {
    position: DVec3,
    velocity: DVec3,
    /// Where it looks, as Minecraft turns: radians, 0 toward +Z, and pitch down.
    yaw: f32,
    pitch: f32,
    grounded: bool,
    /// The last move ran into something at its sides.
    blocked: bool,
    gait: Gait,
    sitting: bool,
    /// A parrot's: it has come down beside its owner to dance to the music.
    dancing: bool,
    resting: u32,
    stuck: u32,
    /// Ticks on the ground before a rabbit's next hop.
    pause: u8,
    /// Where the entity that draws it was last sent.
    sent: DVec3,
}

/// The local player's pet and the entities that draw it.
#[derive(Default)]
pub struct Companion {
    pub entities: Entities,
    body: Option<Body>,
    /// When the next tick is due.
    tick: Option<Instant>,
    /// The portal particles an enderman has given off since the game last took them
    /// (`take_particles`): where each ends, and how far from there it starts.
    particles: Vec<(DVec3, DVec3)>,
    /// What the particles' places are drawn from.
    chance: u64,
}

/// An enderman's particles that wait to be taken: more than a few ticks' worth are not kept.
const PARTICLES_KEPT: usize = 64;

fn bounds(position: DVec3, half: f64, height: f64) -> BoundingBox {
    BoundingBox {
        min: position - DVec3::new(half, 0., half),
        max: position + DVec3::new(half, height, half),
    }
}

/// The blocks' boxes a move through `region` may touch.
fn obstacles(terrain: &Terrain, region: BoundingBox) -> Vec<BoundingBox> {
    let min = region.min.floor().as_ivec3() - IVec3::ONE;
    let max = region.max.floor().as_ivec3() + IVec3::ONE;
    let mut boxes = Vec::new();
    for x in min.x..=max.x {
        for y in min.y.max(0)..=max.y.min(127) {
            for z in min.z..=max.z {
                boxes.extend(terrain.collision(IVec3::new(x, y, z)));
            }
        }
    }
    boxes
}

/// The yaw that looks along `direction`.
fn yaw_toward(direction: DVec3) -> f32 {
    (direction.z.atan2(direction.x) - std::f64::consts::FRAC_PI_2) as f32
}

/// Somewhere to stand beside the owner, nearest first: within two blocks and a block up or
/// down, on a floor, clear of blocks and liquid. EntityAIFollowOwner looks the same way, so an
/// owner in the air has no such place. One that flies needs no floor, only room.
fn spot_near(
    terrain: &Terrain,
    feet: DVec3,
    half: f64,
    height: f64,
    flying: bool,
) -> Option<DVec3> {
    let base = feet.floor().as_ivec3();
    let mut best: Option<(i32, DVec3)> = None;
    for dx in -2..=2_i32 {
        for dz in -2..=2_i32 {
            if dx == 0 && dz == 0 {
                continue;
            }
            for dy in [0, -1, 1] {
                let cell = base + IVec3::new(dx, dy, dz);
                let rank = (dx * dx + dz * dz) * 4 + dy.abs();
                if best.is_some_and(|(least, _)| least <= rank) {
                    continue;
                }
                // The floor: the top of what is under the cell, a slab's or a whole block's.
                let floor = terrain
                    .collision(cell - IVec3::Y)
                    .map(|b| b.max.y)
                    .fold(f64::NEG_INFINITY, f64::max);
                let level = f64::from(cell.y);
                if !flying && (floor < level - STEP - 1e-6 || floor > level + 1e-6) {
                    continue;
                }
                let floor = if flying { level } else { floor };
                let position = DVec3::new(f64::from(cell.x) + 0.5, floor, f64::from(cell.z) + 0.5);
                let bb = bounds(position, half, height);
                if terrain.area_loaded(bb.min, bb.max)
                    && (flying || !crate::movement_environment::any_liquid(terrain, bb))
                    && !obstacles(terrain, bb).iter().any(|b| b.intersects(bb))
                {
                    best = Some((rank, position));
                }
            }
        }
    }
    best.map(|(_, position)| position)
}

impl Body {
    fn new(position: DVec3, owner: Owner) -> Self {
        Self {
            position,
            // A tick of gravity already, so that its first move finds the floor it is on.
            velocity: DVec3::NEG_Y * 0.08,
            yaw: yaw_toward(owner.feet - position),
            pitch: 0.,
            grounded: true,
            blocked: false,
            gait: Gait::Rest,
            sitting: false,
            dancing: false,
            resting: 0,
            stuck: 0,
            pause: 0,
            sent: position,
        }
    }

    /// One tick. Returns whether it appeared somewhere else rather than moving there.
    /// The tick of a pet that flies: no ground under it and no gravity. Its place is beside its
    /// owner, `KEEP` to their side at the height of their shoulder: it is drawn to that from
    /// further out and pushed back to it from nearer in, and it brakes as it arrives, so that
    /// it neither flies into its owner nor comes to rest over their head.
    fn fly(&mut self, pet: Pet, young: bool, owner: Owner, terrain: &Terrain) -> bool {
        let (half, height) = pet.size(young);
        let bb = bounds(self.position, half, height);
        let loaded = terrain.area_loaded(bb.min - DVec3::ONE, bb.max + DVec3::ONE);
        // A parrot at rest beside an owner who hears music comes down to their feet, where it
        // dances, as EntityParrot does by a jukebox; it flies up again to follow them, or when
        // the music stops.
        self.dancing = pet.dances() && owner.music && self.gait == Gait::Rest;
        let hover = owner.feet + DVec3::Y * if self.dancing { 0. } else { HOVER };
        let to_owner = hover - self.position;
        let distance = to_owner.length();
        if !loaded || distance > TELEPORT || self.stuck > STUCK {
            if let Some(spot) = spot_near(terrain, hover, half, height, true) {
                *self = Self::new(spot, owner);
                return true;
            }
            if !loaded {
                return false;
            }
            self.stuck = 0;
        }
        let across = to_owner.x.hypot(to_owner.z);
        // How far outside its place it is; inside it, less than nothing.
        let error = across - KEEP;
        let follow = error
            > if self.gait == Gait::Rest {
                FOLLOW_FROM - KEEP
            } else {
                0.25
            };
        self.gait = if !follow {
            Gait::Rest
        } else if distance > RUN_FROM || (self.gait == Gait::Sprint && distance > RUN_TO) {
            Gait::Sprint
        } else {
            Gait::Walk
        };
        // Its age, which the bob goes by.
        self.resting = self.resting.wrapping_add(1);
        let turn = if follow { 30_f32 } else { 10. }.to_radians();
        self.yaw += shortest_turn(self.yaw, yaw_toward(to_owner)).clamp(-turn, turn);
        self.pitch = 0.;
        // The way to its owner; right over or under them, the way it faces.
        let inward = if across > 1e-3 {
            DVec3::new(to_owner.x, 0., to_owner.z) / across
        } else {
            let yaw = f64::from(self.yaw);
            DVec3::new(-yaw.sin(), 0., yaw.cos())
        };
        // It is pulled as a weight on a spring is, no harder than lets it keep up with a
        // walking owner, or catch up when it is far behind; it is pushed away harder than
        // that, as fast as an owner walks into it.
        let limit = if self.gait == Gait::Sprint {
            0.04
        } else {
            0.022
        };
        let pull = if error < 0. {
            error * 0.15
        } else {
            error * 0.02
        };
        self.velocity += inward * pull.clamp(-0.08, limit);
        // It is drawn toward its height the same way, and over what stops it.
        let bob = if self.dancing {
            0.
        } else {
            (f64::from(self.resting) * 0.1).sin() * BOB
        };
        self.velocity.y += ((to_owner.y + bob) * 0.02).clamp(-0.03, 0.03);
        if follow && self.blocked {
            self.velocity.y += 0.03;
        }
        let delta = self.velocity;
        let boxes = obstacles(terrain, bb.expand(delta));
        let (_, moved) = crate::player::clip(bb, delta, &boxes);
        self.position += moved;
        self.blocked = moved.x != delta.x || moved.z != delta.z;
        self.grounded = false;
        for axis in 0..3 {
            if moved[axis] != delta[axis] {
                self.velocity[axis] = 0.;
            }
        }
        // The air slows it as it slows EntityFlying, by 0.91; near its place it brakes.
        let drag = if error < 1.5 { 0.8 } else { 0.91 };
        self.velocity *= DVec3::new(drag, 0.91, drag);
        self.stuck = if follow && moved.length() < 0.01 {
            self.stuck + 1
        } else {
            0
        };
        false
    }

    fn tick(&mut self, pet: Pet, young: bool, owner: Owner, terrain: &Terrain) -> bool {
        if pet.flies() {
            return self.fly(pet, young, owner, terrain);
        }
        let (half, height) = pet.size(young);
        let cat = matches!(pet, Pet::Cat(_));
        let bb = bounds(self.position, half, height);
        let loaded = terrain.area_loaded(bb.min - DVec3::ONE, bb.max + DVec3::ONE);
        let to_owner = owner.feet - self.position;
        let distance = to_owner.length();
        if !loaded || distance > TELEPORT || self.position.y < -8. || self.stuck > STUCK {
            if let Some(spot) = spot_near(terrain, owner.feet, half, height, false) {
                *self = Self::new(spot, owner);
                return true;
            }
            // Nowhere beside the owner yet: it waits where the world has not arrived, and
            // keeps walking otherwise.
            if !loaded {
                return false;
            }
            self.stuck = 0;
        }
        let wet = crate::movement_environment::water_current(terrain, bb).0;
        let follow = distance
            > if self.gait == Gait::Rest {
                FOLLOW_FROM
            } else {
                FOLLOW_TO
            };
        self.gait = if !follow {
            Gait::Rest
        } else if distance > RUN_FROM || (self.gait == Gait::Sprint && distance > RUN_TO) {
            Gait::Sprint
        } else if owner.sneaking && cat {
            Gait::Sneak
        } else {
            Gait::Walk
        };
        if follow || wet || !self.grounded {
            self.sitting = false;
            self.resting = 0;
        } else {
            self.resting += 1;
            self.sitting |= cat && self.resting > SIT_AFTER;
        }
        // It looks at its owner, and so along its way: EntityMoveHelper turns a mob 30 degrees
        // a tick, EntityAIWatchClosest's look 10.
        let turn = if follow { 30_f32 } else { 10. }.to_radians();
        self.yaw += shortest_turn(self.yaw, yaw_toward(to_owner)).clamp(-turn, turn);
        // The owner's eyes from its own, no further up or down than getVerticalFaceSpeed's 40.
        let rise = to_owner.y + 1.62 - height * 0.8;
        let pitch = -(rise.atan2(to_owner.x.hypot(to_owner.z)) as f32);
        self.pitch += (pitch.clamp(-40_f32.to_radians(), 40_f32.to_radians()) - self.pitch) * 0.3;

        // EntityLiving.moveEntityWithHeading, with the block under it as slippery as most.
        let friction = if self.grounded { 0.6 * 0.91 } else { 0.91 };
        let along = DVec3::new(to_owner.x, 0., to_owner.z).normalize_or_zero();
        if pet.hops() && !wet {
            // EntityRabbit does not walk: from the ground it leaps the way it is going, and
            // what carries it there is that leap. A hop is EnumMoveType's HOP, a fifth of a
            // block a tick upward; left behind, it bounds further and at once, and with its
            // way barred it leaps half a block a tick, as getJumpUpwardsMotion has it leap
            // at what is above it.
            if follow && self.grounded {
                if self.pause > 0 {
                    self.pause -= 1;
                } else {
                    let (out, up, pause) = if self.gait == Gait::Sprint {
                        HOP_FAR
                    } else {
                        HOP
                    };
                    self.velocity = along * out;
                    self.velocity.y = if self.blocked { 0.5 } else { up };
                    self.pause = pause;
                }
            }
        } else if follow {
            let speed = SPEED
                * match self.gait {
                    Gait::Sneak => SNEAK,
                    Gait::Sprint => SPRINT,
                    _ => 1.,
                };
            // moveFlying: its own speed on the ground, jumpMovementFactor in the air and in water.
            let push = if self.grounded && !wet { speed } else { 0.02 };
            self.velocity += along * speed * push;
        }
        if wet {
            // EntityAISwimming keeps its head up.
            self.velocity.y += 0.04;
        } else if !pet.hops() && self.grounded && follow && self.blocked {
            // EntityLiving.jump; a rabbit's hops are its jumps.
            self.velocity.y = 0.42;
        }
        let delta = self.velocity;
        let boxes = obstacles(terrain, bb.expand(delta).expand(DVec3::Y * STEP));
        let (_, mut moved) = crate::player::clip(bb, delta, &boxes);
        // Entity.moveEntity: stopped at its sides while on the ground, it tries again half a
        // block higher, which takes it up a slab or a stair.
        if (moved.x != delta.x || moved.z != delta.z)
            && (self.grounded || (delta.y < 0. && moved.y != delta.y))
        {
            let (raised, up) = crate::player::clip(bb, DVec3::new(delta.x, STEP, delta.z), &boxes);
            let (_, down) = crate::player::clip(raised, DVec3::NEG_Y * STEP, &boxes);
            let stepped = up + down;
            if stepped.x.hypot(stepped.z) > moved.x.hypot(moved.z) {
                moved = stepped;
            }
        }
        self.position += moved;
        self.blocked = moved.x != delta.x || moved.z != delta.z;
        self.grounded = delta.y < 0. && moved.y != delta.y;
        for axis in 0..3 {
            if moved[axis] != delta[axis] {
                self.velocity[axis] = 0.;
            }
        }
        if wet {
            self.velocity *= 0.8;
            self.velocity.y -= 0.02;
        } else {
            self.velocity.y = (self.velocity.y - 0.08) * 0.98;
            // EntityChicken.onLivingUpdate: it flutters down.
            if pet.floats() && !self.grounded && self.velocity.y < 0. {
                self.velocity.y *= 0.6;
            }
            self.velocity.x *= friction;
            self.velocity.z *= friction;
        }
        self.stuck = if follow && moved.x.hypot(moved.z) < 0.01 {
            self.stuck + 1
        } else {
            0
        };
        false
    }

    /// The entity's metadata, as release 1.6.4's DataWatcher has it: 12 is the age (a young
    /// animal's is not 0). A cat's 0 holds the sneaking (2) and sprinting (8) flags, its 16
    /// sitting (1) and tamed (4), its 18 the coat. The others' 16 is Beta's own: a sheep's is
    /// its wool, white and unshorn.
    fn metadata(&self, pet: Pet, young: bool) -> Metadata {
        let gait = match self.gait {
            Gait::Sneak => 2,
            Gait::Sprint => 8,
            _ => 0,
        };
        pet.metadata(young, gait, self.sitting || self.dancing)
    }
}

impl Companion {
    /// A mini player does as its owner does: it plays the emote they are playing, begun when
    /// theirs began, so that the two keep time, and stops when they stop. No other pet plays
    /// one.
    pub fn mirror_emote(&mut self, pet: Pet, emote: Option<&crate::emote::Playing>) {
        if let Some(entity) = self.entities.tracked.get_mut(&ID) {
            entity.emote = emote.filter(|_| pet == Pet::MiniPlayer).cloned();
        }
    }

    /// Takes the pet out of the world, as when the player leaves it or arrives in another.
    pub fn clear(&mut self) {
        if self.body.take().is_some() {
            self.entities.clear();
        }
        self.tick = None;
        self.particles.clear();
    }

    /// The portal particles the pet gave off since this was last asked, for the game to
    /// draw: each one's end and its start from there, as World.spawnParticle takes a
    /// "portal" particle's place and motion.
    pub fn take_particles(&mut self) -> Vec<(DVec3, DVec3)> {
        std::mem::take(&mut self.particles)
    }

    /// A number from 0 up to 1, as Random.nextDouble gives one.
    fn chance(&mut self) -> f64 {
        // SplitMix64: any state will do, and the pet's particles need no better.
        self.chance = self.chance.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.chance;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// EntityEnderman.onLivingUpdate's two portal particles a tick: each ends somewhere in
    /// the enderman's box, a quarter of a block lower, and starts up to a block off to the
    /// side and up to one above. A mini enderman's are as much nearer as it is smaller.
    fn enderman_particles(&mut self, position: DVec3, young: bool) {
        let (half, height) = Pet::Enderman.size(young);
        let width = half * 2.;
        let scale = height / 2.9;
        for _ in 0..2 {
            let end = position
                + DVec3::new(
                    (self.chance() - 0.5) * width,
                    self.chance() * height - 0.25 * scale,
                    (self.chance() - 0.5) * width,
                );
            let start = DVec3::new(
                (self.chance() - 0.5) * 2.,
                -self.chance(),
                (self.chance() - 0.5) * 2.,
            ) * scale;
            if self.particles.len() < PARTICLES_KEPT {
                self.particles.push((end, start));
            }
        }
    }

    /// Each frame: the pet's ticks that are due, then the entity that draws it. Without a pet,
    /// an owner or a world there is none.
    pub fn update(
        &mut self,
        pet: Pet,
        young: bool,
        owner: Option<Owner>,
        terrain: Option<&Terrain>,
        now: Instant,
    ) {
        let (Some(mob), Some(owner), Some(terrain)) = (pet.mob(), owner, terrain) else {
            self.clear();
            return;
        };
        let mut tick = self.tick.unwrap_or(now);
        // After a pause it carries on from now: it does not make up the time.
        if now.saturating_duration_since(tick) > TICK * 10 {
            tick = now;
        }
        while tick <= now {
            self.step(pet, mob, young, owner, terrain, tick);
            tick += TICK;
        }
        self.tick = Some(tick);
        self.entities.advance(now, terrain);
        // Its splashes and its end are nobody's business yet.
        self.entities.water_entries.clear();
        self.entities.death_bursts.clear();
    }

    fn step(
        &mut self,
        pet: Pet,
        mob: u8,
        young: bool,
        owner: Owner,
        terrain: &Terrain,
        now: Instant,
    ) {
        let appeared = match &mut self.body {
            Some(body) => body.tick(pet, young, owner, terrain),
            None => {
                let (half, height) = pet.size(young);
                let flying = pet.flies();
                let near = owner.feet + DVec3::Y * if flying { HOVER } else { 0. };
                let Some(spot) = spot_near(terrain, near, half, height, flying) else {
                    return;
                };
                self.body = Some(Body::new(spot, owner));
                true
            }
        };
        if pet == Pet::Enderman
            && let Some(position) = self.body.as_ref().map(|body| body.position)
        {
            self.enderman_particles(position, young);
        }
        let Some(body) = &mut self.body else {
            return;
        };
        // The entity that draws it is this animal still: the choice may have changed.
        let same = self
            .entities
            .tracked
            .get(&ID)
            .is_some_and(|entity| matches!(entity.kind, Kind::Mob(id) if id == mob));
        let update = if appeared || !same {
            // A new entity: one that is moved would glide all the way there.
            self.entities.clear();
            Update::Spawn {
                id: ID,
                kind: Kind::Mob(mob),
                position: body.position,
                yaw: body.yaw,
                pitch: body.pitch,
                metadata: Metadata::new(),
            }
        } else {
            Update::Relative {
                id: ID,
                delta: body.position - body.sent,
                look: Some((body.yaw, body.pitch)),
            }
        };
        body.sent = body.position;
        let values = body.metadata(pet, young);
        for update in [update, Update::Metadata { id: ID, values }] {
            self.entities
                .apply(update, now)
                .expect("a pet is one entity");
        }
    }
}

#[cfg(test)]
mod tests;
