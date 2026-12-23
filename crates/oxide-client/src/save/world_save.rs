//! Beta world folders: gzip `level.dat` (with the singleplayer player), `session.lock` and
//! McRegion chunks.
//! NBT that Oxide does not use yet (entities, chests, motion, ...) is kept and written back.
use crate::{
    chunk::Chunk,
    inventory::ItemStack,
    nbt::{self, Tag},
    region_file::{self, RegionFile},
    world_tick::Weather,
};
use anyhow::{Context, Result, ensure};
use glam::{DVec3, IVec3};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use web_time::{SystemTime, UNIX_EPOCH};

/// SaveHandler's level directory.
pub struct Save<T = SaveFiles> {
    root: Tag,
    files: T,
}

const OPEN_REGION_LIMIT: usize = 32;
const ABSENT_REGION_LIMIT: usize = 128;

pub struct SaveFiles {
    dir: PathBuf,
    /// Where the open dimension's `region` folder is: the level, or its `DIM-1` for the
    /// Nether (SaveOldDir.getChunkLoader).
    chunks: PathBuf,
    lock: i64,
    regions: BTreeMap<(i32, i32), (RegionFile, u64)>,
    region_access: u64,
    /// Region files found missing, until one is made.
    absent: BTreeSet<(i32, i32)>,
}
pub struct LoadedChunk {
    pub chunk: Arc<Chunk>,
    /// The `Level` compound without the block and light arrays.
    pub extra: Tag,
    pub signs: Vec<(IVec3, [String; 4])>,
}
/// FoodStats of Beta 1.8: how fed the player is. Only a world with hunger changes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Food {
    /// foodLevel, of 20.
    pub level: i32,
    /// foodTickTimer: counts to 80 between the heals of the well fed and the hurts of
    /// the starving.
    pub timer: i32,
    /// foodSaturationLevel, which is spent before the level is.
    pub saturation: f32,
    /// foodExhaustionLevel: every 4 of it costs one of saturation, or of the level.
    pub exhaustion: f32,
}

impl Default for Food {
    /// FoodStats' fields as a new player has them.
    fn default() -> Self {
        Self {
            level: 20,
            timer: 0,
            saturation: 5.,
            exhaustion: 0.,
        }
    }
}

/// EnumAction of Beta 1.8: what holding the use button does with the item in the hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseAction {
    Eat,
    /// Release 1.0's milk, and its potions.
    Drink,
    Bow,
    Block,
}

/// EntityPlayer.itemInUse and itemInUseCount of Beta 1.8: the item the use button is held
/// on. The world's own, never saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemUse {
    pub action: UseAction,
    /// The item and the hotbar slot it is in: another in the hand ends the use.
    pub id: u16,
    pub slot: u8,
    /// The ticks it has been used for.
    pub ticks: i32,
}

/// EntityPlayer's playerLevel, currentXP and totalXP of Release 1.0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Experience {
    pub level: i32,
    /// How far to the next level, from 0 to 1.
    pub progress: f32,
    pub total: i32,
}

pub struct PlayerData {
    pub feet: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub health: i16,
    /// Entity.fire: ticks left burning, or below zero the fire resistance left.
    pub fire: i16,
    /// Window 0 order: crafting 0..4, armor 5..8, storage 9..35, hotbar 36..44.
    pub slots: [Option<ItemStack>; 45],
    /// EntityPlayer.sleeping and sleepTimer (up to 100 asleep, then 100 to 110 waking).
    pub sleeping: bool,
    pub sleep_timer: i16,
    /// playerSpawnCoordinate: the bed slept in last.
    pub spawn_bed: Option<glam::IVec3>,
    /// Entity.dimension: 0, or -1 in the Nether.
    pub dimension: i8,
    /// Entity.fallDistance, air, motion and onGround, as the movement code left them.
    pub fall_distance: f32,
    pub air: i16,
    pub motion: DVec3,
    pub on_ground: bool,
    /// FoodStats, under B's names in the save (foodLevel, foodTickTimer,
    /// foodSaturationLevel, foodExhaustionLevel); a player saved without them is full.
    pub food: Food,
    /// EntityLiving.activePotionsMap, saved as Release 1.0's `ActiveEffects`.
    pub effects: crate::gameplay::effects::Effects,
    /// Saved as Release 1.0 names it (XpLevel, XpP, XpTotal); a player without them has none.
    pub experience: Experience,
    /// The item in use, whether the movement code has the player sprinting, and whether a
    /// hit has just ended the sprint. None is saved.
    pub using: Option<ItemUse>,
    pub sprinting: bool,
    pub sprint_ended: bool,
    raw: Tag,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// GuiCreateWorld: a number is the seed, other text uses String.hashCode, empty is random.
pub fn java_seed(text: &str) -> i64 {
    let random = || crate::biome::JavaRandom::new(now_millis()).long();
    match text.parse::<i64>() {
        _ if text.is_empty() => random(),
        // A seed of zero is left as the random one.
        Ok(0) => random(),
        Ok(seed) => seed,
        Err(_) => i64::from(
            text.encode_utf16()
                .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c))),
        ),
    }
}

/// WorldInfo.updateTagCompound fields for a level that has never been saved.
pub fn create(dir: &Path, name: &str, seed: i64) -> Result<()> {
    ensure!(
        !crate::fs::exists(&dir.join("level.dat")),
        "World already exists"
    );
    crate::fs::create_dir_all(dir)?;
    let data = Tag::Compound(vec![
        ("RandomSeed".into(), Tag::Long(seed)),
        ("SpawnX".into(), Tag::Int(0)),
        ("SpawnY".into(), Tag::Int(64)),
        ("SpawnZ".into(), Tag::Int(0)),
        ("Time".into(), Tag::Long(0)),
        ("SizeOnDisk".into(), Tag::Long(0)),
        ("LastPlayed".into(), Tag::Long(now_millis())),
        ("LevelName".into(), Tag::String(name.into())),
        ("version".into(), Tag::Int(19132)),
        ("rainTime".into(), Tag::Int(0)),
        ("raining".into(), Tag::Byte(0)),
        ("thunderTime".into(), Tag::Int(0)),
        ("thundering".into(), Tag::Byte(0)),
    ]);
    crate::fs::write(
        dir.join("level.dat"),
        nbt::write_gzip(&Tag::Compound(vec![("Data".into(), data)]))?,
    )?;
    Ok(())
}

impl Save {
    /// SaveHandler: reads `level.dat` (falling back to `level.dat_old`) and takes the session lock.
    pub fn open(dir: &Path) -> Result<Self> {
        let read = |name: &str| -> Result<Tag> {
            let root = nbt::read_gzip(&crate::fs::read(dir.join(name))?)?;
            ensure!(root.compound("Data").is_some(), "{name} has no Data");
            Ok(root)
        };
        let root = read("level.dat")
            .or_else(|e| read("level.dat_old").map_err(|_| e))
            .with_context(|| format!("Reading {}", dir.join("level.dat").display()))?;
        let data = root.compound("Data").unwrap();
        // SaveConverterMcRegion: Alpha worlds have no version and must be converted first.
        ensure!(
            data.int("version") != 0,
            "This is an Alpha-format world. Open it once in Java Beta 1.7.3 to convert it."
        );
        ensure!(
            data.int("version") == 19132,
            "Unsupported world version {} (Beta 1.7.3 uses McRegion 19132)",
            data.int("version")
        );
        let lock = now_millis();
        crate::fs::write(dir.join("session.lock"), lock.to_be_bytes()).context("Locking world")?;
        Ok(Self {
            root,
            files: SaveFiles {
                dir: dir.to_path_buf(),
                chunks: dir.to_path_buf(),
                lock,
                regions: BTreeMap::new(),
                region_access: 0,
                absent: BTreeSet::new(),
            },
        })
    }
    pub fn into_parts(self) -> (Save<()>, SaveFiles) {
        (
            Save {
                root: self.root,
                files: (),
            },
            self.files,
        )
    }

    #[cfg(test)]
    pub fn load_chunk(&mut self, key: (i32, i32)) -> Result<Option<LoadedChunk>> {
        self.files.load_chunk(key)
    }
    #[cfg(test)]
    pub fn save_chunk(
        &mut self,
        key: (i32, i32),
        chunk: &Chunk,
        extra: &Tag,
        signs: &[(IVec3, [String; 4])],
        time: i64,
    ) -> Result<()> {
        self.files.save_chunk(key, chunk, extra, signs, time)
    }
    #[cfg(test)]
    pub fn set_dimension(&mut self, dimension: i8) -> Result<()> {
        self.files.set_dimension(dimension)
    }
    #[cfg(test)]
    pub fn save_level(&mut self, time: i64) -> Result<()> {
        self.update_level_time(time);
        self.files.save_level(&self.root)
    }
}

impl<T> Save<T> {
    fn data(&self) -> &Tag {
        self.root.compound("Data").unwrap()
    }
    fn data_mut(&mut self) -> &mut Tag {
        self.root.compound_mut("Data").unwrap()
    }
    pub fn seed(&self) -> i64 {
        self.data().long("RandomSeed")
    }
    pub fn spawn(&self) -> IVec3 {
        let d = self.data();
        IVec3::new(d.int("SpawnX"), d.int("SpawnY"), d.int("SpawnZ"))
    }
    pub fn time(&self) -> i64 {
        self.data().long("Time")
    }
    /// WorldInfo's `GameType`, as release 1.6.4 keeps it: 1 is Creative. Beta has no such
    /// field, so a world without one is Survival.
    pub fn creative(&self) -> bool {
        self.data().int("GameType") == 1
    }
    pub fn set_creative(&mut self, creative: bool) {
        self.data_mut()
            .set("GameType", Tag::Int(i32::from(creative)));
    }
    pub fn set_spawn(&mut self, spawn: IVec3) {
        let data = self.data_mut();
        data.set("SpawnX", Tag::Int(spawn.x));
        data.set("SpawnY", Tag::Int(spawn.y));
        data.set("SpawnZ", Tag::Int(spawn.z));
    }
    /// WorldInfo's weather, at full strength when it is raining.
    pub fn weather(&self) -> Weather {
        let d = self.data();
        Weather::new(
            d.int("rainTime"),
            d.byte("raining") != 0,
            d.int("thunderTime"),
            d.byte("thundering") != 0,
        )
    }
    /// Stores the weather for the next `save_level`.
    pub fn set_weather(&mut self, weather: &Weather) {
        let data = self.data_mut();
        data.set("rainTime", Tag::Int(weather.rain_time));
        data.set("raining", Tag::Byte(i8::from(weather.raining)));
        data.set("thunderTime", Tag::Int(weather.thunder_time));
        data.set("thundering", Tag::Byte(i8::from(weather.thundering)));
    }
}

impl SaveFiles {
    /// Reads and writes chunks in `dimension`'s folder from now on.
    pub fn set_dimension(&mut self, dimension: i8) -> Result<()> {
        self.flush_regions()?;
        self.regions.clear();
        self.absent.clear();
        // WorldProvider.getSaveFolder: the Nether's DIM-1, and a mod's dimension likewise.
        self.chunks = if dimension == 0 {
            self.dir.clone()
        } else {
            self.dir.join(format!("DIM{dimension}"))
        };
        crate::fs::create_dir_all(&self.chunks)?;
        Ok(())
    }
    /// Syncs the region files to disk. Java never does; Oxide does once, when leaving the world.
    pub fn flush_regions(&mut self) -> Result<()> {
        for (region, _) in self.regions.values_mut() {
            region.flush()?;
        }
        Ok(())
    }
    /// SaveHandler.checkSessionLock: another program opened the world after us.
    fn check_lock(&self) -> Result<()> {
        let bytes =
            crate::fs::read(self.dir.join("session.lock")).context("Reading session.lock")?;
        ensure!(
            bytes
                .get(..8)
                .is_some_and(|b| i64::from_be_bytes(b.try_into().unwrap()) == self.lock),
            "The world was opened somewhere else; not saving over it"
        );
        Ok(())
    }

    fn region(&mut self, key: (i32, i32)) -> Result<&mut RegionFile> {
        let file = (key.0 >> 5, key.1 >> 5);
        self.region_access += 1;
        if !self.regions.contains_key(&file) {
            if self.regions.len() >= OPEN_REGION_LIMIT {
                let (&oldest, _) = self
                    .regions
                    .iter()
                    .min_by_key(|(_, (_, used))| used)
                    .unwrap();
                self.regions.get_mut(&oldest).unwrap().0.flush()?;
                self.regions.remove(&oldest);
            }
            let region = RegionFile::open(&region_file::path(&self.chunks, key))?;
            self.absent.remove(&file);
            self.regions.insert(file, (region, self.region_access));
        }
        let (region, used) = self.regions.get_mut(&file).unwrap();
        *used = self.region_access;
        Ok(region)
    }

    /// ChunkLoader.loadChunkIntoWorldFromCompound. Damaged chunks read as missing.
    pub fn load_chunk(&mut self, key: (i32, i32)) -> Result<Option<LoadedChunk>> {
        let file = (key.0 >> 5, key.1 >> 5);
        if !self.regions.contains_key(&file) {
            if self.absent.contains(&file) {
                return Ok(None);
            }
            if !crate::fs::is_file(&region_file::path(&self.chunks, key)) {
                if self.absent.len() >= ABSENT_REGION_LIMIT {
                    self.absent.clear();
                }
                self.absent.insert(file);
                return Ok(None);
            }
        }
        let Some(bytes) = self.region(key)?.read(key)? else {
            return Ok(None);
        };
        let Ok(Tag::Compound(entries)) = nbt::read(&mut &bytes[..]) else {
            return Ok(None);
        };
        let Some(mut level) = entries
            .into_iter()
            .find(|(name, tag)| name == "Level" && matches!(tag, Tag::Compound(_)))
            .map(|(_, tag)| tag)
        else {
            return Ok(None);
        };
        let arrays = ["Blocks", "Data", "BlockLight", "SkyLight"];
        if level.bytes("Blocks").len() != 32768
            || arrays[1..].iter().any(|a| level.bytes(a).len() != 16384)
        {
            return Ok(None);
        }
        let mut chunk = Chunk::new();
        let c = Arc::make_mut(&mut chunk);
        c.block.copy_from_slice(level.bytes("Blocks"));
        c.metadata.inner.copy_from_slice(level.bytes("Data"));
        c.block_light
            .inner
            .copy_from_slice(level.bytes("BlockLight"));
        c.sky_light.inner.copy_from_slice(level.bytes("SkyLight"));
        c.rebuild_special_blocks();
        let signs = level
            .list("TileEntities")
            .iter()
            .filter(|t| t.string("id") == "Sign")
            .map(|t| {
                let lines = ["Text1", "Text2", "Text3", "Text4"]
                    .map(|n| t.string(n).chars().take(15).collect());
                (IVec3::new(t.int("x"), t.int("y"), t.int("z")), lines)
            })
            .collect();
        for name in arrays
            .iter()
            .chain(&["HeightMap", "xPos", "zPos", "LastUpdate"])
        {
            level.remove(name);
        }
        Ok(Some(LoadedChunk {
            chunk,
            extra: level,
            signs,
        }))
    }

    /// ChunkLoader.storeChunkInCompound, keeping entities and tile entities from the loaded file.
    pub fn save_chunk(
        &mut self,
        key: (i32, i32),
        chunk: &Chunk,
        extra: &Tag,
        signs: &[(IVec3, [String; 4])],
        time: i64,
    ) -> Result<()> {
        let mut height = vec![0u8; 256];
        // ChunkProviderHell never builds one, so the Nether's stays all zero.
        let columns = if self.chunks.ends_with("DIM-1") {
            0
        } else {
            16
        };
        for x in 0..columns {
            for z in 0..16 {
                let column = x << 11 | z << 7;
                let mut y = 127;
                // Chunk.generateHeightMap: lowest Y with only zero-opacity blocks above.
                while y > 0 && crate::lighting::properties(chunk.block[column + y - 1]).opacity == 0
                {
                    y -= 1;
                }
                height[z << 4 | x] = y as u8;
            }
        }
        // Tile entities whose block was replaced would be rejected by Chunk.setChunkBlockTileEntity.
        let kept = extra
            .list("TileEntities")
            .iter()
            .filter(|t| {
                let p = IVec3::new(t.int("x") & 15, t.int("y"), t.int("z") & 15);
                let block = if (0..128).contains(&p.y) {
                    chunk.block_id(p)
                } else {
                    0
                };
                let expected: &[u8] = match t.string("id") {
                    "Sign" => return false,
                    "Chest" => &[54],
                    "Furnace" => &[61, 62],
                    "Trap" => &[23],
                    "MobSpawner" => &[52],
                    "Music" => &[25],
                    "RecordPlayer" => &[84],
                    "Piston" => &[36],
                    _ => return true,
                };
                expected.contains(&block)
            })
            .cloned()
            .chain(signs.iter().map(|(p, lines)| {
                let mut tag = Tag::Compound(vec![
                    ("id".into(), Tag::String("Sign".into())),
                    ("x".into(), Tag::Int(p.x)),
                    ("y".into(), Tag::Int(p.y)),
                    ("z".into(), Tag::Int(p.z)),
                ]);
                for (n, line) in ["Text1", "Text2", "Text3", "Text4"].iter().zip(lines) {
                    tag.set(n, Tag::String(line.clone()));
                }
                tag
            }))
            .collect();
        let mut level = Tag::Compound(vec![
            ("xPos".into(), Tag::Int(key.0)),
            ("zPos".into(), Tag::Int(key.1)),
            ("LastUpdate".into(), Tag::Long(time)),
            ("Blocks".into(), Tag::ByteArray(chunk.block.clone())),
            ("Data".into(), Tag::ByteArray(chunk.metadata.inner.clone())),
            (
                "SkyLight".into(),
                Tag::ByteArray(chunk.sky_light.inner.clone()),
            ),
            (
                "BlockLight".into(),
                Tag::ByteArray(chunk.block_light.inner.clone()),
            ),
            ("HeightMap".into(), Tag::ByteArray(height)),
            (
                "TerrainPopulated".into(),
                Tag::Byte(extra.byte("TerrainPopulated")),
            ),
            (
                "Entities".into(),
                Tag::List(10, extra.list("Entities").to_vec()),
            ),
            ("TileEntities".into(), Tag::List(10, kept)),
        ]);
        if let Tag::Compound(entries) = extra {
            for (name, tag) in entries {
                if level.get(name).is_none() {
                    level.set(name, tag.clone());
                }
            }
        }
        self.check_lock()?;
        let mut bytes = Vec::new();
        nbt::write(&mut bytes, &Tag::Compound(vec![("Level".into(), level)]))?;
        let stamp = (now_millis() / 1000) as u32;
        self.region(key)?.write(key, &bytes, stamp)
    }
}

impl<T> Save<T> {
    /// WorldInfo.getPlayerNBTTagCompound: singleplayer keeps its one player in `Data.Player`.
    pub fn load_player(&self) -> Result<Option<PlayerData>> {
        let Some(raw) = self.data().compound("Player").cloned() else {
            return Ok(None);
        };
        let pos = raw.doubles("Pos");
        let rotation = raw.floats("Rotation");
        ensure!(
            pos.len() == 3 && pos.iter().all(|v| v.is_finite()),
            "Damaged player position"
        );
        // Entity.writeToNBT stores posY, which is eye height for EntityPlayerSP (yOffset 1.62),
        // or 0.2 up lying in bed.
        let sleeping = raw.byte("Sleeping") != 0;
        let offset = if sleeping { 0.2_f32 } else { 1.62 };
        let feet = DVec3::new(pos[0], pos[1] - f64::from(offset), pos[2]);
        let mut slots = [None; 45];
        for item in raw.list("Inventory") {
            let slot = item.byte("Slot") as u8;
            let index = match slot {
                0..=8 => usize::from(slot) + 36,
                9..=35 => usize::from(slot),
                100..=103 => usize::from(108 - slot),
                _ => continue,
            };
            let (id, count) = (item.short("id"), item.byte("Count"));
            if id > 0 && count > 0 {
                slots[index] = Some(ItemStack {
                    id: id as u16,
                    count: count as u8,
                    damage: item.short("Damage") as u16,
                    enchants: crate::enchanting::read(item),
                });
            }
        }
        // EntityLiving.readEntityFromNBT: a player saved without health has 10.
        let health = if raw.get("Health").is_some() {
            raw.short("Health")
        } else {
            10
        };
        // EntityPlayer.readEntityFromNBT: a player saved asleep wakes at once (the world does it).
        let sleep_timer = if sleeping { 0 } else { raw.short("SleepTimer") };
        let spawn_bed = ["SpawnX", "SpawnY", "SpawnZ"]
            .iter()
            .all(|k| raw.get(k).is_some())
            .then(|| glam::IVec3::new(raw.int("SpawnX"), raw.int("SpawnY"), raw.int("SpawnZ")));
        Ok(Some(PlayerData {
            // Beta's own two, or one a mod added: a number that is none of them is the
            // Overworld, as it is in Beta.
            dimension: i8::try_from(raw.int("Dimension")).unwrap_or(0),
            fall_distance: raw.float("FallDistance"),
            air: raw.get("Air").map_or(300, |_| raw.short("Air")),
            // Entity.readFromNBT: a speed over 10 is dropped.
            motion: match raw.doubles("Motion")[..] {
                [x, y, z] => DVec3::new(x, y, z).map(|v| if v.abs() > 10. { 0. } else { v }),
                _ => DVec3::ZERO,
            },
            on_ground: raw.byte("OnGround") != 0,
            sleeping,
            sleep_timer,
            spawn_bed,
            fire: raw.short("Fire"),
            // FoodStats.readStatsFromNBT: all four, or none.
            food: if raw.get("foodLevel").is_some() {
                Food {
                    level: raw.int("foodLevel"),
                    timer: raw.int("foodTickTimer"),
                    saturation: raw.float("foodSaturationLevel"),
                    exhaustion: raw.float("foodExhaustionLevel"),
                }
            } else {
                Food::default()
            },
            effects: crate::gameplay::effects::Effects::read(&raw),
            experience: Experience {
                level: raw.int("XpLevel").max(0),
                progress: Some(raw.float("XpP"))
                    .filter(|part| (0. ..1.).contains(part))
                    .unwrap_or(0.),
                total: raw.int("XpTotal").max(0),
            },
            using: None,
            sprinting: false,
            sprint_ended: false,
            feet,
            yaw: rotation
                .first()
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.),
            pitch: rotation
                .get(1)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(0.),
            health,
            slots,
            raw,
        }))
    }
    /// EntityPlayer.writeEntityToNBT fields Oxide owns, into `Data.Player`; the rest is kept.
    pub fn save_player(&mut self, player: &PlayerData) -> Result<()> {
        let mut tag = player.raw.clone();
        // posY: yOffset is 0.2 lying in bed.
        let y = player.feet.y + f64::from(if player.sleeping { 0.2_f32 } else { 1.62 });
        tag.set(
            "Pos",
            Tag::List(
                6,
                [player.feet.x, y, player.feet.z].map(Tag::Double).to_vec(),
            ),
        );
        tag.set(
            "Rotation",
            Tag::List(5, vec![Tag::Float(player.yaw), Tag::Float(player.pitch)]),
        );
        tag.set("Health", Tag::Short(player.health));
        tag.set("Fire", Tag::Short(player.fire));
        tag.set("Sleeping", Tag::Byte(i8::from(player.sleeping)));
        tag.set("SleepTimer", Tag::Short(player.sleep_timer));
        tag.set("Dimension", Tag::Int(player.dimension.into()));
        for (name, value) in ["SpawnX", "SpawnY", "SpawnZ"].iter().zip(
            player
                .spawn_bed
                .map(|b| [b.x, b.y, b.z].map(Some))
                .unwrap_or([None; 3]),
        ) {
            match value {
                Some(v) => tag.set(name, Tag::Int(v)),
                None => tag.remove(name),
            }
        }
        tag.set(
            "Motion",
            Tag::List(6, player.motion.to_array().map(Tag::Double).to_vec()),
        );
        tag.set("OnGround", Tag::Byte(i8::from(player.on_ground)));
        tag.set("Air", Tag::Short(player.air));
        tag.set("FallDistance", Tag::Float(player.fall_distance));
        // FoodStats.writeStatsToNBT, once there is something to keep: a world without
        // hunger saves the player as Beta 1.7.3 does.
        if player.food != Food::default() || tag.get("foodLevel").is_some() {
            tag.set("foodLevel", Tag::Int(player.food.level));
            tag.set("foodTickTimer", Tag::Int(player.food.timer));
            tag.set("foodSaturationLevel", Tag::Float(player.food.saturation));
            tag.set("foodExhaustionLevel", Tag::Float(player.food.exhaustion));
        }
        match player.effects.tag() {
            Some(effects) => tag.set("ActiveEffects", effects),
            None => tag.remove("ActiveEffects"),
        }
        // EntityPlayer.writeEntityToNBT of Release 1.0, once there is some to keep.
        if player.experience != Experience::default() || tag.get("XpLevel").is_some() {
            tag.set("XpP", Tag::Float(player.experience.progress));
            tag.set("XpLevel", Tag::Int(player.experience.level));
            tag.set("XpTotal", Tag::Int(player.experience.total));
        }
        if tag.get("HurtTime").is_none() {
            // EntityLiving.writeEntityToNBT always writes these.
            for name in ["HurtTime", "DeathTime", "AttackTime"] {
                tag.set(name, Tag::Short(0));
            }
        }
        let inventory = (0..45)
            .filter_map(|i| {
                let slot: u8 = match i {
                    36..=44 => i as u8 - 36,
                    9..=35 => i as u8,
                    5..=8 => 108 - i as u8,
                    _ => return None,
                };
                let s = player.slots[i]?;
                let mut fields = vec![
                    ("id".into(), Tag::Short(s.id as i16)),
                    ("Count".into(), Tag::Byte(s.count as i8)),
                    ("Damage".into(), Tag::Short(s.damage as i16)),
                    ("Slot".into(), Tag::Byte(slot as i8)),
                ];
                crate::enchanting::write(s, &mut fields);
                Some(Tag::Compound(fields))
            })
            .collect();
        tag.set("Inventory", Tag::List(10, inventory));
        self.data_mut().set("Player", tag);
        Ok(())
    }

    fn update_level_time(&mut self, time: i64) {
        let data = self.data_mut();
        data.set("Time", Tag::Long(time));
        data.set("LastPlayed", Tag::Long(now_millis()));
    }

    pub fn level_snapshot(&mut self, time: i64) -> Tag {
        self.update_level_time(time);
        self.root.clone()
    }
}

impl Save {
    pub fn new_player(feet: DVec3) -> PlayerData {
        PlayerData {
            feet,
            yaw: 0.,
            pitch: 0.,
            health: 20,
            // The Entity constructor; the first move makes it -fireResistance.
            fire: 0,
            slots: [None; 45],
            sleeping: false,
            sleep_timer: 0,
            spawn_bed: None,
            dimension: 0,
            fall_distance: 0.,
            air: 300,
            motion: DVec3::ZERO,
            on_ground: false,
            food: Food::default(),
            effects: Default::default(),
            experience: Experience::default(),
            using: None,
            sprinting: false,
            sprint_ended: false,
            raw: Tag::Compound(Vec::new()),
        }
    }
}

impl SaveFiles {
    /// SaveHandler.saveWorldInfo: `level.dat_new`, keep the previous file as `level.dat_old`.
    pub fn save_level(&self, root: &Tag) -> Result<()> {
        self.check_lock()?;
        let new = self.dir.join("level.dat_new");
        let old = self.dir.join("level.dat_old");
        let current = self.dir.join("level.dat");
        crate::fs::write(&new, nbt::write_gzip(root)?)?;
        if crate::fs::exists(&old) {
            crate::fs::remove_file(&old)?;
        }
        if crate::fs::exists(&current) {
            crate::fs::rename(&current, &old)?;
        }
        crate::fs::rename(&new, &current).context("Replacing level.dat")?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) type ChunkKeys = Vec<(i32, i32)>;
/// Copies the Java world in `OXIDE_BETA_WORLD` to a temp folder (never opening the original)
/// and lists every chunk slot of its region files.
#[cfg(test)]
pub(crate) fn java_world_copy(tag: &str) -> Result<(PathBuf, PathBuf, ChunkKeys)> {
    fn copy(from: &Path, to: &Path) -> Result<()> {
        crate::fs::create_dir_all(to)?;
        for entry in crate::fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                copy(&entry.path(), &to.join(entry.file_name()))?;
            } else if entry.file_name() != "session.lock" {
                crate::fs::copy(entry.path(), to.join(entry.file_name()))?;
            }
        }
        Ok(())
    }
    let source = PathBuf::from(std::env::var("OXIDE_BETA_WORLD")?);
    let dir = std::env::temp_dir().join(format!("oxide-java-{tag}-{}", std::process::id()));
    let _ = crate::fs::remove_dir_all(&dir);
    copy(&source, &dir)?;
    let mut keys = Vec::new();
    for entry in crate::fs::read_dir(dir.join("region"))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let parts: Vec<_> = name.split('.').collect();
        if let ["r", x, z, "mcr"] = parts[..] {
            let (x, z): (i32, i32) = (x.parse()?, z.parse()?);
            keys.extend((0..1024).map(|i| (x * 32 + i % 32, z * 32 + i / 32)));
        }
    }
    Ok((source, dir, keys))
}

#[cfg(test)]
mod tests;
