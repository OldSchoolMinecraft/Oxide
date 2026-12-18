//! How near raytraced audio comes to what brute force finds.
//!
//! `Reference` is a second tracer that shares nothing with the one that plays: it sends a
//! great many rays from the source, follows each for as long as it carries anything, and
//! counts what passes through a ball around the listener. `subject` renders a click
//! through the code that plays, and both are measured alike, in three bands: how long the
//! ringing takes to die away, when the first tenth of it has come, and how loud it is.
use super::*;
use std::f64::consts::PI;

pub(super) mod subject;

/// Metres a second: a block is a metre.
const AIR_SPEED: f64 = 343.;
const WATER_SPEED: f64 = 1480.;
pub(super) const MIDDLES: [f32; 3] = [250., 1000., 4000.];
/// What the air takes of a sound's energy a metre, by band.
const AIR_LOSS: [f64; 3] = [0.0002, 0.001, 0.005];
/// The share of what a face throws back that goes every way and not as from a mirror.
const SCATTER: f64 = 0.5;
pub(super) const RATE: u32 = 48_000;
/// A bin of an echogram, in seconds.
const BIN: f64 = 0.0005;
const BINS: usize = 8000;
/// The radius of the ball around the listener.
const EAR: f64 = 0.75;

const LOW: i32 = -64;
const SIDE: i32 = 128;

type Fill = ([i32; 3], [i32; 3], u8);
pub(super) struct Scene {
    pub name: &'static str,
    fills: Vec<Fill>,
    pub listener: DVec3,
    pub source: DVec3,
    /// Nothing stands between the two.
    pub in_view: bool,
    submerged: bool,
}

impl Scene {
    pub fn terrain(&self) -> Terrain {
        let mut terrain = Terrain::empty();
        for x in -4..4 {
            for z in -4..4 {
                terrain.chunks.insert((x, z), Chunk::new());
            }
        }
        for &(min, max, id) in &self.fills {
            for x in min[0]..=max[0] {
                for z in min[2]..=max[2] {
                    let key = (x >> 4, z >> 4);
                    let chunk = terrain.chunks.get_mut(&key).unwrap();
                    let chunk = std::sync::Arc::make_mut(chunk);
                    for y in min[1]..=max[1] {
                        chunk.set_block(IVec3::new(x, y, z), id, 0);
                    }
                }
            }
        }
        terrain
    }
}

/// Places a player would know, of cubes only, so that both tracers see the same shapes.
pub(super) fn scenes() -> Vec<Scene> {
    let rock: Fill = ([-60, 30, -60], [59, 100, 59], STONE);
    let field: Fill = ([-64, 60, -64], [63, 63, 63], GRASS);
    let at = DVec3::new;
    let scene = |name, fills: Vec<Fill>, listener, source| Scene {
        name,
        fills,
        listener,
        source,
        in_view: true,
        submerged: false,
    };
    vec![
        scene(
            "stone cell",
            vec![rock, ([0, 64, 0], [4, 68, 4], AIR)],
            at(1.5, 65.6, 1.5),
            at(3.6, 65.2, 3.4),
        ),
        scene(
            "wool room",
            vec![
                rock,
                ([-1, 63, -1], [7, 69, 7], WOOL),
                ([0, 64, 0], [6, 68, 6], AIR),
            ],
            at(1.5, 65.6, 1.5),
            at(5.2, 65.2, 4.4),
        ),
        scene(
            "plank hall",
            vec![
                field,
                ([-1, 63, -1], [14, 70, 10], WOOD),
                ([0, 64, 0], [13, 69, 9], AIR),
            ],
            at(2.5, 65.6, 2.5),
            at(9.5, 65.2, 6.5),
        ),
        scene(
            "cavern",
            vec![rock, ([-13, 50, -11], [12, 65, 10], AIR)],
            at(-6.5, 52., 2.5),
            at(3.5, 52., -3.5),
        ),
        scene(
            "long tunnel",
            vec![rock, ([-20, 64, 0], [20, 66, 1], AIR)],
            at(-3.5, 65.5, 1.),
            at(4.5, 65.3, 1.),
        ),
        Scene {
            in_view: false,
            ..scene(
                "tunnel bend",
                vec![
                    rock,
                    ([-10, 64, 0], [9, 66, 2], AIR),
                    ([7, 64, 3], [9, 66, 18], AIR),
                ],
                at(1.5, 65.5, 1.5),
                at(8.5, 65.3, 8.5),
            )
        },
        scene(
            "doorway open",
            vec![
                field,
                ([-1, 63, -1], [8, 68, 8], COBBLESTONE),
                ([0, 64, 0], [7, 67, 7], AIR),
                ([8, 64, 3], [8, 65, 4], AIR),
            ],
            at(2.5, 65.6, 2.5),
            at(5.5, 65.2, 5.5),
        ),
        scene(
            "doorway shut",
            vec![
                field,
                ([-1, 63, -1], [8, 68, 8], COBBLESTONE),
                ([0, 64, 0], [7, 67, 7], AIR),
                ([8, 64, 3], [8, 65, 4], WOOD),
            ],
            at(2.5, 65.6, 2.5),
            at(5.5, 65.2, 5.5),
        ),
        scene(
            "open field",
            vec![field],
            at(0.5, 65.6, 0.5),
            at(6.5, 65., 2.5),
        ),
        scene(
            "half-open porch",
            vec![
                field,
                ([-1, 63, -1], [9, 63, 6], STONE),
                ([-1, 64, -1], [9, 67, -1], STONE),
                ([-1, 64, 0], [-1, 67, 6], STONE),
                ([-1, 68, -1], [9, 68, 6], WOOD),
            ],
            at(2.5, 65.6, 2.5),
            at(6.5, 65.2, 3.5),
        ),
        Scene {
            submerged: true,
            ..scene(
                "underwater",
                vec![
                    field,
                    ([-11, 49, -11], [10, 63, 10], SAND),
                    ([-10, 50, -10], [9, 62, 9], WATER_STILL),
                    ([-10, 63, -10], [9, 63, 9], AIR),
                ],
                at(-2.5, 56.5, 0.5),
                at(3.5, 55.5, 2.5),
            )
        },
        scene(
            "two joined halls",
            vec![
                rock,
                ([-14, 64, -6], [-2, 70, 5], AIR),
                ([2, 64, -6], [14, 70, 5], AIR),
                ([-1, 64, -2], [1, 67, 1], AIR),
            ],
            at(-5.5, 65.6, -0.5),
            at(6.5, 65.2, 0.5),
        ),
        scene(
            "ravine",
            vec![
                ([-60, 30, -60], [59, 80, 59], STONE),
                ([-20, 60, 0], [20, 80, 5], AIR),
            ],
            at(-2.5, 61.6, 2.5),
            at(4.5, 61.2, 3.5),
        ),
        scene(
            "glass house",
            vec![
                field,
                ([-1, 64, -1], [9, 69, 9], GLASS),
                ([0, 64, 0], [8, 68, 8], AIR),
            ],
            at(2.5, 65.6, 2.5),
            at(6.5, 65.2, 5.5),
        ),
    ]
}

/// What a face throws back of a sound's energy, by band. The middle is what `describe`
/// always had; the others lie to either side of it as measured walls, panes, boards,
/// curtains and soils do.
fn faces(id: u8) -> [f64; 3] {
    match id {
        STONE | COBBLESTONE => [0.90, 0.85, 0.75],
        WOOL => [0.25, 0.10, 0.08],
        WOOD => [0.50, 0.65, 0.62],
        GRASS => [0.65, 0.40, 0.25],
        GLASS => [0.80, 0.90, 0.95],
        SAND => [0.60, 0.35, 0.25],
        _ => panic!("no such face in these scenes: {id}"),
    }
}
/// Water meeting air throws back nearly all of it.
const SURFACE: f64 = 0.97;

/// What a click comes back as at the listener, as energy beside the click itself come
/// straight, in bins of time after that.
pub(super) struct Echogram(pub [Vec<f64>; 3]);

struct Reference {
    grid: Vec<u8>,
    submerged: bool,
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn sphere(&mut self) -> DVec3 {
        let y = 2. * self.roll() - 1.;
        let (sin, cos) = (2. * PI * self.roll()).sin_cos();
        let radius = (1. - y * y).sqrt();
        DVec3::new(cos * radius, y, sin * radius)
    }
}

impl Reference {
    fn new(scene: &Scene) -> Self {
        let mut grid = vec![AIR; (SIDE * SIDE * SIDE) as usize];
        for &(min, max, id) in &scene.fills {
            for x in min[0]..=max[0] {
                for y in min[1]..=max[1] {
                    for z in min[2]..=max[2] {
                        grid[Self::index(IVec3::new(x, y, z)).unwrap()] = id;
                    }
                }
            }
        }
        Self {
            grid,
            submerged: scene.submerged,
        }
    }
    fn index(cell: IVec3) -> Option<usize> {
        let cell = cell - IVec3::new(LOW, 0, LOW);
        (cell.min_element() >= 0 && cell.max_element() < SIDE)
            .then(|| ((cell.x * SIDE + cell.y) * SIDE + cell.z) as usize)
    }

    /// The face a ray meets: how far off, across which axis, and what it throws back.
    fn meet(&self, from: DVec3, direction: DVec3) -> Option<(f64, usize, [f64; 3])> {
        let mut cell = from.floor().as_ivec3();
        loop {
            // To the nearest of the three planes by which the ray can leave the cell,
            // worked out afresh each time: slow, and nothing to go astray.
            let (mut far, mut axis) = (f64::INFINITY, 0);
            for a in 0..3 {
                if direction[a].abs() > 1e-12 {
                    let plane = f64::from(cell[a]) + if direction[a] > 0. { 1. } else { 0. };
                    let t = (plane - from[a]) / direction[a];
                    if t < far {
                        (far, axis) = (t, a);
                    }
                }
            }
            cell[axis] += if direction[axis] > 0. { 1 } else { -1 };
            let id = self.grid[Self::index(cell)?];
            if self.submerged {
                match id {
                    WATER_STILL => continue,
                    AIR => return Some((far, axis, [SURFACE; 3])),
                    _ => {}
                }
            }
            if id != AIR {
                return Some((far, axis, faces(id)));
            }
        }
    }

    fn trace(&self, scene: &Scene, rays: usize, bounces: usize, scatter: f64) -> Echogram {
        let mut bins = [(); 3].map(|()| vec![0.; BINS]);
        let speed = if self.submerged {
            WATER_SPEED
        } else {
            AIR_SPEED
        };
        let straight = scene.source.distance(scene.listener);
        // Energy as it passes through the ball, beside the click's come straight.
        let unit = 4. * PI * straight * straight / (4. / 3. * PI * EAR.powi(3)) / rays as f64;
        for ray in 0..rays {
            let mut dice = Dice((ray as u64).wrapping_mul(0x5851_F42D_4C95_7F2D));
            let (mut from, mut direction) = (scene.source, dice.sphere());
            let (mut energy, mut gone) = ([1.; 3], 0.);
            for bounce in 0..=bounces {
                let hit = self.meet(from, direction);
                let length = hit.map_or(400., |hit| hit.0);
                if bounce > 0 {
                    let toward = scene.listener - from;
                    let along = toward.dot(direction);
                    let half = EAR * EAR - (toward.length_squared() - along * along);
                    if half > 0. {
                        let half = half.sqrt();
                        let (near, far) = ((along - half).max(0.), (along + half).min(length));
                        if far > near {
                            let path = gone + (near + far) / 2.;
                            let bin = ((path - straight).max(0.) / speed / BIN) as usize;
                            for band in 0..3 {
                                if bin < BINS {
                                    bins[band][bin] += unit
                                        * energy[band]
                                        * (far - near)
                                        * (-AIR_LOSS[band] * path).exp();
                                }
                            }
                        }
                    }
                }
                let Some((length, axis, back)) = hit else {
                    break;
                };
                gone += length;
                for band in 0..3 {
                    energy[band] *= back[band];
                }
                if energy.iter().all(|energy| *energy < 1e-7) {
                    break;
                }
                let mut normal = DVec3::ZERO;
                normal[axis] = -direction[axis].signum();
                from += direction * length + normal * 1e-6;
                if dice.roll() < scatter {
                    direction = (normal + dice.sphere()).normalize_or(normal);
                } else {
                    direction[axis] = -direction[axis];
                }
            }
        }
        Echogram(bins)
    }
}

pub(super) fn reference(scene: &Scene, rays: usize) -> Echogram {
    Reference::new(scene).trace(scene, rays, 400, SCATTER)
}

/// What is heard of a ringing.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ringing {
    /// Seconds to fall 60 dB, by band, from how it falls between 5 and 25.
    pub decay: [f64; 3],
    /// Seconds until the first tenth of it has come, in the middle band.
    pub early: f64,
    /// Decibels beside the sound itself, by band.
    pub level: [f64; 3],
}

fn decay(energy: &[f64], step: f64) -> f64 {
    let mut left: f64 = energy.iter().sum();
    let all = left;
    let (mut n, mut x, mut y, mut xx, mut xy) = (0., 0., 0., 0., 0.);
    for (index, energy) in energy.iter().enumerate() {
        let down = 10. * (left / all).max(1e-30).log10();
        if (-25. ..=-5.).contains(&down) {
            let time = index as f64 * step;
            (n, x, y, xx, xy) = (
                n + 1.,
                x + time,
                y + down,
                xx + time * time,
                xy + time * down,
            );
        }
        left -= energy;
    }
    let slope = (n * xy - x * y) / (n * xx - x * x);
    if slope.is_finite() && slope < 0. {
        -60. / slope
    } else {
        0.
    }
}

fn tenth(energy: &[f64], step: f64) -> f64 {
    let goal = energy.iter().sum::<f64>() / 10.;
    let mut sum = 0.;
    for (index, energy) in energy.iter().enumerate() {
        if sum + energy >= goal && *energy > 0. {
            return (index as f64 + (goal - sum) / energy) * step;
        }
        sum += energy;
    }
    0.
}

impl Ringing {
    pub fn of_echogram(echogram: &Echogram) -> Self {
        Self {
            decay: std::array::from_fn(|band| decay(&echogram.0[band], BIN)),
            early: tenth(&echogram.0[1], BIN),
            level: std::array::from_fn(|band| {
                10. * echogram.0[band].iter().sum::<f64>().max(1e-9).log10()
            }),
        }
    }

    /// Of `heard`, a click as it comes out with its ringing, and `dry`, without. Beside
    /// the sound as it would be in view of it, `unmuffled`, or as it is heard.
    pub fn of_samples(heard: &[[f32; 2]], dry: &[[f32; 2]], unmuffled: bool) -> Self {
        let step = 1. / f64::from(RATE);
        let wet: Vec<_> = heard
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                let dry = dry.get(index).copied().unwrap_or_default();
                [frame[0] - dry[0], frame[1] - dry[1]]
            })
            .collect();
        let click = [[1_f32; 2]];
        let beside = if unmuffled { &click[..] } else { dry };
        let energy = |frames: &[[f32; 2]], band: usize| {
            let mut sum = vec![0.; frames.len().max(4800)];
            for channel in 0..2 {
                let samples = frames.iter().map(|frame| f64::from(frame[channel]));
                for (sum, sample) in sum.iter_mut().zip(through(samples, MIDDLES[band])) {
                    *sum += 0.5 * sample * sample;
                }
            }
            sum
        };
        // The band's own lag is not the room's.
        let lag = tenth(&energy(&click, 1), step);
        Self {
            decay: std::array::from_fn(|band| decay(&energy(&wet, band), step)),
            early: (tenth(&energy(&wet, 1), step) - lag).max(0.),
            level: std::array::from_fn(|band| {
                let ratio = energy(&wet, band).iter().sum::<f64>()
                    / energy(beside, band).iter().sum::<f64>();
                10. * ratio.max(1e-9).log10()
            }),
        }
    }
}

/// An octave around `middle`: two band-passes, one after the other.
fn through(samples: impl Iterator<Item = f64>, middle: f32) -> impl Iterator<Item = f64> {
    let turn = 2. * PI * f64::from(middle) / f64::from(RATE);
    let alpha = turn.sin() / (2. * 1.414);
    let (b, a1, a2, a0) = (alpha, -2. * turn.cos(), 1. - alpha, 1. + alpha);
    let mut held = [[0_f64; 4]; 2];
    samples
        .chain(std::iter::repeat_n(0., 4800))
        .map(move |sample| {
            let mut x = sample;
            for [x1, x2, y1, y2] in &mut held {
                let y = (b * x - b * *x2 - a1 * *y1 - a2 * *y2) / a0;
                (*x2, *x1, *y2, *y1) = (*x1, x, *y1, y);
                x = y;
            }
            x
        })
}

/// How far `heard` is from `truth`: the decay and the early part as shares, the level in
/// decibels once `offset`, how loud ringing is played everywhere, is taken from it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Miss {
    pub decay: f64,
    pub early: f64,
    pub level: f64,
}

/// Shorter than this is no ringing at all, and quieter than this is not heard.
const LEAST_DECAY: f64 = 0.05;
const LEAST_EARLY: f64 = 0.002;
const LEAST_LEVEL: f64 = -30.;

fn miss(heard: &Ringing, truth: &Ringing, offset: f64) -> Miss {
    let share = |a: f64, b: f64, least: f64| (a.max(least) / b.max(least)).ln().abs();
    let mut miss = Miss {
        early: share(heard.early, truth.early, LEAST_EARLY),
        ..Default::default()
    };
    for band in 0..3 {
        miss.decay += share(heard.decay[band], truth.decay[band], LEAST_DECAY) / 3.;
        miss.level += ((heard.level[band] - offset).max(LEAST_LEVEL)
            - truth.level[band].max(LEAST_LEVEL))
        .abs()
            / 3.;
    }
    miss
}

/// Every scene's miss, its name with it, and their means; printed as a table.
pub(super) fn compare(rays: usize) -> (Vec<(&'static str, Miss)>, Miss) {
    let scenes = scenes();
    let found: Vec<(Ringing, Ringing)> = std::thread::scope(|scope| {
        let running: Vec<_> = scenes
            .iter()
            .map(|scene| {
                scope.spawn(move || {
                    let truth = Ringing::of_echogram(&reference(scene, rays));
                    let terrain = scene.terrain();
                    let (heard, dry) = subject::click(&terrain, scene.listener, scene.source);
                    (Ringing::of_samples(&heard, &dry, !scene.in_view), truth)
                })
            })
            .collect();
        running
            .into_iter()
            .map(|running| running.join().unwrap())
            .collect()
    });
    // How loud ringing is played everywhere is a matter of taste, not of physics: the one
    // offset that suits this code best is found for it and taken away.
    let mut differences: Vec<_> = found
        .iter()
        .flat_map(|(heard, truth)| (0..3).map(move |b| heard.level[b] - truth.level[b]))
        .collect();
    differences.sort_by(f64::total_cmp);
    let offset = differences[differences.len() / 2];
    println!("level offset {offset:.1} dB");
    println!(
        "{:<17}{:>24}{:>24}{:>14}{:>22}{:>22}   misses: decay early level",
        "scene", "decay s", "true", "early ms", "level dB", "true"
    );
    let mut misses = Vec::new();
    let mut mean = Miss::default();
    for (scene, (heard, truth)) in scenes.iter().zip(&found) {
        let miss = miss(heard, truth, offset);
        let three = |v: [f64; 3], p: usize| v.map(|v| format!("{v:>6.p$}")).join(" ");
        println!(
            "{:<17}{:>24}{:>24}{:>14}{:>22}{:>22}   {:>6.1}% {:>6.1}% {:>5.2} dB",
            scene.name,
            three(heard.decay, 3),
            three(truth.decay, 3),
            format!("{:.1}/{:.1}", heard.early * 1e3, truth.early * 1e3),
            three(heard.level.map(|level| level - offset), 1),
            three(truth.level, 1),
            miss.decay * 100.,
            miss.early * 100.,
            miss.level,
        );
        let share = 1. / scenes.len() as f64;
        mean.decay += miss.decay * share;
        mean.early += miss.early * share;
        mean.level += miss.level * share;
        misses.push((scene.name, miss));
    }
    println!(
        "mean miss: decay {:.1}%, early {:.1}%, level {:.2} dB",
        mean.decay * 100.,
        mean.early * 100.,
        mean.level
    );
    (misses, mean)
}

/// The reference against what is known without tracing anything: in a plain box whose
/// faces scatter all they throw back, Eyring's decay and the level of a diffuse field.
#[test]
fn the_reference_agrees_with_known_rooms() {
    for (id, size) in [(STONE, 10), (WOOD, 10), (STONE, 5), (GLASS, 16)] {
        let middle = f64::from(size) / 2.;
        let scene = Scene {
            name: "box",
            fills: vec![
                ([-1, 63, -1], [size, 64 + size, size], id),
                ([0, 64, 0], [size - 1, 63 + size, size - 1], AIR),
            ],
            listener: DVec3::new(middle * 0.6, 64. + middle * 0.8, middle * 0.7),
            source: DVec3::new(middle * 1.4, 64. + middle * 1.1, middle * 1.3),
            in_view: true,
            submerged: false,
        };
        let echogram = Reference::new(&scene).trace(&scene, 60_000, 400, 1.);
        let found = Ringing::of_echogram(&echogram);
        let (volume, surface) = (f64::from(size).powi(3), 6. * f64::from(size).powi(2));
        for band in 0..3 {
            let back = faces(id)[band];
            let lost = -surface * back.ln() + 4. * AIR_LOSS[band] * volume;
            let eyring = 24. * 10_f64.ln() / AIR_SPEED * volume / lost;
            let off = found.decay[band] / eyring - 1.;
            assert!(off.abs() < 0.12, "{id} {size} {band}: {off}");
            // 4(1-a)/A of the power, beside 1/(4 pi r^2) come straight.
            let straight = scene.source.distance_squared(scene.listener);
            let absorbed = surface * (1. - back) + 4. * AIR_LOSS[band] * volume;
            let level = 10. * (16. * PI * straight * back / absorbed).log10();
            let off = found.level[band] - level;
            assert!(off.abs() < 1., "{id} {size} {band}: {off} dB");
        }
    }
}

/// Writes `frames` as a 16-bit stereo WAV.
fn write_wav(path: &std::path::Path, frames: &[[f32; 2]]) {
    let mut bytes = Vec::new();
    let size = frames.len() as u32 * 4;
    bytes.extend(b"RIFF");
    bytes.extend((36 + size).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 4).to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    for sample in frames.iter().flatten() {
        bytes.extend(((sample.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// Every scene with real sounds in it, to be listened to: OXIDE_ACOUSTIC_WAVS is the
/// directory to write to, and OXIDE_ACOUSTIC_SOUNDS names .ogg files, `;` between them,
/// played one after another.
#[test]
#[ignore = "writes WAVs to listen to"]
fn write_the_scenes() {
    let out = std::path::PathBuf::from(std::env::var("OXIDE_ACOUSTIC_WAVS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let mut samples = Vec::new();
    for path in std::env::var("OXIDE_ACOUSTIC_SOUNDS").unwrap().split(';') {
        let file = std::fs::File::open(path).unwrap();
        let sound = rodio::Decoder::new(std::io::BufReader::new(file)).unwrap();
        let sound = rodio::source::UniformSourceIterator::new(sound, 1, RATE);
        samples.extend(sound);
        samples.extend(std::iter::repeat_n(0., RATE as usize));
    }
    for scene in scenes() {
        let name = scene.name.replace(' ', "-");
        let frames = subject::play(&scene.terrain(), scene.listener, scene.source, &samples);
        write_wav(&out.join(format!("{name}.wav")), &frames);
    }
}

/// Ten seconds of walking in under roofs of boards, glass, stone and wool and out again, in
/// the rain: OXIDE_ACOUSTIC_WAVS as above, and OXIDE_ACOUSTIC_RAIN a mod's rain.ogg.
#[test]
#[ignore = "writes WAVs to listen to"]
fn write_the_rain() {
    use crate::acoustic_filter::{Filtered, controls};
    let out = std::path::PathBuf::from(std::env::var("OXIDE_ACOUSTIC_WAVS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let file = std::fs::File::open(std::env::var("OXIDE_ACOUSTIC_RAIN").unwrap()).unwrap();
    let rain = rodio::Decoder::new(std::io::BufReader::new(file)).unwrap();
    let rain: Vec<f32> = rodio::source::UniformSourceIterator::new(rain, 2, RATE).collect();
    for (name, id) in [
        ("boards", WOOD),
        ("glass", GLASS),
        ("stone", STONE),
        ("wool", WOOL),
    ] {
        let scene = Scene {
            name,
            fills: vec![
                ([-64, 60, -64], [63, 63, 63], GRASS),
                ([0, 67, -12], [20, 67, 12], id),
            ],
            listener: DVec3::ZERO,
            source: DVec3::ZERO,
            in_view: true,
            submerged: false,
        };
        let terrain = scene.terrain();
        let set = controls();
        let samples = rain.iter().copied().cycle().take(RATE as usize * 2 * 10);
        let source = rodio::buffer::SamplesBuffer::new(2, RATE, samples.collect::<Vec<_>>());
        let mut heard = Filtered::dry(source, set.clone());
        let mut survey = Survey::default();
        let mut frames = Vec::new();
        // Looked at anew five times a second, as the game has it.
        for turn in 0..50 {
            let along = f64::from(turn) / 5. * 4.3;
            let x = if along > 21.5 { 43. - along } else { along } - 8.;
            let listener = DVec3::new(x, 65.6, 0.5);
            let view = View::new(&terrain, listener);
            survey.take(&view, listener);
            let rain = survey.rain(&view);
            set.set_tone(rain.map(|band| band / rain[1].max(1e-4)));
            set.set(rain[1], OPEN, 0., 0.1);
            for _ in 0..RATE / 5 {
                let (Some(left), Some(right)) = (heard.next(), heard.next()) else {
                    break;
                };
                frames.push([left * 0.5, right * 0.5]);
            }
        }
        write_wav(&out.join(format!("rain-{name}.wav")), &frames);
    }
}

/// What this code's forerunner, one mean reflection and one mean distance, missed by at
/// 778e06e, with a million rays to the reference.
const BEFORE: Miss = Miss {
    decay: 0.455,
    early: 1.026,
    level: 3.89,
};

#[test]
fn it_stays_near_the_truth() {
    let (scenes, mean) = compare(40_000);
    assert!(mean.decay < BEFORE.decay / 6., "{mean:?}");
    assert!(mean.early < BEFORE.early / 6., "{mean:?}");
    assert!(mean.level < BEFORE.level / 3.5, "{mean:?}");
    for (name, miss) in scenes {
        assert!(
            miss.decay < 0.3 && miss.early < 0.5 && miss.level < 4.,
            "{name}: {miss:?}"
        );
    }
}

/// The table, with a great many rays, and what looking took: `--ignored --nocapture`, in
/// release; `OXIDE_ACOUSTIC_DETAIL` says how closely to look.
#[test]
#[ignore = "slow: the full comparison"]
fn the_whole_comparison() {
    compare(1_000_000);
    let detail = subject::detail();
    let (mut looking, mut each, scenes) = (0., 0., scenes());
    for scene in &scenes {
        let terrain = scene.terrain();
        let view = View::new(&terrain, scene.listener);
        let mut survey = Survey::new(detail);
        let share = 1e6 / 50. / scenes.len() as f64;
        let started = std::time::Instant::now();
        for _ in 0..50 {
            survey.take(&view, scene.listener);
        }
        looking += started.elapsed().as_secs_f64() * share;
        let started = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(survey.echo(&view, scene.source, 1.));
        }
        each += started.elapsed().as_secs_f64() * share;
    }
    println!("{detail:?}: {looking:.0} us to look around, {each:.1} us for a sound");
}
