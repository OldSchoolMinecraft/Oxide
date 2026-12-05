//! The mob turning in a spawner's cage (TileEntityMobSpawnerRenderer). Multiplayer spawners
//! default to Pig, delay 20, and activate within 16 blocks; singleplayer's show what their
//! tile entities hold (`Terrain::spawners`).
use crate::{mesh::Mesh, terrain::Terrain};
use glam::{DVec3, IVec3, Mat4, Vec3};

/// A singleplayer spawner as its tile entity has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caged {
    /// The mob's EntityList ID, or none for a name Oxide has no mob for (Beta draws nothing).
    pub mob: Option<u8>,
    /// TileEntityMobSpawner.yaw2 and yaw, and when the tick that set them ran.
    pub last_yaw: f32,
    pub yaw: f32,
    pub at: web_time::Instant,
}

/// EntityList's ID for a pig, the mob of a spawner nothing is known about.
const PIG: u8 = 90;

pub fn nearby(terrain: &Terrain, viewer: DVec3) -> Vec<IVec3> {
    within(terrain, viewer, 16.)
}
fn within(terrain: &Terrain, viewer: DVec3, radius: f64) -> Vec<IVec3> {
    let mut result = Vec::new();
    let center = viewer.floor().as_ivec3();
    for (&(cx, cz), chunk) in &terrain.chunks {
        if (cx * 16 + 8 - center.x).abs() as f64 > radius + 16.
            || (cz * 16 + 8 - center.z).abs() as f64 > radius + 16.
        {
            continue;
        }
        for &local in &chunk.spawners {
            let pos = local + IVec3::new(cx * 16, 0, cz * 16);
            if (pos.as_dvec3() + DVec3::splat(0.5)).distance_squared(viewer) < radius * radius {
                result.push(pos);
            }
        }
    }
    result
}

/// The mob's model standing at the origin, built once for each kind.
fn model(mob: u8, now: web_time::Instant) -> Mesh {
    static MODELS: std::sync::Mutex<Vec<(u8, Mesh)>> = std::sync::Mutex::new(Vec::new());
    let mut models = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, mesh)) = models.iter().find(|(id, _)| *id == mob) {
        return mesh.clone();
    }
    let mut entities = crate::entities::Entities::default();
    let _ = entities.apply(
        crate::entities::Update::Spawn {
            id: 1,
            kind: crate::entities::Kind::Mob(mob),
            position: DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            metadata: Default::default(),
        },
        now,
    );
    let mesh = crate::entity_mesh::build_world_appearance(
        &entities,
        now,
        0.,
        None,
        DVec3::ZERO,
        Vec3::NEG_Z,
        None,
    );
    models.push((mob, mesh.clone()));
    mesh
}

pub fn append(mesh: &mut Mesh, terrain: &Terrain, now: web_time::Instant, origin: DVec3) {
    let positions = within(terrain, origin, 64.);
    if positions.is_empty() {
        return;
    }
    // TileEntityMobSpawnerRenderer: 1000/(delay+200) degrees per tick, at the delay of 20 the
    // multiplayer client never sees change.
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    let ticks = now
        .saturating_duration_since(*START.get_or_init(|| now))
        .as_secs_f32()
        * 20.;
    for pos in positions {
        let (mob, yaw) = match terrain.spawners.get(&(pos.x, pos.y, pos.z)) {
            Some(caged) => {
                // yaw2 + (yaw - yaw2) * partialTicks.
                let partial = (now.saturating_duration_since(caged.at).as_secs_f32() * 20.).min(1.);
                let yaw = caged.last_yaw + (caged.yaw - caged.last_yaw) * partial;
                (caged.mob, yaw)
            }
            None => (Some(PIG), ticks * 1000. / 220.),
        };
        let Some(mob) = mob else {
            continue;
        };
        let transform =
            Mat4::from_translation((pos.as_dvec3() + DVec3::new(0.5, 0.4, 0.5) - origin).as_vec3())
                * Mat4::from_rotation_y((yaw * 10.).to_radians())
                * Mat4::from_rotation_x((-30_f32).to_radians())
                * Mat4::from_translation(Vec3::new(0., -0.4, 0.))
                * Mat4::from_scale(Vec3::splat(0.4375));
        let mut model = model(mob, now);
        for v in &mut model.vertices {
            v.position = transform
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
        }
        mesh.append(model);
    }
}
#[cfg(test)]
mod tests;
