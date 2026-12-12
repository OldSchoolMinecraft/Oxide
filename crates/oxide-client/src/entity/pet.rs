//! Pets: an animal that keeps the local player company.
//!
//! The first is the cat, as release 1.6.4 has it: EntityOcelot's four coats, its size and its
//! speeds, drawn by `entity_mesh` as ModelOcelot and RenderOcelot draw it. The others are
//! Beta's own farm animals: a pig, a sheep, a cow and a chicken. A pet is this client's own: it
//! is chosen under Options > Oxide Settings and no server moves it. It is an ordinary tracked
//! entity all the same, moved through the updates a server's entities are moved through.
//!
//! In singleplayer there is always the pet that was chosen. On a server there is one only for
//! a player who holds `oxide.pets` (`PERMISSION`), which a Hydra server alone can grant: the
//! client tells that server which pet it is (`Pet::number`, in its status), the server tells
//! the other players' clients, and each of them draws the pet beside its owner (`others`).
//! This client also tells where the pet is and what it is doing as that changes, and the
//! others draw it there, so that everyone sees the same pet in the same place (`sync`). A
//! client that is told nothing of where a pet is has it follow its owner on its own, as this
//! one has its own follow.
//!
//! A pet follows its owner as a tamed cat does (EntityAIFollowOwner): it walks after them,
//! runs when they get ahead, swims, jumps up a block and, left far behind or stuck, appears
//! beside them again. A cat creeps along beside a sneaking owner and sits beside one who stays
//! put. A young pet is drawn as release 1.6.4's models draw a young animal.
//!
//! Beside an owner who stays, it does not only look at them: now and then it looks at a mob or
//! another player nearby, as EntityAIWatchClosest has a mob look, or away at nothing, as
//! EntityAILookIdle has it (`Body::look`). It takes a stroll or two about them as well, and
//! then settles down, a cat on its haunches, until its owner goes far enough to be followed.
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
//! An animal can be patted: a sneaking player's right click on it with an empty hand, one's
//! own or another player's (`Pet::pattable`, `Companion::reached`, `Companion::patted`). The
//! two that are people, the mini player and Herobrine, are not. A patted pet looks at whoever
//! patted it, hearts rise about it as they do about an animal in love, and one that Beta has
//! a sound for makes it. Some make more of it: a cat sits with its head on one side, a rabbit
//! hops where it is, a parrot comes down and dances, a chicken beats its wings, and a
//! sheepuff and an aerbunny puff up (`Body::patted`, `PATTED_DATA`). No server is told of a
//! pat: the other players see the arm swing, and what one's own pet does of itself (it sits,
//! hops or dances where their clients are told it does), but not the hearts.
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

pub mod cem;
pub mod dog;
#[cfg(not(target_arch = "wasm32"))]
mod download;
pub mod dragon;
pub mod ghast;
pub mod others;
pub mod parrot;
pub mod rabbit;
pub mod sounds;
pub mod sync;
pub mod upright;
#[cfg(not(target_arch = "wasm32"))]
pub use download::start as download_textures;
pub use others::{Others, Theirs};
use parrot::Plumage;
use rabbit::Fur;

/// The permission a player needs on a server for there to be a pet with them, and for the
/// other players to see it. Singleplayer asks for none.
pub const PERMISSION: &str = "oxide.pets";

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
/// A dog, which is a resource pack's model and textures (`dog`): its entity's 18 is its skin.
pub const DOG: u8 = 166;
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
    /// Mr Chonks: white with blobs of ginger, a ginger and white striped tail and yellow
    /// eyes, in a coat of Oxide's own (`chonks`), on a broader body than any other cat's.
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

    /// The texture's file name, as RenderOcelot names it. Mr Chonks's is in no jar: it is
    /// Oxide's own, and `pets.zip` brings it with the others'.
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
    /// A dog of the Better Dogs pack's, by its skin's number there (`dog`): there are dogs
    /// only where that pack has been brought in, and as many as it has skins.
    Dog(u8),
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
            Self::Dog(skin) => dog::intern(format!("dog_{skin}")),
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

    /// A dog is kept by its skin's number, whether or not the pack is there to draw it: the
    /// choice outlasts the pack's being taken away and brought back. A build without dogs
    /// (`dog::ENABLED`) reads one as no pet.
    pub fn from_key(key: &str) -> Self {
        Self::CYCLE
            .into_iter()
            .find(|pet| pet.key() == key)
            .or_else(|| Self::dog_of_key(key, dog::ENABLED))
            .unwrap_or_default()
    }

    /// The dog an options file's key names (`dog_17`), where there are dogs.
    fn dog_of_key(key: &str, dogs: bool) -> Option<Self> {
        let skin = key.strip_prefix("dog_")?.parse().ok()?;
        (dogs && (1..=dog::MAX_SKIN).contains(&skin)).then_some(Self::Dog(skin))
    }

    /// The dog a status's number is (100 to 250), where there are dogs.
    fn dog_of_number(number: u8, dogs: bool) -> Option<Self> {
        (dogs && (100..100 + dog::MAX_SKIN).contains(&number)).then(|| Self::Dog(number - 99))
    }

    /// The pet's number in the status a Hydra server passes on to the other players, where 0
    /// is no pet. A number stays its pet's for good, for clients of different versions meet:
    /// a new pet takes one that was never used, and each kind's are kept together with room
    /// to grow (a cat's from 1, a rabbit's from 32, a parrot's from 48, a dog's from 100).
    pub fn number(self) -> u8 {
        match self {
            Self::None => 0,
            // The pack's skins are numbered from 1; one past what a status holds is no pet,
            // and nor is any in a build without dogs.
            Self::Dog(skin) if dog::ENABLED && (1..=dog::MAX_SKIN).contains(&skin) => 99 + skin,
            Self::Dog(_) => 0,
            Self::Cat(coat) => 1 + coat as u8,
            Self::Pig => 16,
            Self::Sheep => 17,
            Self::Cow => 18,
            Self::Chicken => 19,
            Self::Rabbit(fur) => 32 + fur as u8,
            Self::Parrot(plumage) => 48 + plumage as u8,
            Self::MiniPlayer => 64,
            Self::Herobrine => 65,
            Self::Enderman => 66,
            Self::Ghast => 67,
            Self::Phyg => 68,
            Self::FlyingCow => 69,
            Self::Sheepuff => 70,
            Self::Aerbunny => 71,
            Self::EnderDragon => 72,
            Self::RedDragon => 73,
        }
    }

    /// The pet a number is; none for one this client does not know, a later client's, and
    /// for a dog in a build without dogs.
    pub fn from_number(number: u8) -> Self {
        if let Some(dog) = Self::dog_of_number(number, dog::ENABLED) {
            return dog;
        }
        Self::CYCLE
            .into_iter()
            .find(|pet| pet.number() == number)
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
            Self::Dog(skin) => dog::label(skin),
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

    /// Every choice, in the order the Pets screen shows them: none first, and last the dogs,
    /// where the pack they are drawn from is there (`dog::choices`).
    pub fn choices() -> Vec<Self> {
        let dogs = dog::choices().into_iter().map(Self::Dog);
        Self::CYCLE.into_iter().chain(dogs).collect()
    }

    /// Whether two are the one kind of pet: the same animal, whatever its coat, fur, plumage
    /// or breed.
    pub fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// One of each kind, none first: the Pets screen's grid. A cat, a rabbit, a parrot and a
    /// dog stand for all of theirs.
    pub fn kinds() -> Vec<Self> {
        let mut kinds: Vec<Self> = Vec::new();
        for pet in Self::choices() {
            if !kinds.iter().any(|kind| kind.same_kind(pet)) {
                kinds.push(pet);
            }
        }
        kinds
    }

    /// Every choice of this one's kind: a cat's coats, a rabbit's furs, a parrot's plumages,
    /// a dog's breeds and their skins, and of the others itself alone.
    pub fn variants(self) -> Vec<Self> {
        Self::choices()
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
            Self::Dog(_) => "Dog",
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
            // A dog's 18 is its skin in the pack, and its 16 is 1 while it sits.
            Self::Dog(skin) => {
                return Metadata::from([
                    (0, 0),
                    (12, u8::from(young)),
                    (16, u8::from(sitting)),
                    (18, skin),
                ]);
            }
            Self::Rabbit(fur) => {
                return Metadata::from([(0, 0), (12, u8::from(young)), (16, 0), (18, fur as u8)]);
            }
            // A mini ghast's 16 is 1 while it is a happy ghast. (Beta's own ghast's is 1 while
            // it charges a fireball, which a pet never does.)
            Self::Ghast => {
                return Metadata::from([
                    (0, 0),
                    (12, u8::from(young)),
                    (16, u8::from(sitting)),
                    (18, 0),
                ]);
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
            Self::Dog(_) => DOG,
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

    /// Whether it is patted with a sneaking player's right click of an empty hand: every
    /// animal but a parrot, which is on the wing and not to be handled. The two that are
    /// people, the mini player and Herobrine, are not patted either.
    pub fn pattable(self) -> bool {
        !matches!(
            self,
            Self::None | Self::MiniPlayer | Self::Herobrine | Self::Parrot(_)
        )
    }

    /// What it says when it is patted, how loud and how high (`Voice`, before its pitch is
    /// shaken). Most say Beta's own sound for the animal, as loud as EntityLiving's
    /// getSoundVolume has it, the young and the mini pitched up as a young animal is. Beta
    /// has no cat or enderman to make a sound: those two say a later Minecraft's, a purr and
    /// an enderman's idle, which are the pets' own sounds (`sounds`) and are heard only where
    /// they have been brought in. So is a happy ghast's, which a patted mini ghast is; without
    /// it, it moans as Beta's ghast does. The rest say nothing.
    fn voice(self, young: bool) -> Option<Voice> {
        let up = |mini: bool| if young || mini { 1.5 } else { 1. };
        let beta = |name, volume, mini| Voice {
            name,
            volume,
            pitch: up(mini),
            fallback: None,
        };
        Some(match self {
            Self::Pig => beta("mob.pig", 1., false),
            Self::Phyg => beta("mob.pig", 1., true),
            Self::Sheep | Self::Sheepuff => beta("mob.sheep", 1., false),
            Self::Cow => beta("mob.cow", 0.4, false),
            Self::FlyingCow => beta("mob.cow", 0.4, true),
            Self::Chicken => beta("mob.chicken", 1., false),
            // EntityWolf's own, as loud as it has it: a tamed wolf that is well pants.
            Self::Dog(_) => beta("mob.wolf.panting", 0.4, false),
            // EntityCat purrs at six tenths; a kitten higher.
            Self::Cat(_) => beta(sounds::CAT_PURR, 0.6, false),
            // An enderman a quarter the height has a voice to match.
            Self::Enderman => beta(sounds::ENDERMAN_IDLE, 0.6, true),
            // A ghast is heard across the Nether; a mini one beside its owner is not. A
            // young one is a ghastling, with a ghastling's voice.
            Self::Ghast => Voice {
                name: if young {
                    sounds::GHASTLING
                } else {
                    sounds::HAPPY_GHAST
                },
                volume: 0.5,
                pitch: if young { 1. } else { 1.2 },
                fallback: Some(("mob.ghast.moan", 1.5)),
            },
            _ => return None,
        })
    }

    /// Whether it sits down beside an owner who stays, and to be patted: a cat and a dog.
    fn sits(self) -> bool {
        matches!(self, Self::Cat(_) | Self::Dog(_))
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
            // EntityWolf.setSize in the releases the pack is made for.
            Self::Dog(_) => (0.6, 0.85),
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
            // A wolf's ears; the breeds are a little over and under it. A young one's head
            // is as large, five pixels lower.
            Self::Dog(_) => (15., 10.),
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
    dog::forget();
    sounds::changed();
}

fn load_textures() -> [Arc<Texture>; 5] {
    // Tests draw the coats made here, and Mr Chonks in the one painted for him: they neither
    // read nor fill the player's data folder.
    if cfg!(test) {
        return Coat::ALL.map(standby);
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
            return standby(coat);
        };
        wide_texture(&bytes).unwrap_or_else(|error| {
            eprintln!("Pet texture skipped ({}): {error:#}", path.display());
            standby(coat)
        })
    })
}

/// The coat a cat wears while its file is not there: a plain one. Where nothing is downloaded,
/// in tests and on the web, Mr Chonks keeps the coat painted for him.
fn standby(coat: Coat) -> Arc<Texture> {
    #[cfg(any(test, target_arch = "wasm32"))]
    if coat == Coat::Chonks {
        return chonks();
    }
    drawn(coat)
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

/// Whether a pixel of the plain Mr Chonks's body is in one of his ginger blobs, each three
/// pixels square: one on either flank and two on his back, none on his belly.
fn blob(x: u32, y: u32) -> bool {
    [(22, 10), (33, 15), (38, 8), (37, 17)]
        .iter()
        .any(|&(bx, by)| x.abs_diff(bx) <= 1 && y.abs_diff(by) <= 1)
}

/// A plain coat for when the game's own texture is not there: each of ModelOcelot's boxes in
/// the coat's colors, with eyes, a nose and the coat's markings.
fn drawn(coat: Coat) -> Arc<Texture> {
    use image::{Rgba, RgbaImage};
    let [fur, marking, muzzle, socks, tail, eyes] = match coat {
        // White, with ginger ears, blobs and tail tip.
        Coat::Chonks => [
            [246, 244, 238],
            [222, 134, 52],
            [250, 248, 244],
            [246, 244, 238],
            [222, 134, 52],
            [222, 200, 64],
        ],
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
            // The body lies along its box's height: bands across the tabby, spots on the ocelot,
            // a few blobs on Mr Chonks.
            4 => {
                for y in v..v + d + h {
                    for x in u..u + 2 * (w + d) {
                        let marked = match coat {
                            Coat::Tabby => y % 4 == 0,
                            Coat::Ocelot => (x * 7 + y * 13) % 11 == 0,
                            Coat::Chonks => blob(x, y),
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

/// Mr Chonks's coat, on ModelOcelot's sheet: white, with a few blobs of ginger on his back
/// and flanks; a white head, ginger over the top of it and down to his yellow eyes, with a
/// white blaze between; and a tail in rings of ginger and white. It is Oxide's own, painted
/// by hand (`assets/pets/mr_chonks.png`), and `pets.zip` brings it with the other pets'
/// textures: it is part of the client only where `standby` wants it.
#[cfg(any(test, target_arch = "wasm32"))]
fn chonks() -> Arc<Texture> {
    wide_texture(include_bytes!("../../../../assets/pets/mr_chonks.png"))
        .expect("Mr Chonks's coat is a cat's sheet")
}

/// Copies the pets' textures out of an archive into the data folder, and has them read again:
/// the cats', the rabbits' and the dragon's from a Minecraft jar (release 1.2 or later; the
/// rabbits are in 1.8 and later) or a resource pack, the Aether animals' from the Aether mod's
/// ZIP or a jar it was put into. Returns how many it had.
///
/// The dogs are brought in here too, from the Better Dogs pack's folder or its ZIP
/// (`dog::import`): its model and its skins, which are its author's and are neither in the
/// source tree nor downloaded.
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
        // What is filed with the pets' textures and is not one: a pet's sound.
        _ if kind.starts_with(sounds::FOLDER) => sounds::check(bytes),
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
    // A pack of dogs has none of the other pets' textures, and may be a folder. A build
    // without dogs (`dog::ENABLED`) brings none in.
    let dogs = if dog::ENABLED {
        dog::import(source, folder)?
    } else {
        0
    };
    if dogs > 0 || source.is_dir() {
        ensure!(
            dog::ENABLED,
            "{} is a folder: pet textures are read from a JAR or a ZIP",
            source.display()
        );
        ensure!(
            dogs > 0,
            "{} has no dogs: a folder is read as the Better Dogs pack's, with its wolf.jem under assets/minecraft/optifine/cem",
            source.display()
        );
        return Ok(dogs);
    }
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
    // The pets' sounds are in no jar: a launcher keeps them beside it, with its other
    // assets.
    let mut found = sounds::import_beside(source, folder);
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
/// The ticks it looks at its owner on coming to rest beside them, and each time it looks at
/// them again; EntityAIWatchClosest's 40 to 80 at a mob or another player, who must be within
/// its 8 blocks; and EntityAILookIdle's 20 to 40 away at nothing.
const WATCH_FIRST: u32 = 40;
const WATCH_OWNER: (u32, u32) = (60, 160);
const WATCH: (u32, u32) = (40, 80);
const LOOK_IDLE: (u32, u32) = (20, 40);
const SIGHT: f64 = 8.;
/// The strolls a pet takes beside an owner who stays before it settles down, the ticks it
/// waits before each, and the ticks one may take before it is given up.
const STROLLS: (u32, u32) = (1, 3);
const STROLL_AFTER: (u32, u32) = (100, 240);
const STROLL_FOR: u32 = 80;
/// How far from its owner a stroll takes it: never so far that it must come after them.
const STROLL_NEAR: (f64, f64) = (1.2, 2.6);
/// A stroll's pace against a walk's, and a rabbit's hop on one: half the hop it follows in,
/// and a longer wait on the ground after it.
const AMBLE: f64 = 0.7;
const HOP_SHORT: (f64, f64, u8) = (0.25, 0.2, 8);
/// The ticks one that flies takes around its owner to another side of them, and how hard it
/// is pushed that way each tick.
const FLIT: (u32, u32) = (30, 70);
const FLIT_PUSH: f64 = 0.012;
/// The ticks a patted pet looks at whoever patted it, stays where it is for them, and makes
/// much of it: a cat and a dog sit with their heads on one side, a chicken beats its wings,
/// and a sheepuff and an aerbunny puff up.
const PATTED: u32 = 60;
/// The ticks a patted mini ghast is a happy ghast: half a minute from its last pat.
const HAPPY: u32 = 600;
/// Where a pet's entity carries that it is being patted, for its model to show: 0 while it
/// is not, and 1 or 2 while it is, the other of the two at each new pat.
pub const PATTED_DATA: u8 = 19;
/// A pat after this long without one is a new one, met with a burst of hearts; one sooner is
/// the same hand still on the pet.
const PAT_AGAIN: Duration = Duration::from_millis(400);
/// EntityAnimal.handleHealthUpdate's seven hearts as an animal falls in love, and the one
/// every ten ticks EntityAnimal.onLivingUpdate gives while it stays so.
const HEARTS: u8 = 7;
const HEART_EVERY: Duration = Duration::from_millis(500);
/// The least time between two of a patted pet's sounds: a hand that is held on it pats it
/// four times a second.
const VOICE_EVERY: Duration = Duration::from_millis(1500);
/// Entity.getCollisionBorderSize: how far outside its box a look still meets it.
const BORDER: f64 = 0.1;

/// The mini ghast's size against the 16-pixel block its model is made in (Beta's ghast is 4.5),
/// grown and young.
pub const GHAST_SCALE: (f32, f32) = (0.6, 0.4);
/// How far over its owner's feet a pet that flies keeps, how far it bobs about that, and how
/// far to their side it keeps: beside their shoulder, never over their head.
const HOVER: f64 = 1.3;
const BOB: f64 = 0.15;
const KEEP: f64 = 1.75;

/// What a pet follows: the local player, or for another player's pet that player.
#[derive(Clone, Copy, Debug)]
pub struct Owner {
    pub feet: DVec3,
    pub sneaking: bool,
    /// There is music for them to hear: a record in a jukebox nearby, or the game's own.
    pub music: bool,
}

/// A mob or a player near enough for a pet to look at: its entity's id and where its eyes are.
pub type Sight = (i32, DVec3);

/// What a patted pet says, for the game to sound where the pet is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub name: &'static str,
    pub volume: f32,
    pub pitch: f32,
    /// What it says instead where `name` is a sound there is no file for, and how high: a
    /// pet's own sound that has not been brought in (`sounds`).
    pub fallback: Option<(&'static str, f32)>,
}

/// What comes of a pat, for the game to show and sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pat {
    /// The hearts that rise about the pet: release 1.6.4's and every later one's seven as the
    /// pat begins, and one now and then while the hand stays on it.
    pub hearts: u8,
    pub voice: Option<Voice>,
}

/// The mobs and the other players within `SIGHT` and a little of `near`, for the pet there to
/// look at: `Companion::sights`. The dying are not looked at.
pub fn sights(entities: &Entities, near: DVec3, now: Instant) -> Vec<Sight> {
    sights_within(entities, near, SIGHT + 4., now)
}

/// The mobs and the other players within `reach` of `near`, where their eyes are.
pub fn sights_within(entities: &Entities, near: DVec3, reach: f64, now: Instant) -> Vec<Sight> {
    let reach = reach * reach;
    entities
        .tracked
        .iter()
        .filter(|(id, entity)| {
            matches!(entity.kind, Kind::Mob(_) | Kind::Player(_))
                && entities.own_id != Some(**id)
                && !entity.dying()
        })
        .filter_map(|(id, entity)| {
            let (position, _) = entity.transform(now);
            if position.distance_squared(near) > reach {
                return None;
            }
            let bounds = crate::targeting::entity_bounds(&entity.kind, entity.byte(16), position)?;
            Some((*id, position + DVec3::Y * bounds.size().y * 0.85))
        })
        .collect()
}

/// Numbers for what a pet does by chance. SplitMix64: any state will do, and a pet's whims
/// and particles need no better.
#[derive(Debug, Default)]
struct Chance(u64);

impl Chance {
    /// A number from 0 up to 1, as Random.nextDouble gives one.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// A whole number from `low` to `high`, either of them too.
    fn between(&mut self, (low, high): (u32, u32)) -> u32 {
        low + (self.next() * f64::from(high - low + 1)) as u32
    }
}

/// What a pet that is going nowhere looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gaze {
    Owner,
    /// A mob or another player: its entity's id.
    Other(i32),
    /// Nothing: the yaw it looks along.
    Away(f32),
}

/// A stroll beside an owner who stays.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stroll {
    /// On foot, to this place.
    To(DVec3),
    /// On the wing, around the owner: 1 one way, -1 the other.
    Around(f64),
}

/// `Rest` is not being after its owner: it stands, sits or strolls.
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
    /// A parrot's: it has come down beside its owner to dance to the music. And a mini
    /// ghast's: it has been patted, and is a happy ghast. Either is what a pet's state calls
    /// dancing (`sync::DANCING`), and its entity's 16.
    dancing: bool,
    /// The ticks a mini ghast is still a happy one (`HAPPY`).
    happy: u32,
    resting: u32,
    stuck: u32,
    /// Ticks on the ground before a rabbit's next hop.
    pause: u8,
    /// What it looks at while it goes nowhere, and the ticks it still does.
    gaze: Gaze,
    gaze_for: u32,
    /// The stroll it is on, and the ticks before it gives that up.
    stroll: Option<Stroll>,
    stroll_for: u32,
    /// The strolls it still takes before it settles down, and the ticks until the next.
    strolls: u8,
    idle: u32,
    /// It did not move in its last tick (`sync::stays`).
    still: bool,
    /// The ticks it still makes much of having been patted (`PATTED`), and how many pats it
    /// has had, for its entity to tell one from the next (`PATTED_DATA`).
    patted: u32,
    pats: u8,
    /// Where the entity that draws it was last sent.
    sent: DVec3,
}

/// A player's pet and the entities that draw it: the local player's, or one of the other
/// players' (`Others`).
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
    chance: Chance,
    /// The mobs and the other players about, for the pet to look at now and then: the game
    /// names them each frame (`sights`).
    pub sights: Vec<Sight>,
    /// What it looks at and where it strolls are drawn from this.
    whim: Chance,
    /// When it was last patted (`PAT_AGAIN`), when hearts last rose from it (`HEART_EVERY`),
    /// and when it last said something to a pat (`VOICE_EVERY`).
    patted: Option<Instant>,
    hearted: Option<Instant>,
    voiced: Option<Instant>,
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

/// The floor a pet at `at` would stand on, if it can stand there: one within a step of where
/// `at` is, with room over it, and no liquid.
fn footing(terrain: &Terrain, at: DVec3, half: f64, height: f64) -> Option<f64> {
    let cell = at.floor().as_ivec3();
    let floor = [cell - IVec3::Y, cell]
        .into_iter()
        .flat_map(|cell| terrain.collision(cell))
        .map(|b| b.max.y)
        .filter(|top| (top - at.y).abs() <= STEP + 1e-6)
        .fold(f64::NEG_INFINITY, f64::max);
    if floor == f64::NEG_INFINITY {
        return None;
    }
    let bb = bounds(DVec3::new(at.x, floor, at.z), half, height);
    (terrain.area_loaded(bb.min, bb.max)
        && !crate::movement_environment::any_liquid(terrain, bb)
        && !obstacles(terrain, bb).iter().any(|b| b.intersects(bb)))
    .then_some(floor)
}

/// Somewhere for a pet at `position` to stroll to: a place `STROLL_NEAR` from its owner and a
/// block or more from itself, with floor all the way there that it can walk without a jump.
/// A few are tried; among walls and holes there may be none.
fn stroll_spot(
    terrain: &Terrain,
    position: DVec3,
    feet: DVec3,
    (half, height): (f64, f64),
    whim: &mut Chance,
) -> Option<DVec3> {
    for _ in 0..4 {
        let angle = whim.next() * std::f64::consts::TAU;
        let reach = STROLL_NEAR.0 + (STROLL_NEAR.1 - STROLL_NEAR.0) * whim.next();
        let way = DVec3::new(
            feet.x + angle.cos() * reach - position.x,
            0.,
            feet.z + angle.sin() * reach - position.z,
        );
        let length = way.length();
        if length < 1. {
            continue;
        }
        let steps = (length * 2.).ceil();
        let mut level = position.y;
        let mut step = 0.;
        let clear = loop {
            if step >= steps {
                break true;
            }
            step += 1.;
            let at = position + way * (step / steps);
            match footing(terrain, DVec3::new(at.x, level, at.z), half, height) {
                Some(floor) => level = floor,
                None => break false,
            }
        };
        if clear {
            let spot = position + way;
            return Some(DVec3::new(spot.x, level, spot.z));
        }
    }
    None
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
            happy: 0,
            resting: 0,
            stuck: 0,
            pause: 0,
            gaze: Gaze::Owner,
            gaze_for: WATCH_FIRST,
            stroll: None,
            stroll_for: 0,
            strolls: 1,
            idle: STROLL_AFTER.1,
            still: false,
            patted: 0,
            pats: 0,
            sent: position,
        }
    }

    /// The pet as it is told to the other players' clients (`sync`).
    fn pose(&self) -> sync::Pose {
        sync::Pose {
            position: self.position,
            yaw: self.yaw,
            pitch: self.pitch,
            sitting: self.sitting,
            sneaking: self.gait == Gait::Sneak,
            sprinting: self.gait == Gait::Sprint,
            dancing: self.dancing,
            still: self.still,
        }
    }

    /// Another player's pet, put where its owner's client has it and doing what it does
    /// there, in place of a tick of its own. True when that is so far from where it was that
    /// it appears there rather than goes there. What it would do on its own waits: left to
    /// itself again, it carries on from here.
    fn lead(&mut self, pose: sync::Pose, owner: Owner) -> bool {
        let leapt = self.position.distance_squared(pose.position) > sync::LEAP * sync::LEAP;
        if leapt {
            *self = Self::new(pose.position, owner);
        }
        self.patted = self.patted.saturating_sub(1);
        self.happy = self.happy.saturating_sub(1);
        self.position = pose.position;
        self.velocity = DVec3::NEG_Y * 0.08;
        self.yaw = pose.yaw;
        self.pitch = pose.pitch;
        self.gait = match pose {
            sync::Pose { sneaking: true, .. } => Gait::Sneak,
            sync::Pose {
                sprinting: true, ..
            } => Gait::Sprint,
            sync::Pose { still: true, .. } => Gait::Rest,
            _ => Gait::Walk,
        };
        self.sitting = pose.sitting;
        self.dancing = pose.dancing;
        self.still = pose.still;
        self.stuck = 0;
        leapt
    }

    /// Where a pet that is going nowhere looks, as a yaw and a pitch to turn to: at its owner
    /// for a while, then perhaps at a mob or another player within `SIGHT`, or away at
    /// nothing, and at its owner again. `eyes` are its own.
    fn look(
        &mut self,
        eyes: DVec3,
        owner: Owner,
        sights: &[Sight],
        whim: &mut Chance,
    ) -> (f32, f32) {
        let seen = |id: i32| {
            sights
                .iter()
                .find(|(other, at)| *other == id && at.distance(eyes) < SIGHT + 2.)
                .map(|(_, at)| *at)
        };
        if self.gaze_for == 0 || matches!(self.gaze, Gaze::Other(id) if seen(id).is_none()) {
            let near: Vec<i32> = sights
                .iter()
                .filter(|(_, at)| (0.5..SIGHT).contains(&at.distance(eyes)))
                .map(|(id, _)| *id)
                .collect();
            // From its owner it mostly looks elsewhere; from elsewhere, mostly back at them.
            let (other, away) = if self.gaze == Gaze::Owner {
                (0.5, 0.8)
            } else {
                (0.25, 0.4)
            };
            let roll = whim.next();
            let (gaze, ticks) = if roll < other && !near.is_empty() {
                let pick = (whim.next() * near.len() as f64) as usize;
                (Gaze::Other(near[pick.min(near.len() - 1)]), WATCH)
            } else if roll < away {
                let yaw = (whim.next() * std::f64::consts::TAU) as f32;
                (Gaze::Away(yaw), LOOK_IDLE)
            } else {
                (Gaze::Owner, WATCH_OWNER)
            };
            self.gaze = gaze;
            self.gaze_for = whim.between(ticks);
        }
        self.gaze_for -= 1;
        let at = match self.gaze {
            // Their eyes.
            Gaze::Owner => owner.feet + DVec3::Y * 1.62,
            Gaze::Other(id) => seen(id).unwrap_or(eyes),
            Gaze::Away(yaw) => return (yaw, 0.),
        };
        let to = at - eyes;
        if to.x.hypot(to.z) < 1e-3 {
            return (self.yaw, self.pitch);
        }
        (yaw_toward(to), -(to.y.atan2(to.x.hypot(to.z)) as f32))
    }

    /// It was patted, by its owner or by the player whose entity is `by`: it looks at them a
    /// while, and a stroll it was on or about to take waits. One that is after its owner
    /// goes on after them, and one that is led is still put where it is told.
    ///
    /// It makes much of it for as long (`PATTED`), each animal in its own way. A cat or a
    /// dog at rest sits down, as a tamed one does when it is told to, and stays sat until it
    /// next has somewhere to go; a rabbit at rest hops where it is; a mini ghast is a happy
    /// ghast for a good while after (`HAPPY`, `fly`). The rest of it is its model's
    /// (`PATTED_DATA`).
    fn patted(&mut self, pet: Pet, by: Option<i32>) {
        self.gaze = by.map_or(Gaze::Owner, Gaze::Other);
        self.gaze_for = PATTED;
        self.stroll = None;
        self.idle = self.idle.max(PATTED);
        self.patted = PATTED;
        self.pats = self.pats.wrapping_add(1);
        if pet == Pet::Ghast {
            self.happy = HAPPY;
        }
        if self.gait == Gait::Rest && self.grounded {
            self.sitting |= pet.sits();
            if pet.hops() {
                self.velocity.y = HOP_SHORT.1;
            }
        }
    }

    /// Following is over: beside its owner again, it has its strolls to take before it
    /// settles down.
    fn arrive(&mut self, whim: &mut Chance) {
        self.strolls = whim.between(STROLLS) as u8;
        self.idle = whim.between(STROLL_AFTER);
    }

    /// Whether the next stroll is to begin this tick: it counts the ticks down to it.
    fn stroll_due(&mut self, whim: &mut Chance) -> bool {
        if self.strolls == 0 {
            return false;
        }
        if self.idle > 0 {
            self.idle -= 1;
            return false;
        }
        self.strolls -= 1;
        self.idle = whim.between(STROLL_AFTER);
        true
    }

    /// One tick. Returns whether it appeared somewhere else rather than moving there.
    /// The tick of a pet that flies: no ground under it and no gravity. Its place is beside its
    /// owner, `KEEP` to their side at the height of their shoulder: it is drawn to that from
    /// further out and pushed back to it from nearer in, and it brakes as it arrives, so that
    /// it neither flies into its owner nor comes to rest over their head.
    fn fly(
        &mut self,
        pet: Pet,
        young: bool,
        owner: Owner,
        terrain: &Terrain,
        sights: &[Sight],
        whim: &mut Chance,
    ) -> bool {
        let (half, height) = pet.size(young);
        let bb = bounds(self.position, half, height);
        let loaded = terrain.area_loaded(bb.min - DVec3::ONE, bb.max + DVec3::ONE);
        // A parrot at rest beside an owner who hears music comes down to their feet, where it
        // dances, as EntityParrot does by a jukebox; it flies up again to follow them, or when
        // the music stops.
        let party = pet.dances() && owner.music && self.gait == Gait::Rest;
        // A patted mini ghast is a happy ghast, where it hovers: what is told of the one is
        // told of the other.
        self.happy = self.happy.saturating_sub(1);
        self.dancing = party || (pet == Pet::Ghast && self.happy > 0);
        let hover = owner.feet + DVec3::Y * if party { 0. } else { HOVER };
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
        let followed = self.gait != Gait::Rest;
        let follow = error > if followed { 0.25 } else { FOLLOW_FROM - KEEP };
        self.gait = if !follow {
            Gait::Rest
        } else if distance > RUN_FROM || (self.gait == Gait::Sprint && distance > RUN_TO) {
            Gait::Sprint
        } else {
            Gait::Walk
        };
        // Its age, which the bob goes by.
        self.resting = self.resting.wrapping_add(1);
        // The way to its owner; right over or under them, the way it faces.
        let inward = if across > 1e-3 {
            DVec3::new(to_owner.x, 0., to_owner.z) / across
        } else {
            let yaw = f64::from(self.yaw);
            DVec3::new(-yaw.sin(), 0., yaw.cos())
        };
        // Beside an owner who stays it flits around them to another side now and then, and
        // after a few of those keeps its place. One that dances stays where it dances.
        if follow || party {
            self.stroll = None;
        } else if followed {
            self.arrive(whim);
        } else if self.stroll.is_some() {
            self.stroll_for = self.stroll_for.saturating_sub(1);
            if self.stroll_for == 0 {
                self.stroll = None;
            }
        } else if self.stroll_due(whim) {
            let side = if whim.next() < 0.5 { -1. } else { 1. };
            self.stroll = Some(Stroll::Around(side));
            self.stroll_for = whim.between(FLIT);
        }
        let around = match self.stroll {
            Some(Stroll::Around(side)) => DVec3::new(-inward.z, 0., inward.x) * side,
            _ => DVec3::ZERO,
        };
        // It looks at its owner while it follows them and along its way while it flits;
        // otherwise where `look` has it look, and it turns there slowly: most of these turn
        // with their whole body. None of them looks up or down.
        let (yaw, turn) = if follow {
            self.gaze = Gaze::Owner;
            self.gaze_for = WATCH_FIRST;
            (yaw_toward(to_owner), 30_f32)
        } else if self.stroll.is_some() {
            (yaw_toward(around), 10.)
        } else {
            let eyes = self.position + DVec3::Y * height * 0.8;
            (self.look(eyes, owner, sights, whim).0, 4.)
        };
        let turn = turn.to_radians();
        self.yaw += shortest_turn(self.yaw, yaw).clamp(-turn, turn);
        self.pitch = 0.;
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
        self.velocity += inward * pull.clamp(-0.08, limit) + around * FLIT_PUSH;
        // It is drawn toward its height the same way, and over what stops it.
        let bob = if party {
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

    fn tick(
        &mut self,
        pet: Pet,
        young: bool,
        owner: Owner,
        terrain: &Terrain,
        sights: &[Sight],
        whim: &mut Chance,
    ) -> bool {
        self.patted = self.patted.saturating_sub(1);
        if pet.flies() {
            return self.fly(pet, young, owner, terrain, sights, whim);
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
        let followed = self.gait != Gait::Rest;
        let follow = distance > if followed { FOLLOW_TO } else { FOLLOW_FROM };
        self.gait = if !follow {
            Gait::Rest
        } else if distance > RUN_FROM || (self.gait == Gait::Sprint && distance > RUN_TO) {
            Gait::Sprint
        } else if owner.sneaking && cat {
            Gait::Sneak
        } else {
            Gait::Walk
        };
        // Beside an owner who stays it takes a stroll now and then, as EntityAIWander has a
        // mob wander, and after a few of those it stays where it is. A stroll is over when it
        // is there, when it has taken too long, and in water.
        if follow {
            self.stroll = None;
        } else if followed {
            self.arrive(whim);
        } else if let Some(Stroll::To(spot)) = self.stroll {
            self.stroll_for = self.stroll_for.saturating_sub(1);
            let left = (spot.x - self.position.x).hypot(spot.z - self.position.z);
            if wet || self.stroll_for == 0 || left < 0.5 {
                self.stroll = None;
            }
        } else if !wet && self.grounded && self.stroll_due(whim) {
            self.stroll = stroll_spot(terrain, self.position, owner.feet, (half, height), whim)
                .map(Stroll::To);
            self.stroll_for = STROLL_FOR;
        }
        // Where it is going: after its owner, or to where it strolls.
        let way = match self.stroll {
            _ if follow => Some(to_owner),
            Some(Stroll::To(spot)) => Some(spot - self.position),
            _ => None,
        };
        if way.is_some() || wet || !self.grounded {
            self.sitting = false;
            self.resting = 0;
        } else {
            self.resting += 1;
            // A cat sits once it has had its strolls, and so does a dog.
            self.sitting |= pet.sits() && self.strolls == 0 && self.resting > SIT_AFTER;
        }
        // It looks at its owner while it follows them, and so along its way, as it looks
        // along the way it strolls: EntityMoveHelper turns a mob 30 degrees a tick,
        // EntityAIWatchClosest's look 10. Going nowhere, it looks where `look` has it look.
        // The owner's eyes are looked at from its own.
        let eyes = self.position + DVec3::Y * height * 0.8;
        let (yaw, pitch, turn) = if follow {
            self.gaze = Gaze::Owner;
            self.gaze_for = WATCH_FIRST;
            let rise = to_owner.y + 1.62 - height * 0.8;
            let pitch = -(rise.atan2(to_owner.x.hypot(to_owner.z)) as f32);
            (yaw_toward(to_owner), pitch, 30_f32)
        } else if let Some(way) = way {
            (yaw_toward(way), 0., 30.)
        } else {
            let (yaw, pitch) = self.look(eyes, owner, sights, whim);
            (yaw, pitch, 10.)
        };
        let turn = turn.to_radians();
        self.yaw += shortest_turn(self.yaw, yaw).clamp(-turn, turn);
        // No further up or down than getVerticalFaceSpeed's 40.
        self.pitch += (pitch.clamp(-40_f32.to_radians(), 40_f32.to_radians()) - self.pitch) * 0.3;

        // EntityLiving.moveEntityWithHeading, with the block under it as slippery as most.
        let friction = if self.grounded { 0.6 * 0.91 } else { 0.91 };
        let along = way.map_or(DVec3::ZERO, |way| {
            DVec3::new(way.x, 0., way.z).normalize_or_zero()
        });
        if pet.hops() && !wet {
            // EntityRabbit does not walk: from the ground it leaps the way it is going, and
            // what carries it there is that leap. A hop is EnumMoveType's HOP, a fifth of a
            // block a tick upward; left behind, it bounds further and at once, and with its
            // way barred it leaps half a block a tick, as getJumpUpwardsMotion has it leap
            // at what is above it. On a stroll its hops are short, and it stops at what bars
            // its way.
            if way.is_some() && self.grounded {
                if self.pause > 0 {
                    self.pause -= 1;
                } else {
                    let (out, up, pause) = if !follow {
                        // No further than where it strolls to: a hop carries it about
                        // three and a third times what it leaves the ground at.
                        let left = way.map_or(0., |way| way.x.hypot(way.z));
                        (HOP_SHORT.0.min(left / 3.3), HOP_SHORT.1, HOP_SHORT.2)
                    } else if self.gait == Gait::Sprint {
                        HOP_FAR
                    } else {
                        HOP
                    };
                    self.velocity = along * out;
                    self.velocity.y = if self.blocked && follow { 0.5 } else { up };
                    self.pause = pause;
                }
            }
        } else if way.is_some() {
            let speed = SPEED
                * match self.gait {
                    Gait::Sneak => SNEAK,
                    Gait::Sprint => SPRINT,
                    _ if !follow => AMBLE,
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
        // A stroll is not worth a jump: what bars its way ends it.
        if self.blocked && !follow {
            self.stroll = None;
        }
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
        // A cat or a dog sits to a pat where it rests, and a mini ghast is a happy one,
        // whatever their owner's client has them do: it moves them, and knows nothing of
        // another player's pat.
        let fond = self.patted > 0;
        let posed = (fond && self.gait == Gait::Rest && pet.sits())
            || (pet == Pet::Ghast && self.happy > 0);
        let mut data = pet.metadata(young, gait, self.sitting || self.dancing || posed);
        data.insert(PATTED_DATA, if fond { 1 + self.pats % 2 } else { 0 });
        data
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

    /// A number from 0 up to 1, for the particles' places.
    fn chance(&mut self) -> f64 {
        self.chance.next()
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

    /// The pet's box where it is drawn now, for a hand to reach it by and for its hearts to
    /// rise over. None while there is no pet.
    pub fn bounds(&self, pet: Pet, young: bool, now: Instant) -> Option<BoundingBox> {
        self.body.as_ref()?;
        let entity = self.entities.tracked.get(&ID)?;
        let (half, height) = pet.size(young);
        Some(bounds(entity.transform(now).0, half, height))
    }

    /// How far along `look` (a unit vector) from `eye` the pet is, if the look meets it
    /// within `reach` and it is one that is patted (`Pet::pattable`). A pet is met as
    /// EntityRenderer.getMouseOver meets an entity: by its box and a little about it.
    pub fn reached(
        &self,
        pet: Pet,
        young: bool,
        (eye, look): (DVec3, DVec3),
        reach: f64,
        now: Instant,
    ) -> Option<f64> {
        if !pet.pattable() {
            return None;
        }
        let bounds = self.bounds(pet, young, now)?.inflate(DVec3::splat(BORDER));
        crate::targeting::ray_box(eye, look, bounds, reach).map(|(distance, _)| distance)
    }

    /// The pet was patted, by its owner or by the player whose entity is `by`: it looks at
    /// them and makes much of it (`Body::patted`). What comes of the pat besides: its hearts,
    /// as an animal's are in every release since 1.0 (a burst as the pat begins, as when an
    /// animal falls in love, and one every half second while the hand stays on it, as while
    /// it stays in love), and what it says, if it is an animal with a sound of its own that
    /// has not just made it. None while there is no pet.
    pub fn patted(&mut self, pet: Pet, young: bool, by: Option<i32>, now: Instant) -> Option<Pat> {
        self.body.as_mut()?.patted(pet, by);
        let within = |last: Option<Instant>, time: Duration| {
            last.is_some_and(|last| now.saturating_duration_since(last) < time)
        };
        let hearts = if !within(self.patted, PAT_AGAIN) {
            HEARTS
        } else {
            u8::from(!within(self.hearted, HEART_EVERY))
        };
        self.patted = Some(now);
        if hearts > 0 {
            self.hearted = Some(now);
        }
        let voice = pet
            .voice(young)
            .filter(|_| !within(self.voiced, VOICE_EVERY))
            .map(|voice| {
                self.voiced = Some(now);
                // EntityLiving.getSoundPitch: a fifth either way about the animal's own.
                let shake = ((self.chance() - self.chance()) * 0.2) as f32;
                Voice {
                    pitch: voice.pitch + shake,
                    fallback: voice.fallback.map(|(name, pitch)| (name, pitch + shake)),
                    ..voice
                }
            });
        Some(Pat { hearts, voice })
    }

    /// The pet as it is now and when its last tick was, for the other players' clients to be
    /// told (`sync::Sender`). None while there is no pet.
    pub fn pose(&self) -> Option<(sync::Pose, Instant)> {
        let (body, next) = (self.body.as_ref()?, self.tick?);
        Some((body.pose(), next.checked_sub(TICK).unwrap_or(next)))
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
        self.advance(pet, young, owner, None, terrain, now);
    }

    /// Each frame, for another player's pet that their client tells of: it is put where
    /// `pose` has it (`sync::Follower::place`) rather than moved here.
    pub fn update_led(
        &mut self,
        pet: Pet,
        young: bool,
        owner: Owner,
        pose: sync::Pose,
        terrain: &Terrain,
        now: Instant,
    ) {
        self.advance(pet, young, Some(owner), Some(pose), Some(terrain), now);
    }

    fn advance(
        &mut self,
        pet: Pet,
        young: bool,
        owner: Option<Owner>,
        led: Option<sync::Pose>,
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
            self.step(pet, mob, young, owner, led, terrain, tick);
            tick += TICK;
        }
        self.tick = Some(tick);
        self.entities.advance(now, terrain);
        // Its splashes and its end are nobody's business yet.
        self.entities.water_entries.clear();
        self.entities.death_bursts.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        pet: Pet,
        mob: u8,
        young: bool,
        owner: Owner,
        led: Option<sync::Pose>,
        terrain: &Terrain,
        now: Instant,
    ) {
        let appeared = match (&mut self.body, led) {
            (Some(body), Some(pose)) => body.lead(pose, owner),
            (Some(body), None) => {
                let from = body.position;
                let appeared = body.tick(pet, young, owner, terrain, &self.sights, &mut self.whim);
                body.still = !appeared && sync::stays(from, body.position);
                appeared
            }
            (None, Some(pose)) => {
                let mut body = Body::new(pose.position, owner);
                body.lead(pose, owner);
                self.body = Some(body);
                true
            }
            (None, None) => {
                let (half, height) = pet.size(young);
                let flying = pet.flies();
                let near = owner.feet + DVec3::Y * if flying { HOVER } else { 0. };
                let Some(spot) = spot_near(terrain, near, half, height, flying) else {
                    return;
                };
                // Where it appears is as good a seed as any for what it then does.
                self.whim.0 ^= spot.x.to_bits() ^ spot.z.to_bits().rotate_left(32);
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
