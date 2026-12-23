//! Client reconstruction of server block events (BlockPistonBase / TileEntityPiston).
use crate::{
    mesh::Mesh,
    terrain::{Terrain, dirty_block},
};
use glam::{DVec3, IVec3, Vec3};
use web_time::{Duration, Instant};

#[derive(Clone)]
pub struct Moving {
    pub block: u8,
    pub metadata: u8,
    pub facing: u8,
    pub extending: bool,
    pub source: bool,
    pub started: Instant,
    /// Native singleplayer: the world's lastProgress, so the block collides on the tick.
    pub last: Option<f32>,
}
impl Moving {
    pub fn progress(&self, now: Instant) -> f32 {
        // previous/current: 0->.5, .5->1, then restore on tick three.
        (now.saturating_duration_since(self.started).as_secs_f32() / 0.1 - 0.5).clamp(0., 1.)
    }
    pub fn offset(&self, now: Instant) -> DVec3 {
        let p = f64::from(self.progress(now));
        crate::targeting::delta(self.facing).as_dvec3()
            * if self.extending { p - 1. } else { 1. - p }
    }
}
fn key(p: IVec3) -> (i32, i32, i32) {
    (p.x, p.y, p.z)
}
/// Block.getMobilityFlag: 0 moves, 1 breaks, 2 stays.
pub(crate) fn mobility(id: u8) -> u8 {
    crate::late_growth::mobility(id).unwrap_or_else(|| properties()[usize::from(id)].0)
}
/// Block.isBlockContainer: a tile entity holds it in place.
pub(crate) fn container(id: u8) -> bool {
    properties()[usize::from(id)].1 || crate::late_growth::container(id)
}
/// BlockPistonBase.canPushBlock without the tile entity: a piston base moves while it is in,
/// whatever its material says.
pub(crate) fn movable(id: u8, meta: u8, breaking: bool) -> bool {
    if matches!(id, 29 | 33) {
        return meta & 8 == 0;
    }
    id != 49
        && crate::registry::block(id).is_some_and(|b| b.hardness != -1.)
        && mobility(id) != 2
        && (breaking || mobility(id) != 1)
}
fn properties() -> &'static [(u8, bool)] {
    static DATA: std::sync::OnceLock<Vec<(u8, bool)>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../data/vanilla-piston-properties.json"
        ))
        .expect("original block mobility")
    })
}
fn pushable(terrain: &Terrain, p: IVec3, breaking: bool) -> bool {
    let (id, meta) = terrain.block_state(p);
    movable(id, meta, breaking) && !container(id)
}
fn set(terrain: &mut Terrain, p: IVec3, id: u8, meta: u8, dirty: &mut crate::terrain::Dirty) {
    let old = terrain.block(p);
    if terrain.set_remote_block(p, id, meta) {
        dirty_block(dirty, p);
        if old != id {
            terrain.relight_changed(&[p], dirty);
        }
    }
}
fn moving(terrain: &mut Terrain, p: IVec3, motion: Moving, dirty: &mut crate::terrain::Dirty) {
    set(terrain, p, 36, motion.metadata, dirty);
    terrain.pistons.insert(key(p), motion);
}
fn finish(terrain: &mut Terrain, p: IVec3, dirty: &mut crate::terrain::Dirty) {
    if let Some(m) = terrain.pistons.remove(&key(p))
        && terrain.block(p) == 36
    {
        set(terrain, p, m.block, m.metadata, dirty);
    }
}
pub fn event(
    terrain: &mut Terrain,
    p: IVec3,
    action: u8,
    facing: u8,
    now: Instant,
    dirty: &mut crate::terrain::Dirty,
) {
    let (base, _) = terrain.block_state(p);
    if !matches!(base, 29 | 33) || facing > 5 || action > 1 {
        return;
    }
    let direction = crate::targeting::delta(facing);
    let head = p + direction;
    let make = |block, metadata, extending, source| Moving {
        block,
        metadata,
        facing,
        extending,
        source,
        started: now,
        last: None,
    };
    if action == 0 {
        let mut end = head;
        for n in 0..=12 {
            if end.y <= 0 || end.y >= 127 || !terrain.area_loaded(end.as_dvec3(), end.as_dvec3()) {
                return;
            }
            let id = terrain.block(end);
            if id == 0 {
                break;
            }
            if !pushable(terrain, end, true) {
                return;
            }
            if mobility(id) == 1 {
                break;
            }
            if n == 12 {
                return;
            }
            end += direction;
        }
        while end != head {
            let from = end - direction;
            let (id, meta) = terrain.block_state(from);
            moving(terrain, end, make(id, meta, true, false), dirty);
            end = from;
        }
        moving(
            terrain,
            head,
            make(34, facing | if base == 29 { 8 } else { 0 }, true, false),
            dirty,
        );
        set(terrain, p, base, facing | 8, dirty);
    } else {
        finish(terrain, head, dirty);
        moving(terrain, p, make(base, facing, false, true), dirty);
        let pull = head + direction;
        let mut interrupted = false;
        if base == 29
            && terrain
                .pistons
                .get(&key(pull))
                .is_some_and(|m| m.extending && m.facing == facing)
        {
            finish(terrain, pull, dirty);
            interrupted = true;
        }
        let (id, meta) = terrain.block_state(pull);
        if base == 29
            && !interrupted
            && id != 0
            && pushable(terrain, pull, false)
            && mobility(id) == 0
        {
            set(terrain, pull, 0, 0, dirty);
            moving(terrain, head, make(id, meta, false, false), dirty);
        } else if !interrupted {
            set(terrain, head, 0, 0, dirty);
        }
    }
}
pub fn advance(terrain: &mut Terrain, now: Instant, dirty: &mut crate::terrain::Dirty) {
    let finished: Vec<_> = terrain
        .pistons
        .iter()
        .filter(|(_, m)| now.saturating_duration_since(m.started) >= Duration::from_millis(150))
        .map(|(&(x, y, z), _)| IVec3::new(x, y, z))
        .collect();
    for p in finished {
        finish(terrain, p, dirty);
    }
}
pub fn append(mesh: &mut Mesh, terrain: &Terrain, now: Instant, origin: DVec3) {
    for (&(x, y, z), m) in &terrain.pistons {
        let cell = IVec3::new(x, y, z);
        let position = (cell.as_dvec3() - origin + m.offset(now)).as_vec3();
        let brightness = terrain.brightness(cell, m.block);
        let (id, meta) = if m.source {
            (34, m.facing | if m.block == 29 { 8 } else { 0 })
        } else {
            (m.block, m.metadata)
        };
        if id == 34 {
            append_head(
                mesh,
                meta,
                if m.source {
                    m.progress(now) < 0.5
                } else {
                    m.progress(now) >= 0.5
                },
                position,
                brightness,
            );
        } else {
            append_block(mesh, terrain, cell, id, meta, position, brightness);
        }
        if m.source {
            append_block(
                mesh,
                terrain,
                cell,
                m.block,
                m.facing | 8,
                (cell.as_dvec3() - origin).as_vec3(),
                brightness,
            );
        }
    }
}
fn append_head(mesh: &mut Mesh, meta: u8, long: bool, position: Vec3, brightness: f32) {
    static HEADS: std::sync::OnceLock<Vec<Mesh>> = std::sync::OnceLock::new();
    let heads = HEADS.get_or_init(|| {
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-piston-heads.json"))
                .unwrap();
        let mut heads = vec![Mesh::default(); 32];
        for entry in raw["entries"].as_array().unwrap() {
            let meta = entry[1].as_u64().unwrap() as usize;
            let long = entry[2].as_u64().unwrap() as usize;
            let index = entry[3].as_u64().unwrap() as usize;
            let mut head = Mesh::default();
            for q in raw["shapes"][index].as_array().unwrap() {
                let mut points = [Vec3::ZERO; 4];
                let mut uv = [[0.; 2]; 4];
                let mut color = [1.; 3];
                for (i, v) in q.as_array().unwrap().iter().enumerate() {
                    points[i] = Vec3::new(
                        v[0].as_f64().unwrap() as f32,
                        v[1].as_f64().unwrap() as f32,
                        v[2].as_f64().unwrap() as f32,
                    );
                    uv[i] = [v[3].as_f64().unwrap() as f32, v[4].as_f64().unwrap() as f32];
                    let rgba = (v[5].as_i64().unwrap() as u32).to_le_bytes();
                    color = std::array::from_fn(|c| f32::from(rgba[c]) / 255.);
                }
                crate::object_mesh::quad(&mut head, points, uv, 16., 0, color, 1.);
            }
            heads[meta * 2 + long] = head;
        }
        heads
    });
    let mut head = heads[usize::from(meta & 15) * 2 + usize::from(long)].clone();
    for v in &mut head.vertices {
        v.position = (Vec3::from_array(v.position) + position).to_array();
        v.shade *= brightness;
    }
    mesh.append(head);
}
fn append_block(
    mesh: &mut Mesh,
    terrain: &Terrain,
    cell: IVec3,
    id: u8,
    meta: u8,
    position: Vec3,
    brightness: f32,
) {
    if let Some(shape) = crate::special_blocks::shape(id, meta, 0) {
        let mut shape = shape.clone();
        for v in &mut shape.vertices {
            v.position = (Vec3::from_array(v.position) + position).to_array();
            v.shade *= brightness;
        }
        mesh.append(shape);
    } else {
        let first = mesh.vertices.len();
        let frame = glam::Mat4::from_translation(position + Vec3::splat(0.5));
        crate::object_mesh::block_cube(mesh, id, meta, frame, 1.);
        // TileEntityRendererPiston: renderBlockAllFaces lights the block, smooth lighting and
        // all, as it will stand in the tile entity's place.
        let quads = mesh.vertices[first..].chunks_mut(4);
        for (face, quad) in crate::mesh::FACES.iter().zip(quads) {
            for (corner, v) in face.corners.iter().zip(quad) {
                v.shade = face.shade * terrain.face_light(cell, id, face.normal, *corner, false);
            }
        }
    }
}

#[cfg(test)]
mod tests;
