//! Beta 1.7.3 sound decisions, checked against RetroMCP and the Java oracle.
use crate::{biome::JavaRandom, terrain::Terrain};
use glam::{DVec3, IVec3};
use std::sync::OnceLock;

/// Release 1.8.9's SoundCategory, in its order: what each slider of Music & Sound Options
/// turns down. Master turns down all of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Master,
    Music,
    Records,
    Weather,
    Blocks,
    Hostile,
    Neutral,
    Players,
    Ambient,
}
impl Category {
    pub const ALL: [Self; 9] = [
        Self::Master,
        Self::Music,
        Self::Records,
        Self::Weather,
        Self::Blocks,
        Self::Hostile,
        Self::Neutral,
        Self::Players,
        Self::Ambient,
    ];
    /// SoundCategory.getCategoryName, under which the options file keeps its volume.
    pub fn key(self) -> &'static str {
        match self {
            Self::Master => "volume_master",
            Self::Music => "volume_music",
            Self::Records => "volume_record",
            Self::Weather => "volume_weather",
            Self::Blocks => "volume_block",
            Self::Hostile => "volume_hostile",
            Self::Neutral => "volume_neutral",
            Self::Players => "volume_player",
            Self::Ambient => "volume_ambient",
        }
    }
    /// `soundCategory.*` in 1.8.9's en_US.lang.
    pub fn label(self) -> &'static str {
        match self {
            Self::Master => "Master Volume",
            Self::Music => "Music",
            Self::Records => "Jukebox/Noteblocks",
            Self::Weather => "Weather",
            Self::Blocks => "Blocks",
            Self::Hostile => "Hostile Creatures",
            Self::Neutral => "Friendly Creatures",
            Self::Players => "Players",
            Self::Ambient => "Ambient/Environment",
        }
    }
    /// The category 1.8.9's sounds.json gives the sound Beta calls `name`. Footsteps are
    /// among the friendly creatures there. A sound it does not have answers to Master alone.
    pub fn of(name: &str) -> Self {
        let (group, rest) = name.split_once('.').unwrap_or((name, ""));
        match group {
            "ambient" if rest.starts_with("weather.") => Self::Weather,
            "ambient" | "fireworks" => Self::Ambient,
            "music" => Self::Music,
            "note" | "records" => Self::Records,
            "dig" | "fire" | "liquid" | "tile" => Self::Blocks,
            "portal" if rest == "travel" => Self::Players,
            "portal" => Self::Blocks,
            "step" | "pet" => Self::Neutral,
            "damage" => Self::Players,
            "minecart" if rest == "inside" => Self::Players,
            "minecart" => Self::Neutral,
            "mob" => {
                const FRIENDLY: [&str; 11] = [
                    "bat",
                    "cat",
                    "chicken",
                    "cow",
                    "horse",
                    "irongolem",
                    "pig",
                    "rabbit",
                    "sheep",
                    "villager",
                    "wolf",
                ];
                if FRIENDLY.iter().any(|mob| rest.starts_with(mob)) {
                    Self::Neutral
                } else {
                    Self::Hostile
                }
            }
            "random" => match rest {
                "break" | "burp" | "drink" | "eat" | "hurt" | "levelup" | "orb" | "pop"
                | "splash" | "successful_hit" => Self::Players,
                "bow" | "bowhit" | "drr" => Self::Neutral,
                // Clicks, doors, chests, anvils, fizzing, glass, fuses and explosions.
                _ => Self::Blocks,
            },
            _ => Self::Master,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub name: String,
    pub category: Category,
    pub volume: f32,
    pub pitch: f32,
    pub position: DVec3,
}
impl Sound {
    pub fn new(name: &str, volume: f32, pitch: f32, position: DVec3) -> Self {
        Self {
            name: name.into(),
            category: Category::of(name),
            volume,
            pitch,
            position,
        }
    }
    /// The sound under another category than its name's, where 1.8.9 has a sound of its own
    /// for what Beta uses a shared one for.
    pub fn of(self, category: Category) -> Self {
        Self { category, ..self }
    }
}

#[derive(Clone, Copy)]
pub enum BlockEvent {
    Hit,
    Place,
    Break,
    Step,
    Land,
}
pub fn water_entry(entry: crate::visual_effects::WaterEntry, random: &mut JavaRandom) -> Sound {
    let v = entry.velocity;
    let volume = ((v.x * v.x * f64::from(0.2_f32) + v.y * v.y + v.z * v.z * f64::from(0.2_f32))
        .sqrt() as f32
        * 0.2)
        .min(1.);
    let pitch = 1. + (random.float() - random.float()) * 0.4;
    Sound::new("random.splash", volume, pitch, entry.position)
}

fn data() -> &'static serde_json::Value {
    static DATA: OnceLock<serde_json::Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../data/beta-sounds.json")).unwrap()
    })
}

pub fn block(id: u8, event: BlockEvent, position: DVec3) -> Option<Sound> {
    // StepSound.stepSoundDir of the game's newer blocks: glass alone breaks with a sound that
    // is not its step's.
    let late = crate::late::one(id).then(|| match id {
        crate::late::GLASS_PANE | crate::late::END_PORTAL_FRAME => Some("random.glass"),
        _ => None,
    });
    let b = data()["blocks"]
        .as_array()?
        .iter()
        .find(|b| b["id"].as_u64() == Some(u64::from(id)));
    if b.is_none() && late.is_none() {
        return None;
    }
    let registered = crate::registry::block(id)?;
    let volume = registered.volume;
    let pitch = registered.pitch;
    let (key, volume, pitch) = match event {
        BlockEvent::Hit => ("step", (volume + 1.) / 8., pitch * 0.5),
        BlockEvent::Place => ("step", (volume + 1.) / 2., pitch * 0.8),
        BlockEvent::Break => ("break", (volume + 1.) / 2., pitch * 0.8),
        BlockEvent::Step => ("step", volume * 0.15, pitch),
        BlockEvent::Land => ("step", volume * 0.5, pitch * 0.75),
    };
    let name = if key == "step" {
        &registered.sound
    } else if let Some(broken) = late {
        broken.unwrap_or(&registered.sound)
    } else {
        b?[key].as_str()?
    };
    let sound = Sound::new(name, volume, pitch, position);
    Some(match event {
        // 1.8.9 plays `dig.*` for these, which are the blocks', and as Beta does `step.*`
        // for the others.
        BlockEvent::Place | BlockEvent::Break => sound.of(Category::Blocks),
        BlockEvent::Hit | BlockEvent::Step | BlockEvent::Land => sound,
    })
}

pub fn entity(
    kind: &crate::entities::Kind,
    status: u8,
    position: DVec3,
    random: &mut JavaRandom,
) -> Option<Sound> {
    let key = match status {
        0 => "living",
        2 => "hurt",
        3 => "death",
        _ => return None,
    };
    let (name, volume) = match kind {
        crate::entities::Kind::Player(_) if status != 0 => ("random.hurt", 1.),
        crate::entities::Kind::Mob(id) => {
            let e = data()["entities"]
                .as_array()?
                .iter()
                .find(|e| e["id"].as_u64() == Some(u64::from(*id)))?;
            (e[key].as_str()?, e["volume"].as_f64()? as f32)
        }
        _ => return None,
    };
    let sound = Sound::new(
        name,
        volume,
        (random.float() - random.float()) * 0.2 + 1.,
        position,
    );
    Some(match kind {
        // A giant is hurt with the player's sound.
        crate::entities::Kind::Mob(50..=57 | 61 | 62) => sound.of(Category::Hostile),
        _ => sound,
    })
}

/// EntityCreeper swelling: the fuse's sound as 1.8.9 has it for a creeper, `creeper.primed`.
pub fn creeper_fuse(position: DVec3) -> Sound {
    Sound::new("random.fuse", 1., 0.5, position).of(Category::Hostile)
}

pub fn walking_block(terrain: &Terrain, feet: DVec3) -> u8 {
    let cell = (feet - DVec3::Y * f64::from(0.2_f32)).floor().as_ivec3();
    let id = if terrain.block(cell - IVec3::Y) == crate::block::FENCE {
        crate::block::FENCE
    } else {
        terrain.block(cell)
    };
    if id == 0 {
        return 0;
    }
    if terrain.block(cell + IVec3::Y) == crate::block::SNOW {
        return crate::block::SNOW;
    }
    id
}

pub fn placement(item: u16, id: u8, position: DVec3) -> Option<Sound> {
    // ItemBlock and ItemReed play placement sounds. ItemDoor, ItemBed,
    // ItemSign, ItemSeeds and ItemRedstone do not in Beta 1.7.3.
    // The brewing stand and the cauldron are ItemReeds too.
    if matches!(item, 1..=255 | 338 | 354 | 356)
        || crate::late::known()
            && matches!(item, crate::late::BREWING_STAND_ITEM | crate::late::CAULDRON_ITEM)
    {
        block(id, BlockEvent::Place, position + DVec3::splat(0.5))
    } else {
        None
    }
}

pub fn effect(id: i32, pos: IVec3, random: &mut JavaRandom) -> Option<Sound> {
    let center = pos.as_dvec3() + DVec3::splat(0.5);
    Some(match id {
        1000 => Sound::new("random.click", 1., 1., pos.as_dvec3()),
        1001 => Sound::new("random.click", 1., 1.2, pos.as_dvec3()),
        1002 => Sound::new("random.bow", 1., 1.2, pos.as_dvec3()),
        1003 => Sound::new(
            if random.int(2) == 0 {
                "random.door_open"
            } else {
                "random.door_close"
            },
            1.,
            random.float() * 0.1 + 0.9,
            center,
        ),
        1004 => Sound::new(
            "random.fizz",
            0.5,
            2.6 + (random.float() - random.float()) * 0.8,
            center,
        ),
        // A potion breaking, of Release 1.0. No server of Beta's sends this.
        2002 if crate::late::known() => {
            Sound::new("random.glass", 1., random.float() * 0.1 + 0.9, center)
        }
        _ => return None,
    })
}

pub fn activate(terrain: &Terrain, pos: IVec3, random: &mut JavaRandom) -> Option<Sound> {
    let (id, meta) = terrain.block_state(pos);
    let target = match id {
        crate::block::WOOD_DOOR if meta & 8 != 0 => {
            if terrain.block(pos - IVec3::Y) != id {
                return None;
            }
            pos - IVec3::Y
        }
        crate::block::WOOD_DOOR | crate::block::TRAPDOOR => pos,
        _ => return None,
    };
    effect(1003, target, random)
}

pub fn note(instrument: u8, note: u8, position: DVec3) -> Option<Sound> {
    if note > 24 {
        return None;
    }
    let name = match instrument {
        1 => "note.bd",
        2 => "note.snare",
        3 => "note.hat",
        4 => "note.bassattack",
        _ => "note.harp",
    };
    Some(Sound::new(
        name,
        3.,
        2_f64.powf((f64::from(note) - 12.) / 12.) as f32,
        position,
    ))
}

pub fn projectile(
    item: u16,
    has_arrow: bool,
    position: DVec3,
    random: &mut JavaRandom,
) -> Option<Sound> {
    let (volume, base_pitch) = match item {
        261 if has_arrow => (1., 1.),
        332 | 344 => (0.5, 0.4),
        _ => return None,
    };
    Some(Sound::new(
        "random.bow",
        volume,
        base_pitch / (random.float() * 0.4 + 0.8),
        position,
    ))
}

pub fn fire_ignite(terrain: &Terrain, pos: IVec3, random: &mut JavaRandom) -> Option<Sound> {
    // ItemFlintAndSteel.onItemUse: only air on the clicked face plays the ignition sound.
    (terrain.block(pos) == crate::block::AIR).then(|| {
        Sound::new(
            "fire.ignite",
            1.,
            random.float() * 0.4 + 0.8,
            pos.as_dvec3() + DVec3::splat(0.5),
        )
    })
}

pub fn gain(volume: f32, distance: f32) -> f32 {
    volume.min(1.) * (1. - distance / (16. * volume.max(1.))).clamp(0., 1.)
}

#[cfg(test)]
mod tests;
