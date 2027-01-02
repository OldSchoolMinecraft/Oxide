//! Beta 1.7.3 protocol 14, Alpha 1.2.6 (protocol 6) in `alpha` and Beta 1.1_02 (protocol 8)
//! in `beta11`. None frames its packets: known, unused packets must still be consumed exactly
//! to find the next packet.
use std::collections::BTreeMap;
use std::io::{Read, Write};

use crate::entities::{Kind, Metadata, Update};
use crate::inventory::ItemStack;
use crate::wire::{ReadJavaExt, WriteJavaExt};
use anyhow::{Context, Result, bail, ensure};
use glam::{DVec3, IVec3};

/// The server's protocol, fixed for a connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Version {
    #[default]
    Beta173,
    Alpha126,
    Beta11,
}

impl Version {
    pub fn name(self) -> &'static str {
        match self {
            Self::Beta173 => "Beta 1.7.3",
            Self::Alpha126 => "Alpha 1.2.6",
            Self::Beta11 => "Beta 1.1_02",
        }
    }

    /// The name saved in servers.json.
    pub fn id(self) -> &'static str {
        match self {
            Self::Beta173 => "b1.7.3",
            Self::Alpha126 => "a1.2.6",
            Self::Beta11 => "b1.1_02",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Beta173, Self::Alpha126, Self::Beta11]
            .into_iter()
            .find(|v| v.id() == id)
    }

    /// Alpha 1.2.6's gameplay, which Beta 1.1_02 still has: movement, mining, tool wear,
    /// recipes, item matching and flat lighting.
    pub fn alpha_rules(self) -> bool {
        self != Self::Beta173
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub feet: DVec3,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug)]
pub struct Region {
    pub origin: IVec3,
    pub size: IVec3,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub enum Packet {
    Explosion {
        position: DVec3,
        strength: f32,
        blocks: Vec<IVec3>,
    },
    SpawnPoint(IVec3),
    Statistic {
        id: i32,
        amount: u8,
    },
    Attach {
        entity: i32,
        vehicle: i32,
    },
    Collect {
        item: i32,
        collector: i32,
    },
    Time(i64),
    Weather(u8),
    Lightning {
        id: i32,
        kind: u8,
        position: DVec3,
    },
    Animation {
        entity: i32,
        kind: u8,
    },
    OpenWindow {
        id: u8,
        kind: u8,
        title: String,
        slots: u8,
    },
    CloseWindow(u8),
    WindowProgress {
        window: u8,
        property: i16,
        value: i16,
    },
    Transaction {
        window: u8,
        action: i16,
        accepted: bool,
    },
    Effect {
        id: i32,
        pos: IVec3,
        data: i32,
    },
    Sleep {
        entity: i32,
        pos: IVec3,
    },
    Health(i16),
    Velocity {
        entity: i32,
        velocity: DVec3,
    },
    HeldSlot(u8),
    SetSlot {
        window: u8,
        slot: i16,
        stack: Option<ItemStack>,
    },
    WindowItems {
        window: u8,
        stacks: Vec<Option<ItemStack>>,
    },
    KeepAlive,
    Handshake(String),
    Login {
        entity: i32,
        seed: i64,
        dimension: i8,
    },
    Position(Pose),
    /// Server-sent packets 10-12: a partial Position; missing parts keep the player's own.
    Flying {
        feet: Option<DVec3>,
        look: Option<(f32, f32)>,
    },
    ChunkState {
        cx: i32,
        cz: i32,
        loaded: bool,
    },
    Chunk(Region),
    Blocks(Vec<(IVec3, u8, u8)>),
    BlockAction {
        pos: IVec3,
        action: u8,
        parameter: u8,
    },
    Sign {
        pos: IVec3,
        lines: [String; 4],
    },
    Entity(Update),
    /// The new dimension; Alpha's respawn keeps the current one.
    Respawn(Option<i8>),
    Chat(String),
    Disconnect(String),
    /// Evolutions protocol packet 221 (`crate::evolutions`).
    Evolutions(crate::evolutions::Event),
    /// Evolutions protocol packet 222: the server's clock, to be sent back as it came.
    ServerPing(i64),
    /// Alpha: the player's own inventory, -1 main, -2 crafting grid, -3 armour.
    PlayerInventory {
        kind: i32,
        stacks: Vec<Option<ItemStack>>,
    },
    /// Alpha: an item the player picked up.
    Pickup(ItemStack),
    /// Alpha: a chest's, furnace's, sign's or spawner's NBT.
    TileEntity {
        pos: IVec3,
        data: crate::nbt::Tag,
    },
    /// Alpha: another entity's riding (4), burning (1) or sneaking (2) look.
    EntityFlag {
        entity: i32,
        mask: u8,
        on: bool,
    },
    /// The server speaks this protocol instead: connect again with it.
    Retry(Version),
    Ignored,
}

fn byte(read: &mut impl Read) -> Result<u8> {
    Ok(read.read_java_byte()? as u8)
}

fn skip(read: &mut impl Read, bytes: usize) -> Result<()> {
    let copied = std::io::copy(&mut read.take(bytes as u64), &mut std::io::sink())?;
    ensure!(copied == bytes as u64, "Truncated Beta packet");
    Ok(())
}

fn item(read: &mut impl Read) -> Result<Option<ItemStack>> {
    let id = read.read_java_short()?;
    if id < 0 {
        return Ok(None);
    }
    Ok(Some(ItemStack {
        id: id as u16,
        count: byte(read)?,
        damage: read.read_java_short()? as u16,
    }))
}

/// How a mod's creature is told of to a guest, whose game runs the same mods: as a mob of no
/// kind of Beta's, with what it is in metadata Beta has no use for. Its number is each game's
/// own, so it goes by name.
pub(crate) mod creature {
    pub(crate) const KIND: u8 = 0;
    pub(crate) const NAME: u8 = 31;
    pub(crate) const WIDTH: u8 = 30;
    pub(crate) const HEIGHT: u8 = 29;
    pub(crate) const BODY: u8 = 28;
    /// The first of eight.
    pub(crate) const SHOWN: u8 = 20;
}

/// An entity's metadata: Beta's bytes, and the rest of what tells of a mod's creature.
#[derive(Default)]
struct AllMetadata {
    bytes: Metadata,
    name: Option<String>,
    shorts: BTreeMap<u8, u16>,
    floats: BTreeMap<u8, f32>,
}

impl AllMetadata {
    /// The mod's creature this is, if it is one of a mod that runs here.
    fn modded(&self) -> Option<Kind> {
        Some(Kind::Modded {
            number: crate::content::mob_called(self.name.as_deref()?)?,
            width: *self.shorts.get(&creature::WIDTH)?,
            height: *self.shorts.get(&creature::HEIGHT)?,
            body: *self.bytes.get(&creature::BODY)? != 0,
        })
    }
    fn shown(&self) -> Option<[f32; 8]> {
        let mut shown = [0.; 8];
        for (at, value) in shown.iter_mut().enumerate() {
            let float = self.floats.get(&(creature::SHOWN + at as u8))?;
            *value = Some(*float).filter(|float| float.is_finite())?;
        }
        Some(shown)
    }
}

fn all_metadata(read: &mut impl Read) -> Result<AllMetadata> {
    let mut values = AllMetadata::default();
    for _ in 0..=32 {
        let header = byte(read)?;
        if header == 127 {
            return Ok(values);
        }
        let index = header & 31;
        match header >> 5 {
            0 => {
                values.bytes.insert(index, byte(read)?);
            }
            1 => {
                values.shorts.insert(index, read.read_java_short()? as u16);
            }
            2 => skip(read, 4)?,
            3 => {
                let bits = read.read_java_int()? as u32;
                values.floats.insert(index, f32::from_bits(bits));
            }
            4 => {
                let text = read.read_java_string16(32767)?;
                if index == creature::NAME {
                    values.name = Some(text);
                }
            }
            5 => skip(read, 5)?,
            6 => skip(read, 12)?,
            _ => bail!("Invalid entity metadata type"),
        }
    }
    bail!("Entity metadata has no terminator")
}

fn fixed_position(read: &mut impl Read) -> Result<DVec3> {
    Ok(DVec3::new(
        f64::from(read.read_java_int()?) / 32.,
        f64::from(read.read_java_int()?) / 32.,
        f64::from(read.read_java_int()?) / 32.,
    ))
}

fn angle(read: &mut impl Read) -> Result<f32> {
    Ok(f32::from(read.read_java_byte()?) * std::f32::consts::TAU / 256.)
}

fn read_region(read: &mut impl Read) -> Result<Region> {
    let x = read.read_java_int()?;
    let y = i32::from(read.read_java_short()?);
    let z = read.read_java_int()?;
    let sx = i32::from(byte(read)?) + 1;
    let sy = i32::from(byte(read)?) + 1;
    let sz = i32::from(byte(read)?) + 1;
    // Wire height is an unsigned byte plus one (1..=256), independent
    // of the world's 128 rows. WorldEdit updates can straddle that limit.
    // Decode the entire allocation; Terrain follows Beta's clipped payload layout.
    ensure!(
        sx <= 16 && sz <= 16,
        "Invalid/unsupported Beta chunk dimensions"
    );
    ensure!(
        x.checked_add(sx - 1).is_some() && z.checked_add(sz - 1).is_some(),
        "Chunk coordinates overflow"
    );
    let length = read.read_java_int()?;
    ensure!(
        (1..=2_097_152).contains(&length),
        "Invalid compressed chunk length"
    );
    let mut compressed = vec![0; length as usize];
    read.read_exact(&mut compressed)?;
    let volume = (sx * sy * sz) as usize;
    let expected = volume + 3 * volume.div_ceil(2);
    let mut data = Vec::with_capacity(expected);
    flate2::read::ZlibDecoder::new(&compressed[..])
        .take(expected as u64 + 1)
        .read_to_end(&mut data)
        .context("Invalid chunk zlib stream")?;
    ensure!(
        data.len() == expected,
        "Wrong inflated chunk size: expected {expected}, received {}",
        data.len()
    );
    Ok(Region {
        origin: IVec3::new(x, y, z),
        size: IVec3::new(sx, sy, sz),
        data,
    })
}

pub fn read_packet(read: &mut impl Read) -> Result<Packet> {
    let id = byte(read).context("Reading server packet ID")?;
    read_packet_body(read, id).with_context(|| format!("Reading server packet 0x{id:02X}"))
}

pub fn read_versioned(read: &mut impl Read, version: Version) -> Result<Packet> {
    match version {
        Version::Beta173 => read_packet(read),
        Version::Alpha126 => alpha::read_packet(read),
        Version::Beta11 => beta11::read_packet(read),
    }
}

fn read_packet_body(read: &mut impl Read, id: u8) -> Result<Packet> {
    let packet = match id {
        0 => Packet::KeepAlive,
        1 => {
            let entity = read.read_java_int()?;
            read.read_java_string16(32767)?;
            let seed = read.read_java_long()?;
            let dimension = read.read_java_byte()?;
            Packet::Login {
                entity,
                seed,
                dimension,
            }
        }
        2 => Packet::Handshake(read.read_java_string16(32767)?),
        3 => Packet::Chat(read.read_java_string16(32767)?),
        13 => {
            let x = read.read_java_double()?;
            let y1 = read.read_java_double()?;
            let y2 = read.read_java_double()?;
            let z = read.read_java_double()?;
            let yaw = read.read_java_float()?;
            let pitch = read.read_java_float()?;
            byte(read)?;
            ensure!(
                [x, y1, y2, z, f64::from(yaw), f64::from(pitch)]
                    .iter()
                    .all(|v| v.is_finite()),
                "Non-finite player position"
            );
            // Vanilla sends eye Y first; mc173 sends feet Y first. Both contain
            // the same two heights. Replies always use the server-bound order.
            ensure!((y1 - y2).abs() <= 2., "Invalid player stance");
            Packet::Position(Pose {
                feet: DVec3::new(x, y1.min(y2), z),
                yaw,
                pitch,
            })
        }
        50 => Packet::ChunkState {
            cx: read.read_java_int()?,
            cz: read.read_java_int()?,
            loaded: read.read_java_boolean()?,
        },
        51 => Packet::Chunk(read_region(read)?),
        52 => {
            let cx = read.read_java_int()?;
            let cz = read.read_java_int()?;
            ensure!(
                cx.checked_mul(16).and_then(|x| x.checked_add(15)).is_some()
                    && cz.checked_mul(16).and_then(|z| z.checked_add(15)).is_some(),
                "Chunk coordinates overflow"
            );
            // Packet52 reads an unsigned short, unlike WindowItems' signed count.
            let count = read.read_java_short()? as u16;
            let mut coords = Vec::with_capacity(count as usize);
            for _ in 0..count {
                coords.push(read.read_java_short()? as u16);
            }
            let mut ids = vec![0; count as usize];
            read.read_exact(&mut ids)?;
            let mut states = vec![0; count as usize];
            read.read_exact(&mut states)?;
            let mut blocks = Vec::with_capacity(count as usize);
            for ((coord, id), state) in coords.into_iter().zip(ids).zip(states) {
                let y = i32::from(coord & 255);
                // World.setBlockAndMetadata ignores out-of-height coordinates.
                if y >= 128 {
                    continue;
                }
                blocks.push((
                    IVec3::new(
                        cx * 16 + i32::from(coord >> 12),
                        y,
                        cz * 16 + i32::from((coord >> 8) & 15),
                    ),
                    id,
                    state & 15,
                ));
            }
            Packet::Blocks(blocks)
        }
        53 => {
            let x = read.read_java_int()?;
            let y = i32::from(byte(read)?);
            let z = read.read_java_int()?;
            let block = byte(read)?;
            let state = byte(read)?;
            Packet::Blocks(if y < 128 {
                vec![(IVec3::new(x, y, z), block, state & 15)]
            } else {
                Vec::new()
            })
        }
        9 => Packet::Respawn(Some(read.read_java_byte()?)),
        255 => Packet::Disconnect(read.read_java_string16(32767)?),
        221 => Packet::Evolutions(crate::evolutions::decode(&read_event(read)?)),
        222 => Packet::ServerPing(read.read_java_long()?),
        // Fixed-size client-bound packet bodies.
        4 => Packet::Time(read.read_java_long()?),
        5 => {
            let id = read.read_java_int()?;
            let slot = read.read_java_short()?;
            let item = read.read_java_short()?;
            let damage = read.read_java_short()?;
            ensure!((0..=4).contains(&slot), "Invalid entity equipment slot");
            Packet::Entity(Update::Equipment {
                id,
                slot: slot as u8,
                stack: (item > 0).then_some(ItemStack {
                    id: item as u16,
                    count: 1,
                    damage: damage as u16,
                }),
            })
        }
        6 => Packet::SpawnPoint(IVec3::new(
            read.read_java_int()?,
            read.read_java_int()?,
            read.read_java_int()?,
        )),
        8 => Packet::Health(read.read_java_short()?),
        // NetClientHandler.handleFlying accepts all four movement packets from the
        // server; some servers place the player with 11 instead of 13.
        10 => {
            skip(read, 1)?;
            Packet::Flying {
                feet: None,
                look: None,
            }
        }
        11 => {
            let x = read.read_java_double()?;
            let y1 = read.read_java_double()?;
            let y2 = read.read_java_double()?;
            let z = read.read_java_double()?;
            byte(read)?;
            ensure!(
                [x, y1, y2, z].iter().all(|v| v.is_finite()) && (y1 - y2).abs() <= 2.,
                "Invalid player position"
            );
            Packet::Flying {
                feet: Some(DVec3::new(x, y1.min(y2), z)),
                look: None,
            }
        }
        12 => {
            let yaw = read.read_java_float()?;
            let pitch = read.read_java_float()?;
            byte(read)?;
            ensure!(yaw.is_finite() && pitch.is_finite(), "Invalid player look");
            Packet::Flying {
                feet: None,
                look: Some((yaw, pitch)),
            }
        }
        16 => {
            // NetClientHandler.handleBlockItemSwitch ignores a slot off the hotbar.
            let slot = read.read_java_short()?;
            if (0..9).contains(&slot) {
                Packet::HeldSlot(slot as u8)
            } else {
                Packet::Ignored
            }
        }
        17 => {
            let entity = read.read_java_int()?;
            byte(read)?;
            let pos = IVec3::new(
                read.read_java_int()?,
                i32::from(byte(read)?),
                read.read_java_int()?,
            );
            Packet::Sleep { entity, pos }
        }
        18 => Packet::Animation {
            entity: read.read_java_int()?,
            kind: byte(read)?,
        },
        19 => {
            skip(read, 5)?;
            Packet::Ignored
        }
        20 => {
            let id = read.read_java_int()?;
            let name = read.read_java_string16(32767)?;
            let position = fixed_position(read)?;
            let yaw = angle(read)?;
            let pitch = angle(read)?;
            let held = read.read_java_short()?;
            Packet::Entity(Update::EquippedSpawn {
                held: (held > 0).then_some(ItemStack {
                    id: held as u16,
                    count: 1,
                    damage: 0,
                }),
                spawn: Box::new(Update::Spawn {
                    id,
                    kind: Kind::Player(name),
                    position,
                    yaw,
                    pitch,
                    metadata: Metadata::new(),
                }),
            })
        }
        21 => {
            let id = read.read_java_int()?;
            let item = read.read_java_short()?;
            let count = byte(read)?;
            let damage = read.read_java_short()?;
            let position = fixed_position(read)?;
            let velocity = DVec3::new(
                f64::from(read.read_java_byte()?),
                f64::from(read.read_java_byte()?),
                f64::from(read.read_java_byte()?),
            ) / 128.;
            Packet::Entity(Update::MovingSpawn {
                velocity,
                spawn: Box::new(Update::Spawn {
                    id,
                    kind: Kind::Item {
                        id: item,
                        damage,
                        count,
                    },
                    position,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                }),
            })
        }
        22 => Packet::Collect {
            item: read.read_java_int()?,
            collector: read.read_java_int()?,
        },
        23 => {
            let id = read.read_java_int()?;
            let kind = byte(read)?;
            let position = fixed_position(read)?;
            let data = read.read_java_int()?;
            let mut velocity = DVec3::ZERO;
            let mut yaw = 0.;
            let mut pitch = 0.;
            if data > 0 {
                let vx = f32::from(read.read_java_short()?);
                let vy = f32::from(read.read_java_short()?);
                let vz = f32::from(read.read_java_short()?);
                velocity = DVec3::new(f64::from(vx), f64::from(vy), f64::from(vz)) / 8000.;
                if kind == 60 {
                    yaw = vx.atan2(vz);
                    pitch = vy.atan2((vx * vx + vz * vz).sqrt());
                }
            }
            Packet::Entity(Update::MovingSpawn {
                velocity,
                spawn: Box::new(Update::Spawn {
                    id,
                    kind: Kind::Object { kind },
                    position,
                    yaw,
                    pitch,
                    metadata: Metadata::new(),
                }),
            })
        }
        24 => {
            let id = read.read_java_int()?;
            let kind = byte(read)?;
            let position = fixed_position(read)?;
            let yaw = angle(read)?;
            let pitch = angle(read)?;
            let mut all = all_metadata(read)?;
            let modded = (kind == creature::KIND).then(|| all.modded()).flatten();
            if modded.is_some() {
                all.bytes.remove(&creature::BODY);
            }
            let metadata = all.bytes;
            Packet::Entity(Update::Spawn {
                id,
                kind: modded.unwrap_or(Kind::Mob(kind)),
                position,
                yaw,
                pitch,
                metadata,
            })
        }
        25 => {
            let id = read.read_java_int()?;
            let title = read.read_java_string16(64)?;
            let anchor = IVec3::new(
                read.read_java_int()?,
                read.read_java_int()?,
                read.read_java_int()?,
            );
            let direction = read.read_java_int()?;
            ensure!((0..4).contains(&direction), "Invalid painting direction");
            let (width, height) = crate::targeting::painting_size(&title);
            let mut center = anchor.as_dvec3() + DVec3::splat(0.5);
            center += match direction {
                0 => DVec3::NEG_Z,
                1 => DVec3::NEG_X,
                2 => DVec3::Z,
                _ => DVec3::X,
            } * 0.5625;
            let offset = if width == 32 || width == 64 { 0.5 } else { 0. };
            center += match direction {
                0 => DVec3::NEG_X,
                1 => DVec3::Z,
                2 => DVec3::X,
                _ => DVec3::NEG_Z,
            } * offset;
            if height == 32 || height == 64 {
                center.y += 0.5;
            }
            Packet::Entity(Update::Spawn {
                id,
                kind: Kind::Painting {
                    title,
                    direction: direction as u8,
                    width,
                    height,
                },
                position: center,
                yaw: direction as f32 * std::f32::consts::FRAC_PI_2,
                pitch: 0.,
                metadata: Metadata::new(),
            })
        }
        27 => {
            skip(read, 18)?;
            Packet::Ignored
        }
        28 => {
            let entity = read.read_java_int()?;
            let velocity = DVec3::new(
                f64::from(read.read_java_short()?) / 8000.,
                f64::from(read.read_java_short()?) / 8000.,
                f64::from(read.read_java_short()?) / 8000.,
            );
            Packet::Velocity { entity, velocity }
        }
        29 => Packet::Entity(Update::Remove(read.read_java_int()?)),
        30 => {
            skip(read, 4)?;
            Packet::Ignored
        }
        31 => {
            let id = read.read_java_int()?;
            let delta = DVec3::new(
                f64::from(read.read_java_byte()?) / 32.,
                f64::from(read.read_java_byte()?) / 32.,
                f64::from(read.read_java_byte()?) / 32.,
            );
            Packet::Entity(Update::Relative {
                id,
                delta,
                look: None,
            })
        }
        32 => {
            let id = read.read_java_int()?;
            let look = Some((angle(read)?, angle(read)?));
            Packet::Entity(Update::Relative {
                id,
                delta: DVec3::ZERO,
                look,
            })
        }
        33 => {
            let id = read.read_java_int()?;
            let delta = DVec3::new(
                f64::from(read.read_java_byte()?) / 32.,
                f64::from(read.read_java_byte()?) / 32.,
                f64::from(read.read_java_byte()?) / 32.,
            );
            Packet::Entity(Update::Relative {
                id,
                delta,
                look: Some((angle(read)?, angle(read)?)),
            })
        }
        34 => {
            let id = read.read_java_int()?;
            let position = fixed_position(read)?;
            Packet::Entity(Update::Teleport {
                id,
                position,
                yaw: angle(read)?,
                pitch: angle(read)?,
            })
        }
        38 => Packet::Entity(Update::Status {
            id: read.read_java_int()?,
            status: byte(read)?,
        }),
        39 => Packet::Attach {
            entity: read.read_java_int()?,
            vehicle: read.read_java_int()?,
        },
        40 => {
            let id = read.read_java_int()?;
            let all = all_metadata(read)?;
            Packet::Entity(match all.shown() {
                Some(values) => Update::Shown { id, values },
                None => Update::Metadata {
                    id,
                    values: all.bytes,
                },
            })
        }
        54 => Packet::BlockAction {
            pos: IVec3::new(
                read.read_java_int()?,
                i32::from(read.read_java_short()?),
                read.read_java_int()?,
            ),
            action: byte(read)?,
            parameter: byte(read)?,
        },
        60 => {
            let position = DVec3::new(
                read.read_java_double()?,
                read.read_java_double()?,
                read.read_java_double()?,
            );
            ensure!(position.is_finite(), "Invalid explosion position");
            let strength = read.read_java_float()?;
            ensure!(
                strength.is_finite() && strength >= 0.,
                "Invalid explosion strength"
            );
            let count = read.read_java_int()?;
            ensure!(
                (0..=1_000_000).contains(&count),
                "Invalid explosion block count"
            );
            let origin = position.as_ivec3(); // Java casts toward zero, including negative centers.
            let mut blocks = Vec::with_capacity(count as usize);
            for _ in 0..count {
                blocks.push(
                    origin
                        + IVec3::new(
                            i32::from(byte(read)? as i8),
                            i32::from(byte(read)? as i8),
                            i32::from(byte(read)? as i8),
                        ),
                );
            }
            Packet::Explosion {
                position,
                strength,
                blocks,
            }
        }
        61 => Packet::Effect {
            id: read.read_java_int()?,
            pos: IVec3::new(
                read.read_java_int()?,
                i32::from(byte(read)?),
                read.read_java_int()?,
            ),
            data: read.read_java_int()?,
        },
        70 => Packet::Weather(byte(read)?),
        71 => Packet::Lightning {
            id: read.read_java_int()?,
            kind: byte(read)?,
            position: DVec3::new(
                f64::from(read.read_java_int()?) / 32.,
                f64::from(read.read_java_int()?) / 32.,
                f64::from(read.read_java_int()?) / 32.,
            ),
        },
        100 => {
            let id = byte(read)?;
            let kind = byte(read)?;
            let len = read.read_java_short()? as u16;
            let mut raw = vec![0; usize::from(len)];
            read.read_exact(&mut raw)?;
            let title = decode_modified_utf8(&raw)?;
            let slots = byte(read)?;
            ensure!(slots <= 127, "Invalid container size");
            Packet::OpenWindow {
                id,
                kind,
                title,
                slots,
            }
        }
        101 => Packet::CloseWindow(byte(read)?),
        103 => Packet::SetSlot {
            window: byte(read)?,
            slot: read.read_java_short()?,
            stack: item(read)?,
        },
        104 => {
            let window = byte(read)?;
            let count = read.read_java_short()?;
            ensure!((0..=4096).contains(&count), "Invalid window item count");
            let stacks = (0..count).map(|_| item(read)).collect::<Result<Vec<_>>>()?;
            Packet::WindowItems { window, stacks }
        }
        105 => Packet::WindowProgress {
            window: byte(read)?,
            property: read.read_java_short()?,
            value: read.read_java_short()?,
        },
        106 => Packet::Transaction {
            window: byte(read)?,
            action: read.read_java_short()?,
            accepted: read.read_java_boolean()?,
        },
        130 => {
            let pos = IVec3::new(
                read.read_java_int()?,
                i32::from(read.read_java_short()?),
                read.read_java_int()?,
            );
            let lines = [
                read.read_java_string16(15)?,
                read.read_java_string16(15)?,
                read.read_java_string16(15)?,
                read.read_java_string16(15)?,
            ];
            Packet::Sign { pos, lines }
        }
        131 => {
            skip(read, 4)?;
            let count = byte(read)?;
            skip(read, usize::from(count))?;
            Packet::Ignored
        }
        200 => Packet::Statistic {
            id: read.read_java_int()?,
            amount: byte(read)?,
        },
        _ => bail!(
            "Unsupported Beta packet 0x{id:02x}; stopping before the stream can desynchronize"
        ),
    };
    Ok(packet)
}

pub(crate) fn decode_modified_utf8(raw: &[u8]) -> Result<String> {
    let mut units = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let a = raw[i];
        i += 1;
        let v = if a & 0x80 == 0 {
            u16::from(a)
        } else if a & 0xe0 == 0xc0 {
            ensure!(
                i < raw.len() && raw[i] & 0xc0 == 0x80,
                "Invalid modified UTF-8"
            );
            let b = raw[i];
            i += 1;
            (u16::from(a & 31) << 6) | u16::from(b & 63)
        } else {
            ensure!(
                a & 0xf0 == 0xe0
                    && i + 1 < raw.len()
                    && raw[i] & 0xc0 == 0x80
                    && raw[i + 1] & 0xc0 == 0x80,
                "Invalid modified UTF-8"
            );
            let v = (u16::from(a & 15) << 12)
                | (u16::from(raw[i] & 63) << 6)
                | u16::from(raw[i + 1] & 63);
            i += 2;
            v
        };
        units.push(v);
    }
    // DataInputStream.readUTF can retain unpaired Java surrogates, just like
    // packet strings. Use a replacement glyph instead of disconnecting.
    Ok(String::from_utf16_lossy(&units))
}
/// Beta drop-current-item command (one item, server owns slot updates).
pub fn drop_item() -> Vec<u8> {
    vec![14, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}
pub fn chat(message: &str) -> Result<Vec<u8>> {
    ensure!(
        !message.is_empty()
            && message.encode_utf16().count() <= 100
            && !message.chars().any(char::is_control),
        "Invalid chat message"
    );
    let mut b = vec![3];
    let units: Vec<u16> = message.encode_utf16().collect();
    b.extend((units.len() as u16).to_be_bytes());
    for c in units {
        b.extend(c.to_be_bytes());
    }
    Ok(b)
}
pub fn digging(status: u8, pos: IVec3, face: u8) -> Result<Vec<u8>> {
    ensure!(
        status <= 2 && (0..128).contains(&pos.y) && face < 6,
        "Invalid digging command"
    );
    let mut b = vec![14, status];
    b.extend(pos.x.to_be_bytes());
    b.push(pos.y as u8);
    b.extend(pos.z.to_be_bytes());
    b.push(face);
    Ok(b)
}
fn write_item(b: &mut Vec<u8>, stack: Option<ItemStack>) {
    if let Some(s) = stack {
        b.extend((s.id as i16).to_be_bytes());
        b.push(s.count);
        b.extend(s.damage.to_be_bytes());
    } else {
        b.extend((-1_i16).to_be_bytes());
    }
}
pub fn use_item(hit: Option<crate::targeting::BlockHit>, stack: Option<ItemStack>) -> Vec<u8> {
    let (p, f) = hit.map_or((IVec3::splat(-1), 255), |h| (h.pos, h.face));
    let mut b = vec![15];
    b.extend(p.x.to_be_bytes());
    b.push(p.y as u8);
    b.extend(p.z.to_be_bytes());
    b.push(f);
    write_item(&mut b, stack);
    b
}
pub fn use_entity(own: i32, target: i32, attack: bool) -> Vec<u8> {
    let mut b = vec![7];
    b.extend(own.to_be_bytes());
    b.extend(target.to_be_bytes());
    b.push(u8::from(attack));
    b
}
pub fn window_click(
    window: u8,
    slot: i16,
    button: u8,
    action: i16,
    shift: bool,
    stack: Option<ItemStack>,
) -> Vec<u8> {
    let mut b = vec![102, window];
    b.extend(slot.to_be_bytes());
    b.push(button);
    b.extend(action.to_be_bytes());
    b.push(u8::from(shift));
    write_item(&mut b, stack);
    b
}
pub fn transaction(window: u8, action: i16) -> Vec<u8> {
    let mut b = vec![106, window];
    b.extend(action.to_be_bytes());
    b.push(1);
    b
}

pub fn handshake(username: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![2];
    bytes.write_java_string16(username)?;
    Ok(bytes)
}

/// The dimension byte Oxide sends in its Packet1Login: this client speaks the Evolutions protocol
/// (`crate::evolutions`). Vanilla servers read the byte and ignore it. Up to version 1.2.2 it was
/// 5, which asked a HydraProtocol server for its side channel (`crate::hydra`).
pub const EVOLUTIONS_LOGIN_DIMENSION: i8 = 41;
/// Longest event, in UTF-16 units, that a packet 221 may carry.
pub const EVENT_LIMIT: usize = 256_000;
/// The JSON of a packet 221: an int count of UTF-16 units, then the units.
fn read_event(read: &mut impl Read) -> Result<String> {
    let units = read.read_java_int()?;
    ensure!(
        (0..=EVENT_LIMIT as i32).contains(&units),
        "Invalid event length {units}"
    );
    let mut bytes = Vec::new();
    let length = units as usize * 2;
    read.take(length as u64).read_to_end(&mut bytes)?;
    if bytes.len() < length {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|unit| u16::from_be_bytes([unit[0], unit[1]]))
        .collect();
    Ok(String::from_utf16_lossy(&units))
}

/// Packet 221: an event of the Evolutions protocol, as JSON.
pub fn event(json: &str) -> Result<Vec<u8>> {
    let units: Vec<u16> = json.encode_utf16().collect();
    ensure!(units.len() <= EVENT_LIMIT, "Event too long");
    let mut bytes = vec![221];
    bytes.write_java_int(units.len() as i32)?;
    bytes.extend(units.into_iter().flat_map(u16::to_be_bytes));
    Ok(bytes)
}

/// Packet 222: the server's ping, sent back.
pub fn server_ping(time: i64) -> Vec<u8> {
    let mut bytes = vec![222];
    bytes.extend(time.to_be_bytes());
    bytes
}

pub fn login(username: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![1];
    bytes.write_java_int(14)?;
    bytes.write_java_string16(username)?;
    bytes.write_java_long(0)?;
    bytes.write_java_byte(EVOLUTIONS_LOGIN_DIMENSION)?;
    Ok(bytes)
}

pub fn position(pose: Pose) -> Result<Vec<u8>> {
    position_with_ground(pose, false)
}

/// Packet255KickDisconnect("Quitting"), sent on leaving a server.
pub fn quit() -> Vec<u8> {
    let mut bytes = vec![255, 0, 8];
    bytes.extend("Quitting".encode_utf16().flat_map(u16::to_be_bytes));
    bytes
}

pub fn held_slot(slot: u8) -> Vec<u8> {
    vec![16, 0, slot]
}

pub fn swing(entity: i32) -> Vec<u8> {
    let mut bytes = vec![18];
    bytes.extend(entity.to_be_bytes());
    bytes.push(1);
    bytes
}

pub fn position_with_ground(pose: Pose, on_ground: bool) -> Result<Vec<u8>> {
    let mut bytes = vec![13];
    bytes.write_java_double(pose.feet.x)?;
    bytes.write_java_double(pose.feet.y)?;
    bytes.write_java_double(pose.feet.y + 1.62)?;
    bytes.write_java_double(pose.feet.z)?;
    bytes.write_java_float(pose.yaw)?;
    bytes.write_java_float(pose.pitch)?;
    bytes.write_all(&[u8::from(on_ground)])?;
    Ok(bytes)
}

pub fn riding(pose: Pose, motion: DVec3, on_ground: bool) -> Result<Vec<u8>> {
    let mut bytes = vec![13];
    for value in [motion.x, -999., -999., motion.z] {
        bytes.write_java_double(value)?;
    }
    bytes.write_java_float(pose.yaw)?;
    bytes.write_java_float(pose.pitch)?;
    bytes.push(u8::from(on_ground));
    Ok(bytes)
}
pub fn update_sign(pos: IVec3, lines: &[String; 4]) -> Result<Vec<u8>> {
    let mut bytes = vec![130];
    bytes.extend(pos.x.to_be_bytes());
    bytes.extend((pos.y as i16).to_be_bytes());
    bytes.extend(pos.z.to_be_bytes());
    for line in lines {
        ensure!(line.encode_utf16().count() <= 15, "Sign line too long");
        bytes.write_java_string16(line)?;
    }
    Ok(bytes)
}

pub mod alpha;
pub mod beta11;
pub mod server;

#[cfg(test)]
mod tests;
