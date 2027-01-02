//! The server's side of Beta 1.7.3's protocol 14, for a world hosted for friends: reads what
//! a client sends and writes what a server does. The client's side is the parent module.
//!
//! A guest's bytes are not trusted: lengths have Beta's own limits, and a value the game could
//! not have sent is an error, after which the connection must end (packets have no frames).

use super::*;
use crate::chunk::{CHUNK_HEIGHT, Chunk};

/// NetServerHandler.handleFlying's "Illegal position".
const FARTHEST: f64 = 3.2e7;
/// Java's id for a click outside the window.
const OUTSIDE: i16 = -999;
/// The most a window can have: 127 of its own and the player's 36.
const MOST_SLOTS: i16 = 127 + 36;

/// What a client sent. Entity ids it gives for itself are left out: the host knows whose
/// connection it is. Yaw and pitch are in degrees, as in `Pose`.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientPacket {
    KeepAlive,
    Login {
        /// 14 for Beta 1.7.3. Another one is refused by the host, which can say why.
        protocol: i32,
        username: String,
        /// `EVOLUTIONS_LOGIN_DIMENSION` from an Oxide client.
        dimension: i8,
    },
    Handshake(String),
    /// At most 100 UTF-16 units, without control characters.
    Chat(String),
    UseEntity {
        target: i32,
        attack: bool,
    },
    Respawn,
    /// Packets 10-13; a missing part has not changed.
    Move {
        feet: Option<DVec3>,
        look: Option<(f32, f32)>,
        on_ground: bool,
    },
    /// Movement on a vehicle: the push the player gives (y is 0), not a place.
    Riding {
        motion: DVec3,
        look: Option<(f32, f32)>,
        on_ground: bool,
    },
    /// Status 0 starts, 1 gives up and 2 finishes; 3 asks what the block is.
    Dig {
        status: u8,
        pos: IVec3,
        face: u8,
    },
    /// One of the held item.
    DropItem,
    /// The right button, on a block's face or in the air. The stack is what the client
    /// believes it holds.
    Place {
        hit: Option<(IVec3, u8)>,
        stack: Option<ItemStack>,
    },
    HeldSlot(u8),
    Swing,
    Sneak(bool),
    WakeUp,
    /// Packet 27, which neither Beta's client nor Oxide sends.
    Input {
        strafe: f32,
        forward: f32,
        look: (f32, f32),
        /// The packet's two flags, in its order.
        flags: (bool, bool),
    },
    CloseWindow(u8),
    Click {
        window: u8,
        /// -999 is outside the window.
        slot: i16,
        button: u8,
        action: i16,
        shift: bool,
        /// What the client believes the click took hold of.
        stack: Option<ItemStack>,
    },
    Transaction {
        window: u8,
        action: i16,
        accepted: bool,
    },
    Sign {
        pos: IVec3,
        lines: [String; 4],
    },
    /// Packet 255: the client is leaving.
    Quit(String),
}

/// Reads one packet, waiting for all of it: for a reader thread on a blocking stream. It takes
/// no byte past the packet's end and never more than a few hundred.
pub fn read_client_packet(read: &mut impl Read) -> Result<ClientPacket> {
    let id = byte(read).context("Reading client packet ID")?;
    read_client_body(read, id).with_context(|| format!("Reading client packet 0x{id:02X}"))
}

fn read_client_body(read: &mut impl Read, id: u8) -> Result<ClientPacket> {
    let packet = match id {
        0 => ClientPacket::KeepAlive,
        1 => {
            let protocol = read.read_java_int()?;
            let username = read.read_java_string16(16)?;
            read.read_java_long()?;
            ClientPacket::Login {
                protocol,
                username,
                dimension: read.read_java_byte()?,
            }
        }
        2 => ClientPacket::Handshake(read.read_java_string16(32)?),
        3 => {
            let message = read.read_java_string16(119)?;
            ensure!(
                message.encode_utf16().count() <= 100 && !message.chars().any(char::is_control),
                "Invalid chat message"
            );
            ClientPacket::Chat(message)
        }
        7 => {
            read.read_java_int()?;
            let target = read.read_java_int()?;
            let button = byte(read)?;
            ensure!(button <= 1, "Invalid button on an entity");
            ClientPacket::UseEntity {
                target,
                attack: button == 1,
            }
        }
        9 => {
            byte(read)?;
            ClientPacket::Respawn
        }
        10 => ClientPacket::Move {
            feet: None,
            look: None,
            on_ground: read.read_java_boolean()?,
        },
        11 | 13 => {
            // Feet before eyes, unlike the server's own packet.
            let x = read.read_java_double()?;
            let y = read.read_java_double()?;
            let stance = read.read_java_double()?;
            let z = read.read_java_double()?;
            let look = if id == 13 { Some(look(read)?) } else { None };
            let on_ground = read.read_java_boolean()?;
            // Written so that NaN fails too.
            let near = |v: f64| v.abs() <= FARTHEST;
            ensure!(near(x) && near(y) && near(z), "Illegal position");
            if y == -999. && stance == -999. {
                ClientPacket::Riding {
                    motion: DVec3::new(x, 0., z),
                    look,
                    on_ground,
                }
            } else {
                ensure!((0.1..=1.65).contains(&(stance - y)), "Illegal stance");
                ClientPacket::Move {
                    feet: Some(DVec3::new(x, y, z)),
                    look,
                    on_ground,
                }
            }
        }
        12 => ClientPacket::Move {
            feet: None,
            look: Some(look(read)?),
            on_ground: read.read_java_boolean()?,
        },
        14 => {
            let status = byte(read)?;
            let pos = block_position(read)?;
            let face = byte(read)?;
            match status {
                // The rest says nothing.
                4 => ClientPacket::DropItem,
                0..=3 => ClientPacket::Dig {
                    status,
                    pos: placed(pos)?,
                    face: faced(face)?,
                },
                _ => bail!("Invalid digging status"),
            }
        }
        15 => {
            let pos = block_position(read)?;
            let face = byte(read)?;
            let stack = item(read)?;
            // At the air everything is -1.
            let hit = if face == 255 {
                None
            } else {
                Some((placed(pos)?, faced(face)?))
            };
            ClientPacket::Place { hit, stack }
        }
        16 => {
            let slot = read.read_java_short()?;
            ensure!((0..9).contains(&slot), "Invalid hotbar slot");
            ClientPacket::HeldSlot(slot as u8)
        }
        18 => {
            read.read_java_int()?;
            ensure!(byte(read)? == 1, "Invalid player animation");
            ClientPacket::Swing
        }
        19 => {
            read.read_java_int()?;
            match byte(read)? {
                1 => ClientPacket::Sneak(true),
                2 => ClientPacket::Sneak(false),
                3 => ClientPacket::WakeUp,
                _ => bail!("Invalid player action"),
            }
        }
        27 => {
            let strafe = read.read_java_float()?;
            let forward = read.read_java_float()?;
            ensure!(
                strafe.is_finite() && forward.is_finite(),
                "Invalid player input"
            );
            // Pitch comes first here.
            let pitch = read.read_java_float()?;
            let yaw = read.read_java_float()?;
            ClientPacket::Input {
                strafe,
                forward,
                look: turned(yaw, pitch)?,
                flags: (read.read_java_boolean()?, read.read_java_boolean()?),
            }
        }
        101 => ClientPacket::CloseWindow(byte(read)?),
        102 => {
            let window = byte(read)?;
            let slot = read.read_java_short()?;
            let button = byte(read)?;
            ensure!(
                slot == OUTSIDE || (0..MOST_SLOTS).contains(&slot),
                "Invalid window slot"
            );
            ensure!(button <= 1, "Invalid button in a window");
            ClientPacket::Click {
                window,
                slot,
                button,
                action: read.read_java_short()?,
                shift: read.read_java_boolean()?,
                stack: item(read)?,
            }
        }
        106 => ClientPacket::Transaction {
            window: byte(read)?,
            action: read.read_java_short()?,
            accepted: read.read_java_boolean()?,
        },
        130 => {
            let pos = placed(IVec3::new(
                read.read_java_int()?,
                i32::from(read.read_java_short()?),
                read.read_java_int()?,
            ))?;
            let mut lines: [String; 4] = Default::default();
            for line in &mut lines {
                *line = read.read_java_string16(15)?;
                // NetServerHandler.handleUpdateSign, for characters a sign cannot have.
                if line.chars().any(char::is_control) {
                    *line = "!?".to_owned();
                }
            }
            ClientPacket::Sign { pos, lines }
        }
        255 => ClientPacket::Quit(read.read_java_string16(100)?),
        _ => bail!("Unknown client packet"),
    };
    Ok(packet)
}

fn look(read: &mut impl Read) -> Result<(f32, f32)> {
    let yaw = read.read_java_float()?;
    turned(yaw, read.read_java_float()?)
}

/// Entity.setRotation keeps angles within a turn. The simulation steps angles round by whole
/// turns, which a huge one would never finish.
fn turned(yaw: f32, pitch: f32) -> Result<(f32, f32)> {
    ensure!(yaw.is_finite() && pitch.is_finite(), "Invalid player look");
    Ok((yaw % 360., pitch.clamp(-90., 90.)))
}

fn block_position(read: &mut impl Read) -> Result<IVec3> {
    Ok(IVec3::new(
        read.read_java_int()?,
        i32::from(byte(read)?),
        read.read_java_int()?,
    ))
}

/// A block's place that is in the world, with room to step to its neighbours.
fn placed(pos: IVec3) -> Result<IVec3> {
    let near = -(FARTHEST as i32)..=FARTHEST as i32;
    ensure!(
        near.contains(&pos.x) && near.contains(&pos.z) && (0..CHUNK_HEIGHT as i32).contains(&pos.y),
        "Block outside the world"
    );
    Ok(pos)
}

fn faced(face: u8) -> Result<u8> {
    ensure!(face < 6, "Invalid block face");
    Ok(face)
}

/// A packet being written.
struct Out(Vec<u8>);

impl Out {
    fn new(id: u8) -> Self {
        Self(vec![id])
    }
    fn byte(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn bytes(mut self, v: &[u8]) -> Self {
        self.0.extend(v);
        self
    }
    fn short(self, v: i16) -> Self {
        self.bytes(&v.to_be_bytes())
    }
    fn int(self, v: i32) -> Self {
        self.bytes(&v.to_be_bytes())
    }
    fn long(self, v: i64) -> Self {
        self.bytes(&v.to_be_bytes())
    }
    fn float(self, v: f32) -> Self {
        self.bytes(&v.to_be_bytes())
    }
    fn double(self, v: f64) -> Self {
        self.bytes(&v.to_be_bytes())
    }
    /// Cut to what the reader of the packet takes: too long a name is no reason to drop a guest.
    fn string(self, text: &str, limit: usize) -> Self {
        let units: Vec<u16> = shortened(text, limit).encode_utf16().collect();
        units.iter().fold(self.short(units.len() as i16), |b, c| {
            b.bytes(&c.to_be_bytes())
        })
    }
    fn item(mut self, stack: Option<ItemStack>) -> Self {
        // An id past a Java short would read as no item, and leave the rest of it in the stream.
        write_item(&mut self.0, stack.filter(|s| i16::try_from(s.id).is_ok()));
        self
    }
    fn block(self, pos: IVec3) -> Self {
        self.int(pos.x).byte(pos.y as u8).int(pos.z)
    }
    fn tall_block(self, pos: IVec3) -> Self {
        self.int(pos.x).short(pos.y as i16).int(pos.z)
    }
    fn ints(self, v: IVec3) -> Self {
        self.int(v.x).int(v.y).int(v.z)
    }
    fn velocity(self, v: DVec3) -> Self {
        let short = |v: f64| (v.clamp(-3.9, 3.9) * 8000.) as i16;
        self.short(short(v.x)).short(short(v.y)).short(short(v.z))
    }
    fn signed(self, v: impl IntoIterator<Item = i8>) -> Self {
        v.into_iter().fold(self, |b, v| b.byte(v as u8))
    }
    fn metadata(self, values: &Metadata) -> Self {
        // Five bits of index; every value this client uses is a byte, type 0.
        (values.iter().filter(|(index, _)| **index < 32))
            .fold(self, |b, (&index, &value)| b.byte(index).byte(value))
            .byte(127)
    }
}

/// The start of a text, at most so many UTF-16 units.
fn shortened(text: &str, limit: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > limit
    });
    end.map_or(text, |(end, _)| &text[..end])
}

/// A position as entity packets carry it, in 32nds of a block. A tracker sends the differences
/// of these, so that no rounding adds up.
pub fn fixed(position: DVec3) -> IVec3 {
    (position * 32.).floor().as_ivec3()
}

/// An angle in radians as entity packets carry it, in 256ths of a turn.
pub fn turn(radians: f32) -> i8 {
    // To the nearest, where Java cuts: an angle read from a packet then gives its byte again.
    (radians * 256. / std::f32::consts::TAU).round() as i32 as i8
}

pub fn keep_alive() -> Vec<u8> {
    vec![0]
}

/// The answer to a client's login: its own entity, the world's seed and its dimension.
pub fn login(entity: i32, seed: i64, dimension: i8) -> Vec<u8> {
    let b = Out::new(1).int(entity).string("", 16);
    b.long(seed).byte(dimension as u8).0
}

/// The answer to a client's handshake: no name is checked with Mojang.
pub fn handshake() -> Vec<u8> {
    Out::new(2).string("-", 32).0
}

pub fn chat(message: &str) -> Vec<u8> {
    Out::new(3).string(message, 119).0
}

pub fn time(time: i64) -> Vec<u8> {
    Out::new(4).long(time).0
}

/// Slots as `Entity::equipment` has them: hand, boots, leggings, chestplate, helmet.
pub fn equipment(entity: i32, slot: u8, stack: Option<ItemStack>) -> Vec<u8> {
    let stack = stack.filter(|s| i16::try_from(s.id).is_ok());
    let (id, damage) = stack.map_or((-1, 0), |s| (s.id as i16, s.damage as i16));
    let b = Out::new(5).int(entity).short(i16::from(slot));
    b.short(id).short(damage).0
}

/// Where compasses point.
pub fn spawn_point(pos: IVec3) -> Vec<u8> {
    Out::new(6).ints(pos).0
}

pub fn health(health: i16) -> Vec<u8> {
    Out::new(8).short(health).0
}

pub fn respawn(dimension: i8) -> Vec<u8> {
    Out::new(9).byte(dimension as u8).0
}

/// Puts the player somewhere. The client answers with the same place.
pub fn position(pose: Pose, on_ground: bool) -> Vec<u8> {
    // Eyes before feet, unlike the client's own packet.
    let b = Out::new(13)
        .double(pose.feet.x)
        .double(pose.feet.y + 1.62)
        .double(pose.feet.y)
        .double(pose.feet.z);
    let b = b.float(pose.yaw).float(pose.pitch);
    b.byte(u8::from(on_ground)).0
}

/// A player lies down in the bed whose head is here.
pub fn sleep(entity: i32, bed: IVec3) -> Vec<u8> {
    Out::new(17).int(entity).byte(0).block(bed).0
}

/// 1 swings the arm, 2 is hurt and 3 gets up.
pub fn animation(entity: i32, kind: u8) -> Vec<u8> {
    Out::new(18).int(entity).byte(kind).0
}

/// Packet 20, 21, 23, 24 or 25, as the kind has it. Angles are in radians and the position is
/// the entity's own (a painting's its centre), as in `Update::Spawn`. What a kind's packet has
/// no room for must follow in others:
/// - a player: `metadata`, `velocity`, and `equipment` for what it wears and holds;
/// - an item, object or painting: `metadata`, and for all but arrows and fireballs the angles;
/// - a mob: `velocity`.
pub fn spawn(
    id: i32,
    kind: &Kind,
    position: DVec3,
    yaw: f32,
    pitch: f32,
    velocity: DVec3,
    metadata: &Metadata,
) -> Vec<u8> {
    let at = fixed(position);
    match kind {
        Kind::Player(name) => {
            let b = Out::new(20).int(id).string(name, 16).ints(at);
            b.signed([turn(yaw), turn(pitch)]).short(0).0
        }
        Kind::Item {
            id: item,
            damage,
            count,
        } => {
            let b = Out::new(21).int(id).short(*item).byte(*count);
            let b = b.short(*damage).ints(at);
            // Past a block a tick Java's cast turns the motion about; here it stops at the most.
            b.signed((velocity * 128.).to_array().map(|v| v as i8)).0
        }
        Kind::Object { kind } => {
            let b = Out::new(23).int(id).byte(*kind).ints(at);
            // Velocity comes only with a thrower. Beta names an arrow's own id when it has
            // none; this client does not look at who it is.
            if velocity == DVec3::ZERO || id <= 0 {
                b.int(0).0
            } else {
                b.int(id).velocity(velocity).0
            }
        }
        Kind::Mob(kind) => {
            let b = Out::new(24).int(id).byte(*kind).ints(at);
            b.signed([turn(yaw), turn(pitch)]).metadata(metadata).0
        }
        Kind::Modded {
            number,
            width,
            height,
            body,
        } => {
            use super::creature;
            let name = crate::content::mob_name(*number).unwrap_or_default();
            let b = Out::new(24).int(id).byte(creature::KIND).ints(at);
            let b = b.signed([turn(yaw), turn(pitch)]);
            let b = b.byte(4 << 5 | creature::NAME).string(&name, 32767);
            let b = b.byte(1 << 5 | creature::WIDTH).short(*width as i16);
            let b = b.byte(1 << 5 | creature::HEIGHT).short(*height as i16);
            let b = b.byte(creature::BODY).byte(u8::from(*body));
            b.metadata(metadata).0
        }
        Kind::Painting {
            title, direction, ..
        } => painting(
            id,
            title,
            painting_block(title, *direction, position),
            *direction,
        ),
    }
}

/// A painting by the block it hangs on.
pub fn painting(id: i32, title: &str, block: IVec3, direction: u8) -> Vec<u8> {
    let b = Out::new(25).int(id).string(title, 64).ints(block);
    b.int(i32::from(direction & 3)).0
}

/// The block a painting hangs on, from its centre: `read_packet`'s reckoning backwards.
fn painting_block(title: &str, direction: u8, centre: DVec3) -> IVec3 {
    let (width, height) = crate::targeting::painting_size(title);
    let middle = |size: u16| if size == 32 || size == 64 { 0.5 } else { 0. };
    let (out, across) = match direction & 3 {
        0 => (DVec3::NEG_Z, DVec3::NEG_X),
        1 => (DVec3::NEG_X, DVec3::Z),
        2 => (DVec3::Z, DVec3::X),
        _ => (DVec3::X, DVec3::NEG_Z),
    };
    let corner = centre
        - out * 0.5625
        - across * middle(width)
        - DVec3::Y * middle(height)
        - DVec3::splat(0.5);
    corner.round().as_ivec3()
}

/// An item flies to who picked it up. `remove` follows it.
pub fn collect(item: i32, collector: i32) -> Vec<u8> {
    Out::new(22).int(item).int(collector).0
}

pub fn velocity(entity: i32, velocity: DVec3) -> Vec<u8> {
    Out::new(28).int(entity).velocity(velocity).0
}

pub fn remove(entity: i32) -> Vec<u8> {
    Out::new(29).int(entity).0
}

/// A step, the difference of two `fixed` positions.
pub fn step(entity: i32, delta: [i8; 3]) -> Vec<u8> {
    Out::new(31).int(entity).signed(delta).0
}

/// Yaw and pitch, each from `turn`.
pub fn look_to(entity: i32, look: [i8; 2]) -> Vec<u8> {
    Out::new(32).int(entity).signed(look).0
}

pub fn step_and_look(entity: i32, delta: [i8; 3], look: [i8; 2]) -> Vec<u8> {
    Out::new(33).int(entity).signed(delta).signed(look).0
}

/// Angles are in radians.
pub fn teleport(entity: i32, position: DVec3, yaw: f32, pitch: f32) -> Vec<u8> {
    let b = Out::new(34).int(entity).ints(fixed(position));
    b.signed([turn(yaw), turn(pitch)]).0
}

/// 2 is hurt, 3 dies, 6 and 7 are taming's smoke and hearts, and 8 is a wolf shaking.
pub fn status(entity: i32, status: u8) -> Vec<u8> {
    Out::new(38).int(entity).byte(status).0
}

/// Seats an entity on a vehicle, or takes it off.
pub fn attach(entity: i32, vehicle: Option<i32>) -> Vec<u8> {
    Out::new(39).int(entity).int(vehicle.unwrap_or(-1)).0
}

pub fn metadata(entity: i32, values: &Metadata) -> Vec<u8> {
    Out::new(40).int(entity).metadata(values).0
}

/// The numbers a mod's creature is drawn by.
pub fn shown(entity: i32, values: &[f32; 8]) -> Vec<u8> {
    let b = Out::new(40).int(entity);
    (values.iter().zip(super::creature::SHOWN..))
        .fold(b, |b, (&value, index)| {
            // One that is no number would lose the rest.
            let value = if value.is_finite() { value } else { 0. };
            b.byte(3 << 5 | index).float(value)
        })
        .byte(127)
        .0
}

/// Whether the client is to keep a chunk; `chunk` follows when it is.
pub fn chunk_state(cx: i32, cz: i32, loaded: bool) -> Vec<u8> {
    Out::new(50).int(cx).int(cz).byte(u8::from(loaded)).0
}

/// A whole chunk with its light. Its signs' texts go in `sign`s after it.
pub fn chunk(cx: i32, cz: i32, chunk: &Chunk) -> Result<Vec<u8>> {
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    for plane in [
        &chunk.block,
        &chunk.metadata.inner,
        &chunk.block_light.inner,
        &chunk.sky_light.inner,
    ] {
        zlib.write_all(plane)?;
    }
    let data = zlib.finish()?;
    let b = Out::new(51).tall_block(IVec3::new(cx << 4, 0, cz << 4));
    let b = b.bytes(&[15, CHUNK_HEIGHT as u8 - 1, 15]);
    Ok(b.int(data.len() as i32).bytes(&data).0)
}

/// Blocks of one chunk that changed, by their places in the world. Any outside the world's
/// height are left out.
pub fn blocks(cx: i32, cz: i32, blocks: &[(IVec3, u8, u8)]) -> Vec<u8> {
    let blocks: Vec<_> = (blocks.iter())
        .filter(|(pos, ..)| (0..CHUNK_HEIGHT as i32).contains(&pos.y))
        .take(usize::from(u16::MAX))
        .collect();
    let b = Out::new(52).int(cx).int(cz).short(blocks.len() as i16);
    let b = blocks.iter().fold(b, |b, (pos, ..)| {
        b.short(((pos.x & 15) << 12 | (pos.z & 15) << 8 | pos.y) as i16)
    });
    let b = blocks.iter().fold(b, |b, (_, id, _)| b.byte(*id));
    blocks.iter().fold(b, |b, (.., meta)| b.byte(*meta)).0
}

pub fn block(pos: IVec3, id: u8, meta: u8) -> Vec<u8> {
    Out::new(53).block(pos).byte(id).byte(meta).0
}

/// A note block's instrument and note, or a piston's push and direction.
pub fn block_action(pos: IVec3, action: u8, parameter: u8) -> Vec<u8> {
    let b = Out::new(54).tall_block(pos);
    b.byte(action).byte(parameter).0
}

/// An explosion and the blocks it takes, by their places in the world.
pub fn explosion(position: DVec3, strength: f32, blocks: &[IVec3]) -> Vec<u8> {
    let centre = position.as_ivec3(); // Java's cast, toward zero.
    let offsets: Vec<[i8; 3]> = (blocks.iter())
        .filter_map(|&pos| {
            let [x, y, z] = pos.wrapping_sub(centre).to_array().map(i8::try_from);
            Some([x.ok()?, y.ok()?, z.ok()?])
        })
        .collect();
    let b = Out::new(60).double(position.x).double(position.y);
    let b = b.double(position.z).float(strength);
    let b = b.int(offsets.len() as i32);
    offsets.into_iter().fold(b, Out::signed).0
}

/// A sound or a puff: World.playAuxSFX's ids.
pub fn effect(id: i32, pos: IVec3, data: i32) -> Vec<u8> {
    Out::new(61).int(id).block(pos).int(data).0
}

/// 0 is a bed that cannot be found, 1 the start of rain and 2 its end.
pub fn weather(kind: u8) -> Vec<u8> {
    Out::new(70).byte(kind).0
}

pub fn lightning(id: i32, position: DVec3) -> Vec<u8> {
    Out::new(71).int(id).byte(1).ints(fixed(position)).0
}

/// A window's kind is 0 for a chest, 1 a workbench, 2 a furnace and 3 a dispenser. It has at
/// most 127 slots besides the player's.
pub fn open_window(id: u8, kind: u8, title: &str, slots: u8) -> Result<Vec<u8>> {
    let mut b = Out::new(100).byte(id).byte(kind);
    alpha::write_utf(&mut b.0, shortened(title, 256))?;
    Ok(b.byte(slots.min(127)).0)
}

pub fn close_window(id: u8) -> Vec<u8> {
    Out::new(101).byte(id).0
}

/// One slot of a window; window 255 and slot -1 are the stack on the pointer.
pub fn set_slot(window: u8, slot: i16, stack: Option<ItemStack>) -> Vec<u8> {
    Out::new(103).byte(window).short(slot).item(stack).0
}

/// All of a window's slots; window 0 is the player's own.
pub fn window_items(window: u8, stacks: &[Option<ItemStack>]) -> Vec<u8> {
    // The client takes no more.
    let stacks = &stacks[..stacks.len().min(4096)];
    let b = Out::new(104).byte(window).short(stacks.len() as i16);
    stacks.iter().fold(b, |b, stack| b.item(*stack)).0
}

/// A furnace's arrow (0), flame (1) or the time its fuel burns (2).
pub fn window_progress(window: u8, property: i16, value: i16) -> Vec<u8> {
    let b = Out::new(105).byte(window);
    b.short(property).short(value).0
}

/// Whether a click did what the client expected. One refused is followed by `window_items`.
pub fn transaction(window: u8, action: i16, accepted: bool) -> Vec<u8> {
    let b = Out::new(106).byte(window);
    b.short(action).byte(u8::from(accepted)).0
}

pub fn sign(pos: IVec3, lines: &[String; 4]) -> Vec<u8> {
    let b = Out::new(130).tall_block(pos);
    lines.iter().fold(b, |b, line| b.string(line, 15)).0
}

/// Ends the connection, and says why.
pub fn kick(reason: &str) -> Vec<u8> {
    Out::new(255).string(reason, 100).0
}

#[cfg(test)]
mod tests;
