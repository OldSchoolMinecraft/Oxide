//! RenderGlobal/World sky formulas from RetroMCP Beta 1.7.3.
use crate::{
    biome::JavaRandom,
    mesh::{Mesh, Vertex},
};
use glam::Vec3;

fn quad(mesh: &mut Mesh, positions: [[f32; 3]; 4], uv: [[f32; 2]; 4], shade: f32) {
    let base = mesh.vertices.len() as u32;
    for i in 0..4 {
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: positions[i],
            uv: uv[i],
            tint: [1.; 3],
            shade,
            mode: 0.,
            tile: 0,
        });
    }
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

pub fn stars() -> Mesh {
    let mut mesh = Mesh::default();
    let mut random = JavaRandom::new(10842);
    for _ in 0..1500 {
        let x = f64::from(random.float() * 2. - 1.);
        let y = f64::from(random.float() * 2. - 1.);
        let z = f64::from(random.float() * 2. - 1.);
        let size = f64::from(0.25 + random.float() * 0.25);
        let length = x * x + y * y + z * z;
        if !(0.01..1.).contains(&length) {
            continue;
        }
        let length = length.sqrt().recip();
        let (x, y, z) = (x * length, y * length, z * length);
        let (sy, cy) = x.atan2(z).sin_cos();
        let (sp, cp) = (x * x + z * z).sqrt().atan2(y).sin_cos();
        let (sr, cr) = (random.double() * std::f64::consts::TAU).sin_cos();
        let positions = std::array::from_fn(|i| {
            let a = ((i & 2) as f64 - 1.) * size;
            let b = (((i + 1) & 2) as f64 - 1.) * size;
            let u = a * cr - b * sr;
            let v = b * cr + a * sr;
            [
                (x * 100. - u * cp * sy - v * cy) as f32,
                (y * 100. + u * sp) as f32,
                (z * 100. + v * sy - u * cp * cy) as f32,
            ]
        });
        quad(&mut mesh, positions, [[0.; 2]; 4], 1.);
    }
    mesh
}

/// RenderGlobal.renderSky: sun.png (half size 30) above and moon.png (20)
/// below, before the celestial turn. `tile` holds the UI texture layer.
pub fn sun_and_moon() -> Mesh {
    let layer = |name| {
        crate::assets::UI_FILES
            .iter()
            .position(|f| *f == name)
            .unwrap() as u32
    };
    let mut mesh = Mesh::default();
    let (s, m) = (30., 20.);
    quad(
        &mut mesh,
        [[-s, 100., -s], [s, 100., -s], [s, 100., s], [-s, 100., s]],
        [[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        1.,
    );
    quad(
        &mut mesh,
        [
            [-m, -100., m],
            [m, -100., m],
            [m, -100., -m],
            [-m, -100., -m],
        ],
        [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
        1.,
    );
    for (i, v) in mesh.vertices.iter_mut().enumerate() {
        v.tile = layer(if i < 4 {
            "terrain/sun.png"
        } else {
            "terrain/moon.png"
        });
    }
    mesh
}

/// From the stars' own frame (x toward right ascension 0 on the equator, z toward the pole)
/// to the world's, for a pole `latitude` degrees above the horizon at -X and `sidereal`
/// degrees of right ascension on the meridian. With no latitude a place on the equator at
/// right ascension 0 goes round as renderSky's sun does, `sidereal` being the celestial
/// angle. A mod's sky is turned by this (`modding::mod_sky`).
pub fn star_rotation(latitude: f32, sidereal: f32) -> glam::Mat3 {
    let (sin_lat, cos_lat) = latitude.to_radians().sin_cos();
    let (sin_turn, cos_turn) = sidereal.to_radians().sin_cos();
    glam::Mat3::from_cols(
        Vec3::new(sin_lat * cos_turn, cos_lat * cos_turn, sin_turn),
        Vec3::new(sin_lat * sin_turn, cos_lat * sin_turn, -cos_turn),
        Vec3::new(-cos_lat, sin_lat, 0.),
    )
}

/// WorldProvider.calcSunriseSunsetColors.
pub fn sunrise_color(angle: f32) -> Option<[f32; 4]> {
    use crate::lighting::{java_cos, java_sin};
    let cosine = java_cos(angle * std::f32::consts::PI * 2.);
    if !(-0.4..=0.4).contains(&cosine) {
        return None;
    }
    let t = cosine / 0.4 * 0.5 + 0.5;
    let alpha = 1. - (1. - java_sin(t * std::f32::consts::PI)) * 0.99;
    Some([t * 0.3 + 0.7, t * t * 0.7 + 0.2, 0.2, alpha * alpha])
}

/// RenderGlobal.renderSky's 16-segment sunrise/sunset fan, turned 90 degrees
/// about X and flipped about Z after noon: (x, y, z) -> (fx, -z, fy).
pub fn sunrise(angle: f32) -> Mesh {
    use crate::lighting::{java_cos, java_sin};
    let mut mesh = Mesh::default();
    let Some(color) = sunrise_color(angle) else {
        return mesh;
    };
    let flip = if angle > 0.5 { -1. } else { 1. };
    let mut vertex = |[x, y, z]: [f32; 3], alpha| {
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: [flip * x, -z, flip * y],
            uv: [0.; 2],
            tint: [color[0], color[1], color[2]],
            shade: alpha,
            mode: 0.,
            tile: 0,
        })
    };
    vertex([0., 100., 0.], color[3]);
    for i in 0..=16 {
        let a = i as f32 * std::f32::consts::PI * 2. / 16.;
        let (sin, cos) = (java_sin(a), java_cos(a));
        vertex([sin * 120., cos * 120., -cos * 40. * color[3]], 0.);
    }
    mesh.indices.extend((1..=16).flat_map(|i| [0, i, i + 1]));
    mesh
}

/// The low sun's light on clouds with depth (a mod's weather): the colour those toward
/// the glow take and the colour those across the sky from it take, each with how far a
/// cloud goes toward it, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CloudGlow {
    pub toward: [f32; 4],
    pub across: [f32; 4],
}

/// The glow on clouds for this celestial angle, `share` of it (0 to 1). It comes and goes
/// with the sky's own glow (`sunrise_color`), but its colour is its own, pink where the
/// sky's is orange: a warm rose toward the sun, paler while the sun is up and deeper once
/// it is down, and a cooler pink across the sky that goes out first as night comes on.
/// Not the game's: Beta's clouds take no colour.
pub fn cloud_glow(angle: f32, share: f32) -> CloudGlow {
    let share = share.clamp(0., 1.);
    let Some([r, _, _, alpha]) = sunrise_color(angle).filter(|_| share > 0.) else {
        return CloudGlow::default();
    };
    // `sunrise_color` gives its alpha squared, and its red is 0.7 + 0.3 t, where t is how
    // high the sun stands: 0.5 on the horizon, 1 where the glow ends by day, 0 by night.
    let strength = alpha.sqrt() * share;
    let height = ((r - 0.7) / 0.3).clamp(0., 1.);
    // The clouds dim as the sun sinks under the horizon, those across the sky sooner.
    let light = 0.65 + 0.35 * (height * 2.).min(1.);
    let facing = ((height - 0.15) / 0.35).clamp(0., 1.);
    CloudGlow {
        toward: [
            light,
            (0.38 + 0.26 * height) * light,
            (0.54 + 0.2 * height) * light,
            strength * 0.9,
        ],
        across: [
            0.96 * light,
            (0.5 + 0.16 * height) * light,
            (0.74 + 0.08 * height) * light,
            strength * 0.65 * facing,
        ],
    }
}

pub fn star_brightness(time: i64, rain: f32) -> f32 {
    let angle = crate::lighting::celestial_angle(time, 0);
    let darkness = (1.
        - (crate::lighting::java_cos(angle * std::f32::consts::PI * 2.) * 2. + 0.75))
        .clamp(0., 1.);
    darkness * darkness * 0.5 * (1. - rain)
}

pub fn cloud_color(time: i64, rain: f32, thunder: f32) -> [f32; 3] {
    let day = crate::lighting::daylight(time, 0);
    let gray = (0.3 + 0.59 + 0.11) * 0.6;
    let base = 1. - rain * 0.95 + gray * rain * 0.95;
    let color = [
        base * (day * 0.9 + 0.1),
        base * (day * 0.9 + 0.1),
        base * (day * 0.85 + 0.15),
    ];
    // World.func_628_d: thunder greys what the rain left.
    let gray = (color[0] * 0.3 + color[1] * 0.59 + color[2] * 0.11) * 0.2;
    color.map(|c| c * (1. - thunder * 0.95) + gray * thunder * 0.95)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CloudTopology {
    Fast {
        /// Blocks to each side, where the view goes past Beta's own clouds.
        reach: Option<u16>,
    },
    Fancy {
        /// Texels of 12 blocks to each side, likewise.
        reach: Option<u16>,
        texture_size: [u32; 2],
        bottom: bool,
        top: bool,
    },
}

/// Beta's longest view, Far, in blocks: up to it the clouds are Beta's to the vertex.
const BETA_VIEW: f32 = 256.;

pub struct CloudPlacement {
    pub topology: CloudTopology,
    /// Fractional x/z offsets, relative height and horizontal world scale.
    pub origin: [f32; 4],
    /// Texture offsets and UV divisor, padded to a uniform vector.
    pub uv: [f32; 4],
}

impl CloudPlacement {
    /// Camera-relative coordinates. Drift follows client ticks, independently of world time.
    /// `view` is how far the world is seen, in blocks.
    pub fn new(
        position: Vec3,
        ticks: f64,
        fancy: bool,
        cloud_height: f32,
        texture_size: [u32; 2],
        view: f32,
    ) -> Self {
        // Past Beta's longest view its clouds would end before the fog hides their edge.
        let far = view > BETA_VIEW;
        let drift = f64::from((ticks as f32) * 0.03);
        let height = cloud_height - position.y + 0.33;
        let x = f64::from(position.x) + drift;
        let z = f64::from(position.z);
        if !fancy {
            return Self {
                topology: CloudTopology::Fast {
                    reach: far.then(|| view.ceil() as u16),
                },
                origin: [0., height, 0., 1.],
                uv: [
                    (x.rem_euclid(2048.) / 2048.) as f32,
                    (z.rem_euclid(2048.) / 2048.) as f32,
                    2048.,
                    0.,
                ],
            };
        }
        let px = (x / 12.).rem_euclid(2048.);
        let pz = (z / 12. + f64::from(0.33_f32)).rem_euclid(2048.);
        Self {
            topology: CloudTopology::Fancy {
                // One more for the part of a texel the layer is moved by.
                reach: far.then(|| (view / 12.).ceil() as u16 + 1),
                texture_size,
                bottom: height > -5.,
                top: height <= 5.,
            },
            origin: [
                (px - px.floor()) as f32,
                height,
                (pz - pz.floor()) as f32,
                12.,
            ],
            uv: [px.floor() as f32, pz.floor() as f32, 256., 0.],
        }
    }
}

/// Clouds for a view longer than Beta's. Their picture repeats and a wall has one texel
/// column all along it, so each face is one quad right across the view, however far it goes.
fn far_cloud_mesh(topology: CloudTopology) -> Mesh {
    let mut mesh = Mesh::default();
    let mut plane = |y: f32, reach: u16, shade| {
        let r = f32::from(reach);
        let corners = [[-r, r], [r, r], [r, -r], [-r, -r]];
        quad(&mut mesh, corners.map(|[x, z]| [x, y, z]), corners, shade);
    };
    let (reach, texture_size, bottom, top) = match topology {
        CloudTopology::Fast { reach } => {
            plane(0., reach.unwrap_or_default(), 1.);
            return mesh;
        }
        CloudTopology::Fancy {
            reach,
            texture_size,
            bottom,
            top,
        } => (reach.unwrap_or_default(), texture_size, bottom, top),
    };
    let eps = 1. / 1024.;
    if bottom {
        plane(0., reach, 0.7);
    }
    if top {
        plane(4. - eps, reach, 1.);
    }
    let r = f32::from(reach);
    let [step_x, step_z] = texture_size.map(|side| 256. / side.max(256) as f32);
    // Beta's choice of walls: the near side of each texel, and both close to the camera.
    let walls = |step: f32| {
        (0..(2. * r / step) as u32).flat_map(move |n| {
            let at = n as f32 * step - r;
            let near = (at >= 0.).then_some(at);
            let far = (at < 16.).then_some(at + step - eps);
            [near, far]
                .into_iter()
                .flatten()
                .map(move |place| (place, at + step * 0.5))
        })
    };
    for (x, u) in walls(step_x) {
        quad(
            &mut mesh,
            [[x, 0., r], [x, 4., r], [x, 4., -r], [x, 0., -r]],
            [[u, r], [u, r], [u, -r], [u, -r]],
            0.9,
        );
    }
    for (z, v) in walls(step_z) {
        quad(
            &mut mesh,
            [[-r, 4., z], [r, 4., z], [r, 0., z], [-r, 0., z]],
            [[-r, v], [r, v], [r, v], [-r, v]],
            0.8,
        );
    }
    mesh
}

pub fn cloud_mesh(topology: CloudTopology) -> Mesh {
    if let CloudTopology::Fast { reach: Some(_) } | CloudTopology::Fancy { reach: Some(_), .. } =
        topology
    {
        return far_cloud_mesh(topology);
    }
    let mut mesh = Mesh::default();
    let CloudTopology::Fancy {
        texture_size,
        bottom,
        top,
        ..
    } = topology
    else {
        for x in (-256..256).step_by(32) {
            for z in (-256..256).step_by(32) {
                let (x, z) = (x as f32, z as f32);
                quad(
                    &mut mesh,
                    [
                        [x, 0., z + 32.],
                        [x + 32., 0., z + 32.],
                        [x + 32., 0., z],
                        [x, 0., z],
                    ],
                    [[x, z + 32.], [x + 32., z + 32.], [x + 32., z], [x, z]],
                    1.,
                );
            }
        }
        return mesh;
    };
    let eps = 1. / 1024.;
    // Geometry uses the original 256-pixel UV grid; HD side walls need a
    // slice at each native texel, at the same world scale as the top/bottom.
    let steps = texture_size.map(|side| 256. / side.max(256) as f32);
    for cx in -2..=3 {
        for cz in -2..=3 {
            let (x, z) = ((cx * 8) as f32, (cz * 8) as f32);
            let mut face = |coords, uv, shade| quad(&mut mesh, coords, uv, shade);
            let uv = [[x, z + 8.], [x + 8., z + 8.], [x + 8., z], [x, z]];
            if bottom {
                face(
                    [
                        [x, 0., z + 8.],
                        [x + 8., 0., z + 8.],
                        [x + 8., 0., z],
                        [x, 0., z],
                    ],
                    uv,
                    0.7,
                );
            }
            if top {
                face(
                    [
                        [x, 4. - eps, z + 8.],
                        [x + 8., 4. - eps, z + 8.],
                        [x + 8., 4. - eps, z],
                        [x, 4. - eps, z],
                    ],
                    uv,
                    1.,
                );
            }
            for (enabled, offset) in [(cx > -1, 0.), (cx <= 1, steps[0] - eps)] {
                if !enabled {
                    continue;
                }
                for n in 0..(8. / steps[0]).ceil() as u32 {
                    let n = n as f32 * steps[0];
                    face(
                        [
                            [x + n + offset, 0., z + 8.],
                            [x + n + offset, 4., z + 8.],
                            [x + n + offset, 4., z],
                            [x + n + offset, 0., z],
                        ],
                        [
                            [x + n + steps[0] * 0.5, z + 8.],
                            [x + n + steps[0] * 0.5, z + 8.],
                            [x + n + steps[0] * 0.5, z],
                            [x + n + steps[0] * 0.5, z],
                        ],
                        0.9,
                    );
                }
            }
            for (enabled, offset) in [(cz > -1, 0.), (cz <= 1, steps[1] - eps)] {
                if !enabled {
                    continue;
                }
                for n in 0..(8. / steps[1]).ceil() as u32 {
                    let n = n as f32 * steps[1];
                    face(
                        [
                            [x, 4., z + n + offset],
                            [x + 8., 4., z + n + offset],
                            [x + 8., 0., z + n + offset],
                            [x, 0., z + n + offset],
                        ],
                        [
                            [x, z + n + steps[1] * 0.5],
                            [x + 8., z + n + steps[1] * 0.5],
                            [x + 8., z + n + steps[1] * 0.5],
                            [x, z + n + steps[1] * 0.5],
                        ],
                        0.8,
                    );
                }
            }
        }
    }
    mesh
}

#[cfg(test)]
pub fn clouds(
    position: Vec3,
    ticks: f64,
    fancy: bool,
    height: f32,
    size: [u32; 2],
    view: f32,
) -> Mesh {
    let placement = CloudPlacement::new(position, ticks, fancy, height, size, view);
    let [x, y, z, scale] = placement.origin;
    let [u, v, divisor, _] = placement.uv;
    let mut mesh = cloud_mesh(placement.topology);
    for vertex in &mut mesh.vertices {
        let [px, py, pz] = vertex.position;
        vertex.position = [(px - x) * scale, y + py, (pz - z) * scale];
        let [pu, pv] = vertex.uv;
        vertex.uv = if fancy {
            [(pu + u) / divisor, (pv + v) / divisor]
        } else {
            [u + pu / divisor, v + pv / divisor]
        };
    }
    mesh
}

#[cfg(test)]
mod tests;
