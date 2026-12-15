//! Beta EntityRenderer rain columns and precipitation surface queries.
use crate::{
    biome::JavaRandom,
    mesh::{Mesh, Vertex},
    terrain::Terrain,
};
use glam::{DVec3, IVec3};

/// BiomeGenBase's quantized lookup: snow biomes and deserts do not receive rain.
pub fn rains(temperature: f64, humidity: f64) -> bool {
    let t = (temperature * 63.) as i32 as f32 / 63.;
    let h = (humidity * 63.) as i32 as f32 / 63. * t;
    if t < 0.1 {
        return false;
    }
    if h < 0.2 {
        return (0.5..0.95).contains(&t);
    }
    if h > 0.5 && t < 0.7 {
        return true;
    }
    t >= 0.5
}
pub fn rainy_column(terrain: &Terrain, x: i32, z: i32) -> bool {
    if terrain.lighting.dimension != 0 {
        return false;
    }
    let (t, h) = terrain.lighting.climate.at(x, z);
    rains(t, h)
}

/// First air block above solid material or liquid. Unloaded columns have no weather.
pub fn surface(terrain: &Terrain, x: i32, z: i32) -> Option<i32> {
    let chunk = terrain.chunks.get(&(x.div_euclid(16), z.div_euclid(16)))?;
    // Rain asks this of hundreds of columns a frame: the blocks that stop it are looked up
    // once, and a column's blocks lie side by side.
    static STOPS: std::sync::OnceLock<[bool; 256]> = std::sync::OnceLock::new();
    let stops = STOPS.get_or_init(|| {
        std::array::from_fn(|id| {
            matches!(id, 8..=11) || crate::registry::block(id as u8).is_some_and(|b| b.solid)
        })
    });
    let top = chunk.column(x, z)[1..]
        .iter()
        .rposition(|&id| stops[usize::from(id)]);
    Some(top.map_or(-1, |y| y as i32 + 2))
}
fn seed(x: i32, z: i32) -> i32 {
    x.wrapping_mul(x)
        .wrapping_mul(3121)
        .wrapping_add(x.wrapping_mul(45238971))
        .wrapping_add(z.wrapping_mul(z).wrapping_mul(418711))
        .wrapping_add(z.wrapping_mul(13761))
}
#[cfg(test)]
pub fn build(terrain: &Terrain, viewer: DVec3, ticks: f64, strength: f32, fancy: bool) -> Mesh {
    build_precipitation(terrain, viewer, ticks, strength, fancy, false)
}
fn motion(x: i32, z: i32, tick: i32, partial: f32, snow: bool) -> [f32; 3] {
    let seed = seed(x, z);
    let mut random = JavaRandom::new(i64::from(seed));
    if !snow {
        return [
            0.,
            ((tick.wrapping_add(seed) & 31) as f32 + partial) / 32. * (3. + random.float()),
            0.,
        ];
    }
    let age = tick as f32 + partial;
    let first = random.float();
    let (a, b) = loop {
        let a = 2. * random.double() - 1.;
        let b = 2. * random.double() - 1.;
        let s = a * a + b * b;
        if s < 1. && s != 0. {
            let factor = (-2. * s.ln() / s).sqrt();
            break (a * factor, b * factor);
        }
    };
    [
        first + age * 0.01 * a as f32,
        ((tick & 511) as f32 + partial) / 512.,
        random.float() + age * b as f32 * 0.001,
    ]
}
pub fn build_precipitation(
    terrain: &Terrain,
    viewer: DVec3,
    ticks: f64,
    strength: f32,
    fancy: bool,
    snow: bool,
) -> Mesh {
    let mut mesh = Mesh::default();
    if strength <= 0. || terrain.lighting.dimension != 0 {
        return mesh;
    }
    let center = viewer.floor().as_ivec3();
    let radius = if fancy { 10 } else { 5 };
    let tick = ticks.floor() as i32;
    let partial = ticks.fract() as f32;
    for x in center.x - radius..=center.x + radius {
        for z in center.z - radius..=center.z + radius {
            let (temperature, humidity) = terrain.lighting.climate.at(x, z);
            let column_snow = snow || (temperature * 63.) as i32 as f32 / 63. < 0.5;
            if !column_snow && !rains(temperature, humidity) {
                continue;
            }
            let Some(surface) = surface(terrain, x, z) else {
                continue;
            };
            let surface = if column_snow { surface.max(0) } else { surface };
            let bottom = (center.y - radius).max(surface);
            let top = (center.y + radius).max(surface);
            if top == bottom {
                continue;
            }
            let [u_drift, scroll, v_drift] = motion(x, z, tick, partial, column_snow);
            let dx = f64::from(x as f32 + 0.5) - viewer.x;
            let dz = f64::from(z as f32 + 0.5) - viewer.z;
            let distance = ((dx * dx + dz * dz).sqrt() as f32) / radius as f32;
            let alpha =
                ((1. - distance * distance) * if column_snow { 0.3 } else { 0.5 } + 0.5) * strength;
            let light = if column_snow {
                terrain.brightness(IVec3::new(x, surface.max(center.y), z), 0)
            } else {
                terrain.brightness(IVec3::new(x, 128, z), 0) * 0.85 + 0.15
            };
            for corners in [
                [
                    [x as f64, bottom as f64, z as f64 + 0.5],
                    [x as f64 + 1., bottom as f64, z as f64 + 0.5],
                    [x as f64 + 1., top as f64, z as f64 + 0.5],
                    [x as f64, top as f64, z as f64 + 0.5],
                ],
                [
                    [x as f64 + 0.5, bottom as f64, z as f64],
                    [x as f64 + 0.5, bottom as f64, z as f64 + 1.],
                    [x as f64 + 0.5, top as f64, z as f64 + 1.],
                    [x as f64 + 0.5, top as f64, z as f64],
                ],
            ] {
                let base = mesh.vertices.len() as u32;
                for (i, p) in corners.into_iter().enumerate() {
                    mesh.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position_low: [0.; 3],
                        position: (DVec3::from_array(p) - viewer).as_vec3().to_array(),
                        uv: [
                            (if i == 1 || i == 2 { 1. } else { 0. }) + u_drift,
                            p[1] as f32 / 4. + scroll + v_drift,
                        ],
                        tint: [light; 3],
                        shade: alpha,
                        mode: if column_snow { 1. } else { 0. },
                        tile: 0,
                    });
                }
                mesh.indices
                    .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
    }
    mesh
}

#[cfg(test)]
pub fn test_world() -> Terrain {
    use std::sync::Arc;
    let mut terrain = Terrain::empty();
    for x in -1..=1 {
        for z in -1..=1 {
            let mut chunk = crate::chunk::Chunk::new();
            for dx in 0..16 {
                for dz in 0..16 {
                    Arc::make_mut(&mut chunk).set_block(IVec3::new(dx, 64, dz), 1, 0);
                }
            }
            terrain.chunks.insert((x, z), chunk);
        }
    }
    assert!(rainy_column(&terrain, 8, 8));
    terrain
}
#[cfg(test)]
mod tests;
