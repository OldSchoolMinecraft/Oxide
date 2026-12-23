//! Beta 1.1_02, protocol 8. Alpha's strings, entities and dig stream with Beta's server-run
//! inventory windows, whose slot and click stacks carry their damage in one byte.

use super::*;
use alpha::{utf, write_utf};

pub fn read_packet(read: &mut impl Read) -> Result<Packet> {
    let id = byte(read).context("Reading server packet ID")?;
    read_packet_body(read, id).with_context(|| format!("Reading server packet 0x{id:02X}"))
}

fn read_packet_body(read: &mut impl Read, id: u8) -> Result<Packet> {
    let packet = match id {
        // Laid out as in Beta 1.7.3: the world's packets, then the windows'.
        0 | 4 | 6 | 8 | 10..=13 | 16 | 22 | 28..=34 | 38 | 39 | 50..=53 | 60 => {
            super::read_packet_body(read, id)?
        }
        100 | 101 | 104..=106 => super::read_packet_body(read, id)?,
        1..=3 | 9 | 18 | 20 | 21 | 23 | 24 | 255 => alpha::read_packet_body(read, id)?,
        5 => {
            let id = read.read_java_int()?;
            let slot = read.read_java_short()?;
            let item = read.read_java_short()?;
            ensure!((0..=4).contains(&slot), "Invalid entity equipment slot");
            Packet::Entity(Update::Equipment {
                id,
                slot: slot as u8,
                stack: (item > 0).then_some(ItemStack {
                    id: item as u16,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                }),
            })
        }
        103 => Packet::SetSlot {
            window: byte(read)?,
            slot: read.read_java_short()?,
            stack: item(read)?,
        },
        130 => {
            let pos = IVec3::new(
                read.read_java_int()?,
                i32::from(read.read_java_short()?),
                read.read_java_int()?,
            );
            let lines = [utf(read)?, utf(read)?, utf(read)?, utf(read)?];
            Packet::Sign { pos, lines }
        }
        _ => bail!(
            "Unsupported Beta 1.1_02 packet 0x{id:02x}; stopping before the stream can desynchronize"
        ),
    };
    Ok(packet)
}

fn item(read: &mut impl Read) -> Result<Option<ItemStack>> {
    let id = read.read_java_short()?;
    if id < 0 {
        return Ok(None);
    }
    Ok(Some(ItemStack {
        id: id as u16,
        count: byte(read)?,
        damage: u16::from(byte(read)?),
        enchants: Default::default(),
    }))
}

fn write_item(bytes: &mut Vec<u8>, stack: Option<ItemStack>) {
    match stack {
        Some(s) => {
            bytes.extend((s.id as i16).to_be_bytes());
            bytes.extend([s.count, s.damage as u8]);
        }
        None => bytes.extend((-1_i16).to_be_bytes()),
    }
}

pub fn login(username: &str) -> Result<Vec<u8>> {
    alpha::login_as(username, 8)
}

pub fn use_item(hit: Option<crate::targeting::BlockHit>, stack: Option<ItemStack>) -> Vec<u8> {
    let (pos, face) = hit.map_or((IVec3::splat(-1), 255), |h| (h.pos, h.face));
    let mut bytes = vec![15];
    bytes.extend(pos.x.to_be_bytes());
    bytes.push(pos.y as u8);
    bytes.extend(pos.z.to_be_bytes());
    bytes.push(face);
    write_item(&mut bytes, stack);
    bytes
}

/// Packet102 without Beta 1.7.3's shift flag: there is no shift-click.
pub fn window_click(
    window: u8,
    slot: i16,
    button: u8,
    action: i16,
    stack: Option<ItemStack>,
) -> Vec<u8> {
    let mut bytes = vec![102, window];
    bytes.extend(slot.to_be_bytes());
    bytes.push(button);
    bytes.extend(action.to_be_bytes());
    write_item(&mut bytes, stack);
    bytes
}

/// NetServerHandler turns a line over 15 characters into "!?".
pub fn update_sign(pos: IVec3, lines: &[String; 4]) -> Result<Vec<u8>> {
    let mut bytes = vec![130];
    bytes.extend(pos.x.to_be_bytes());
    bytes.extend((pos.y as i16).to_be_bytes());
    bytes.extend(pos.z.to_be_bytes());
    for line in lines {
        ensure!(line.encode_utf16().count() <= 15, "Sign line too long");
        write_utf(&mut bytes, line)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
