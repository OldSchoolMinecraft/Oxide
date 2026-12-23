//! Alpha 1.2.6, protocol 6. Strings are Java UTF, the client keeps its own inventory and
//! sends it, tile entities travel as NBT, and entities carry no metadata. Packets laid out
//! as in Beta are read by Beta's decoder.

use super::*;
use crate::nbt::Tag;

pub(super) fn utf(read: &mut impl Read) -> Result<String> {
    let length = read.read_java_short()? as u16;
    let mut raw = vec![0; usize::from(length)];
    read.read_exact(&mut raw)?;
    decode_modified_utf8(&raw)
}

pub(super) fn write_utf(bytes: &mut Vec<u8>, value: &str) -> Result<()> {
    crate::nbt::write_string(bytes, value)
}

pub fn read_packet(read: &mut impl Read) -> Result<Packet> {
    let id = byte(read).context("Reading server packet ID")?;
    read_packet_body(read, id).with_context(|| format!("Reading server packet 0x{id:02X}"))
}

pub(super) fn read_packet_body(read: &mut impl Read, id: u8) -> Result<Packet> {
    let packet = match id {
        0 | 4 | 6 | 10..=13 | 22 | 28..=34 | 38 | 39 | 50..=53 | 60 => {
            super::read_packet_body(read, id)?
        }
        1 => {
            let entity = read.read_java_int()?;
            utf(read)?;
            utf(read)?;
            Packet::Login {
                entity,
                seed: read.read_java_long()?,
                dimension: read.read_java_byte()?,
            }
        }
        2 => Packet::Handshake(utf(read)?),
        3 => Packet::Chat(utf(read)?),
        5 => {
            let kind = read.read_java_int()?;
            let count = read.read_java_short()?;
            ensure!((0..=256).contains(&count), "Invalid inventory size");
            let stacks = (0..count).map(|_| item(read)).collect::<Result<_>>()?;
            Packet::PlayerInventory { kind, stacks }
        }
        8 => Packet::Health(i16::from(read.read_java_byte()?)),
        9 => Packet::Respawn(None),
        16 => {
            let id = read.read_java_int()?;
            let item = read.read_java_short()?;
            Packet::Entity(Update::Equipment {
                id,
                slot: 0,
                stack: (item > 0).then_some(ItemStack {
                    id: item as u16,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                }),
            })
        }
        17 => {
            let id = read.read_java_short()?;
            let count = byte(read)?;
            let damage = read.read_java_short()?;
            if id > 0 && count > 0 {
                Packet::Pickup(ItemStack {
                    id: id as u16,
                    count,
                    damage: damage as u16,
                    enchants: Default::default(),
                })
            } else {
                Packet::Ignored
            }
        }
        // NetClientHandler.handleArmAnimation: 100 and up set the riding, burning and sneaking
        // looks of another entity.
        18 => {
            let entity = read.read_java_int()?;
            let kind = byte(read)?;
            match kind {
                100..=105 => Packet::EntityFlag {
                    entity,
                    mask: [4, 1, 2][usize::from(kind - 100) / 2],
                    on: kind % 2 == 0,
                },
                _ => Packet::Animation { entity, kind },
            }
        }
        20 => {
            let id = read.read_java_int()?;
            let name = utf(read)?;
            let position = fixed_position(read)?;
            let yaw = angle(read)?;
            let pitch = angle(read)?;
            let held = read.read_java_short()?;
            Packet::Entity(Update::EquippedSpawn {
                held: (held > 0).then_some(ItemStack {
                    id: held as u16,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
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
                        damage: 0,
                        count,
                    },
                    position,
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                }),
            })
        }
        23 => {
            let id = read.read_java_int()?;
            let kind = byte(read)?;
            let position = fixed_position(read)?;
            Packet::Entity(Update::Spawn {
                id,
                kind: Kind::Object { kind },
                position,
                yaw: 0.,
                pitch: 0.,
                metadata: Metadata::new(),
            })
        }
        24 => {
            let id = read.read_java_int()?;
            let kind = byte(read)?;
            let position = fixed_position(read)?;
            Packet::Entity(Update::Spawn {
                id,
                kind: Kind::Mob(kind),
                position,
                yaw: angle(read)?,
                pitch: angle(read)?,
                metadata: Metadata::new(),
            })
        }
        59 => {
            let pos = IVec3::new(
                read.read_java_int()?,
                i32::from(read.read_java_short()?),
                read.read_java_int()?,
            );
            let length = read.read_java_short()? as u16;
            let mut raw = vec![0; usize::from(length)];
            read.read_exact(&mut raw)?;
            Packet::TileEntity {
                pos,
                data: crate::nbt::read_gzip(&raw)?,
            }
        }
        255 => Packet::Disconnect(utf(read)?),
        _ => bail!(
            "Unsupported Alpha packet 0x{id:02x}; stopping before the stream can desynchronize"
        ),
    };
    Ok(packet)
}

pub fn handshake(username: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![2];
    write_utf(&mut bytes, username)?;
    Ok(bytes)
}

/// NetClientHandler.handleHandshake: protocol 6 and the fixed password "Password".
pub fn login(username: &str) -> Result<Vec<u8>> {
    login_as(username, 6)
}

pub(super) fn login_as(username: &str, protocol: i32) -> Result<Vec<u8>> {
    let mut bytes = vec![1];
    bytes.write_java_int(protocol)?;
    write_utf(&mut bytes, username)?;
    write_utf(&mut bytes, "Password")?;
    bytes.write_java_long(0)?;
    bytes.write_java_byte(0)?;
    Ok(bytes)
}

/// NetServerHandler.handleChat kicks for more than 100 characters or any outside this set,
/// which GuiChat never lets the player type.
const CHAT_CHARACTERS: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_'abcdefghijklmnopqrstuvwxyz{|}~\u{2302}ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»";

pub fn chat(message: &str) -> Result<Vec<u8>> {
    let message: String = message
        .chars()
        .filter(|c| CHAT_CHARACTERS.contains(*c))
        .collect();
    ensure!(
        !message.trim().is_empty() && message.encode_utf16().count() <= 100,
        "Invalid chat message"
    );
    let mut bytes = vec![3];
    write_utf(&mut bytes, &message)?;
    Ok(bytes)
}

pub fn quit() -> Vec<u8> {
    let mut bytes = vec![255];
    write_utf(&mut bytes, "Quitting").expect("a short string");
    bytes
}

/// PlayerControllerMP: 0 starts, 1 continues every tick, 2 lets go (at the origin),
/// 3 says the client broke it.
pub fn digging(status: u8, pos: IVec3, face: u8) -> Result<Vec<u8>> {
    ensure!(
        status <= 3 && (0..128).contains(&pos.y) && face < 6,
        "Invalid digging command"
    );
    let mut bytes = vec![14, status];
    bytes.extend(pos.x.to_be_bytes());
    bytes.push(pos.y as u8);
    bytes.extend(pos.z.to_be_bytes());
    bytes.push(face);
    Ok(bytes)
}

pub fn release() -> Vec<u8> {
    vec![14, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Packet15Place: the held item's ID, and the block clicked or -1s and 255 for the air.
pub fn place(item: Option<ItemStack>, hit: Option<crate::targeting::BlockHit>) -> Vec<u8> {
    let (pos, face) = hit.map_or((IVec3::splat(-1), 255), |h| (h.pos, h.face));
    let mut bytes = vec![15];
    bytes.extend(item.map_or(-1, |s| s.id as i16).to_be_bytes());
    bytes.extend(pos.x.to_be_bytes());
    bytes.push(pos.y as u8);
    bytes.extend(pos.z.to_be_bytes());
    bytes.push(face);
    bytes
}

/// Packet16BlockItemSwitch: the held item's ID, or 0 for none.
pub fn held_item(id: u16) -> Vec<u8> {
    let mut bytes = vec![16, 0, 0, 0, 0];
    bytes.extend((id as i16).to_be_bytes());
    bytes
}

pub fn inventory(kind: i32, stacks: &[Option<ItemStack>]) -> Vec<u8> {
    let mut bytes = vec![5];
    bytes.extend(kind.to_be_bytes());
    bytes.extend((stacks.len() as i16).to_be_bytes());
    for &stack in stacks {
        write_item(&mut bytes, stack);
    }
    bytes
}

/// Packet21PickupSpawn from the client: an item it threw, which the server spawns.
pub fn drop(entity: i32, stack: ItemStack, position: DVec3, motion: DVec3) -> Vec<u8> {
    let mut bytes = vec![21];
    bytes.extend(entity.to_be_bytes());
    bytes.extend((stack.id as i16).to_be_bytes());
    bytes.push(stack.count);
    for v in position.to_array() {
        bytes.extend(((v * 32.).floor() as i32).to_be_bytes());
    }
    for v in motion.to_array() {
        bytes.push((v * 128.) as i32 as u8);
    }
    bytes
}

/// Packet59ComplexEntity from the client: a tile entity it changed.
pub fn tile_entity(pos: IVec3, data: &Tag) -> Result<Vec<u8>> {
    let raw = crate::nbt::write_gzip(data)?;
    ensure!(raw.len() <= 32767, "Tile entity too large");
    let mut bytes = vec![59];
    bytes.extend(pos.x.to_be_bytes());
    bytes.extend((pos.y as i16).to_be_bytes());
    bytes.extend(pos.z.to_be_bytes());
    bytes.extend((raw.len() as i16).to_be_bytes());
    bytes.extend(raw);
    Ok(bytes)
}

pub fn animation(entity: i32, kind: u8) -> Vec<u8> {
    let mut bytes = vec![18];
    bytes.extend(entity.to_be_bytes());
    bytes.push(kind);
    bytes
}

/// NetLoginHandler's kick for a protocol older than the server's.
pub const OUTDATED: &str = "Outdated client!";

/// Whether the first bytes of a reply to Beta's handshake are an Alpha server's: Alpha writes
/// a packet 2 or 255 string as UTF-8, where Beta's UTF-16 starts with a zero byte.
pub fn replied(head: [u8; 4]) -> bool {
    matches!(head[0], 2 | 255) && head[3] != 0
}

#[cfg(test)]
mod tests;
