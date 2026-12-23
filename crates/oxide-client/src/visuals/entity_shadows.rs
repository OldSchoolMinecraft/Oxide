//! Render.renderShadow: Beta's clamped texture projected onto normal blocks.
use crate::{
    entities::{Entities, Entity, Kind},
    mesh::Mesh,
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
use web_time::Instant;

fn normal_block(id: u8) -> bool {
    static NORMAL: crate::content::Table<[bool; 256]> = crate::content::Table::new();
    NORMAL.get(|| {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-shadows.json")).unwrap();
        let mut normal = [false; 256];
        for id in data["normal_blocks"].as_array().unwrap() {
            normal[id.as_u64().unwrap() as usize] = true;
        }
        // A whole cube a mod added is as Beta's own.
        if let Some(content) = crate::content::current() {
            for (&id, kind) in &content.blocks {
                normal[usize::from(id)] = kind.shape == crate::content::Shape::Cube;
            }
        }
        normal
    })[usize::from(id)]
}

// Radius, opacity multiplier, Entity.getShadowSize (vertical search offset).
fn properties(entity: &Entity) -> Option<(f32, f32, f32)> {
    Some(match entity.kind {
        Kind::Player(_) => (0.5, 1., 0.), // EntityOtherPlayerMP override
        Kind::Item { .. } => (0.15, 0.75, 0.125),
        // RenderXPOrb.
        Kind::Object { kind: 2 } => (0.15, 0.75, 0.25),
        Kind::Object {
            kind: 1 | 10..=12 | 50 | 70 | 71,
        } => (0.5, 1., 0.),
        Kind::Mob(id) => match id {
            48 | 49 | 50 | 51 | 54 | 57 => (0.5, 1., 0.9),
            52 => (1., 1., 0.45),
            53 => (3., 1., 1.8_f32 * 6. / 2.),
            55 => (0.25, 1., f32::from(entity.byte(16).max(1)) * 0.6 / 2.),
            56 => (0.5, 1., 2.),
            90 => (0.7, 1., 0.45),
            91 | 92 => (0.7, 1., 0.65),
            93 => (0.3, 1., 0.2),
            94 => (0.7, 1., 0.475),
            95 => (0.5, 1., 0.4),
            // The enderman, cave spider, silverfish, mooshroom, snow golem and villager.
            58 => (0.5, 1., 1.45),
            59 => (1., 1., 0.25),
            60 => (0.3, 1., 0.35),
            96 => (0.7, 1., 0.65),
            97 | 120 => (0.5, 1., 0.9),
            // RenderOcelot's 0.4, under a tamed cat's 0.8 scale; a kitten's is half of it.
            98 => (if entity.byte(12) != 0 { 0.16 } else { 0.32 }, 1., 0.4),
            // A player's and an enderman's 0.5, at half the size: the mini Herobrine and the
            // mini enderman.
            163..=165 => (if entity.byte(12) != 0 { 0.15 } else { 0.25 }, 1., 0.3),
            // RenderParrot's 0.3.
            105 => (0.3, 1., 0.25),
            // RenderRabbit's 0.3; a young one's is half of it.
            101 => (if entity.byte(12) != 0 { 0.15 } else { 0.3 }, 1., 0.3),
            // A pet's mini ghast.
            156 => (0.3, 1., 0.45),
            // And the Aether's: the phyg, the flying cow, the sheepuff and the aerbunny.
            157 | 158 => (0.35, 1., 0.3),
            159 => (0.7, 1., 0.65),
            160 => (0.3, 1., 0.25),
            // A pet dog: RenderWolf's 0.5, and half of it under a young one.
            166 => (if entity.byte(12) != 0 { 0.25 } else { 0.5 }, 1., 0.4),
            _ => return None,
        },
        _ => return None,
    })
}

pub fn build(
    entities: &Entities,
    terrain: &Terrain,
    now: Instant,
    origin: DVec3,
    viewer: DVec3,
) -> Mesh {
    let mut mesh = Mesh::default();
    if !terrain.lighting.fancy {
        return mesh;
    }
    for entity in entities.tracked.values() {
        if entity.byte(0) & 0x20 != 0 || entity.item_group == crate::entities::ItemGroup::Joined {
            continue;
        }
        let Some((radius, strength, offset)) = properties(entity) else {
            continue;
        };
        let opacity = ((1. - entity.current_position().distance_squared(viewer) / 256.)
            * f64::from(strength)) as f32;
        if opacity <= 0. {
            continue;
        }
        project(
            &mut mesh,
            terrain,
            entity.transform(now).0,
            origin,
            radius,
            offset,
            opacity,
        );
    }
    mesh
}

fn project(
    mesh: &mut Mesh,
    terrain: &Terrain,
    position: DVec3,
    origin: DVec3,
    radius: f32,
    offset: f32,
    opacity: f32,
) {
    let radius = f64::from(radius);
    let center_y = position.y + f64::from(offset);
    // Camera eye/feet conversion can put a grounded player just below the integer
    // surface. Tolerate round-off in the lookup, without moving the shadow plane.
    let top_y = (center_y + 1e-7).floor() as i32;
    for x in (position.x - radius).floor() as i32..=(position.x + radius).floor() as i32 {
        for y in (center_y - radius).floor() as i32..=top_y {
            for z in (position.z - radius).floor() as i32..=(position.z + radius).floor() as i32 {
                let sample = IVec3::new(x, y, z);
                let id = terrain.block(sample - IVec3::Y);
                if !normal_block(id) || terrain.light_level(sample) <= 3 {
                    continue;
                }
                let alpha = ((f64::from(opacity) - (center_y - f64::from(y)) / 2.)
                    * 0.5
                    * f64::from(terrain.brightness(sample, 0)))
                .min(1.);
                if alpha < 0. {
                    continue;
                }
                // Normal renderers have full-block bounds. The original projects
                // at sample Y + block.minY, with a 1/64 depth separation.
                let x0 = f64::from(x);
                let x1 = x0 + 1.;
                let z0 = f64::from(z);
                let z1 = z0 + 1.;
                let plane_y = f64::from(y) + 1. / 64.;
                let points = [
                    DVec3::new(x0, plane_y, z0),
                    DVec3::new(x0, plane_y, z1),
                    DVec3::new(x1, plane_y, z1),
                    DVec3::new(x1, plane_y, z0),
                ];
                let uv = points.map(|p| {
                    [
                        ((position.x - p.x) / 2. / radius + 0.5) as f32,
                        ((position.z - p.z) / 2. / radius + 0.5) as f32,
                    ]
                });
                crate::object_mesh::quad(
                    mesh,
                    points.map(|p| (p - origin).as_vec3()),
                    uv,
                    39.,
                    0,
                    [1.; 3],
                    ((alpha as f32 * 255.) as u8) as f32 / 255.,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
