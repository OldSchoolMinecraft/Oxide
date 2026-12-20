//! ItemRenderer.renderOverlays: physical eye probes, independent of F5 camera.
use crate::{mesh::Mesh, terrain::Terrain};
use glam::{DVec3, IVec3, Vec3};

#[derive(Clone, Copy, Default)]
pub struct Overlays {
    pub inside: Option<u32>,
    pub underwater: bool,
    pub lava: bool,
    /// World.getLightBrightness at the eye, which EntityRenderer fades the fog by.
    pub eye_light: f32,
    pub brightness: f32,
    pub yaw: f32,
    pub pitch: f32,
}

fn normal(terrain: &Terrain, pos: IVec3) -> bool {
    static NORMAL: crate::content::Table<[bool; 256]> = crate::content::Table::new();
    NORMAL.get(|| {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-poses.json")).unwrap();
        let mut result = [false; 256];
        for id in data["normal_blocks"].as_array().unwrap() {
            result[id.as_u64().unwrap() as usize] = true;
        }
        // A whole cube a mod added is as Beta's own.
        if let Some(content) = crate::content::current() {
            for (&id, kind) in &content.blocks {
                result[usize::from(id)] = kind.shape == crate::content::Shape::Cube;
            }
        }
        result
    })[usize::from(terrain.block(pos))]
}
impl Overlays {
    pub fn sample(terrain: &Terrain, eye: DVec3, yaw: f32, pitch: f32) -> Self {
        let opaque = (0..8).any(|i| {
            let offset = DVec3::new(
                f64::from(((i & 1) as f32 - 0.5) * 0.6 * 0.9),
                f64::from((((i >> 1) & 1) as f32 - 0.5) * 0.1),
                f64::from((((i >> 2) & 1) as f32 - 0.5) * 0.6 * 0.9),
            );
            normal(
                terrain,
                (eye + DVec3::Y * f64::from(0.12_f32) + offset)
                    .floor()
                    .as_ivec3(),
            )
        });
        let cell = eye.floor().as_ivec3();
        let mut id = terrain.block(cell);
        if opaque && !normal(terrain, cell) {
            // Preserve ItemRenderer's integer-centered fallback probe positions.
            for i in 0..8 {
                let offset = Vec3::new(
                    ((i & 1) as f32 - 0.5) * 0.6 * 0.9,
                    (((i >> 1) & 1) as f32 - 0.5) * 1.8 * 0.2,
                    (((i >> 2) & 1) as f32 - 0.5) * 0.6 * 0.9,
                );
                let pos = (cell.as_vec3() + offset).floor().as_ivec3();
                if normal(terrain, pos) {
                    id = terrain.block(pos);
                }
            }
        }
        let inside = (opaque && id != 0)
            .then(|| u32::from(crate::registry::block(id).unwrap().textures[0][2].unsigned_abs()));
        Self {
            inside,
            underwater: crate::interactions::eyes_in_water(
                terrain,
                eye + DVec3::Y * f64::from(0.12_f32),
            ),
            lava: crate::interactions::eyes_in_lava(terrain, eye + DVec3::Y * f64::from(0.12_f32)),
            eye_light: terrain.brightness(eye.floor().as_ivec3(), 0),
            brightness: terrain.brightness(
                (eye - DVec3::Y * (1.62 - f64::from(1.8_f32) * 0.66))
                    .floor()
                    .as_ivec3(),
                0,
            ),
            yaw,
            pitch,
        }
    }
    pub fn build(self) -> Mesh {
        let mut mesh = Mesh::default();
        let points = [
            Vec3::new(-1., -1., -0.5),
            Vec3::new(1., -1., -0.5),
            Vec3::new(1., 1., -0.5),
            Vec3::new(-1., 1., -0.5),
        ];
        if let Some(tile) = self.inside {
            let u0 = (tile % 16) as f32 / 256. - 1. / 128.;
            let u1 = ((tile % 16) as f32 + 15.99) / 256. + 1. / 128.;
            let v0 = (tile / 16) as f32 / 256. - 1. / 128.;
            let v1 = ((tile / 16) as f32 + 15.99) / 256. + 1. / 128.;
            crate::object_mesh::quad(
                &mut mesh,
                points,
                [[u1, v1], [u0, v1], [u0, v0], [u1, v0]],
                42.,
                0,
                [0.1; 3],
                1.,
            );
        }
        if self.underwater {
            let u = -self.yaw / 64.;
            let v = self.pitch / 64.;
            crate::object_mesh::quad(
                &mut mesh,
                points,
                [[4. + u, 4. + v], [u, 4. + v], [u, v], [4. + u, v]],
                41.,
                0,
                [self.brightness; 3],
                0.5,
            );
        }
        mesh
    }
}
#[cfg(test)]
mod tests;
