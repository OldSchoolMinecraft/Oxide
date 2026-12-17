//! Better Night Sky's visitor (`mods/better-night-sky/scripts/visitor.luau`), run by the real
//! host over Beta's own land: ChunkProviderGenerate's terrain and caves, with its populate's
//! trees, lakes and plants. A visit is called down again and again, the player standing in
//! the open, in a forest, in water, on hills and in caves, and what the mod draws is read
//! back every tick and held to what a visit must be:
//!
//! - no part of the saucer or the cow is inside a block that stops the player, and nothing
//!   of its light is either;
//! - the cow starts standing on the ground;
//! - no part moves further in a tick than its top speed: nothing jumps;
//! - the saucer comes, its beam lights the cow, the cow is drawn up, and the saucer leaves,
//!   in that order, and then nothing of it is left;
//! - it is the same every time, and nothing goes to the server.
//!
//! Some visits are disturbed: the player walks off, dies, goes to the Nether or leaves the
//! world for a while. `OXIDE_VISITOR_RUNS` sets how many visits are called (40 if unset);
//! the answer, with how often there was no place to come down and what a visit costs, is
//! printed.

use super::*;
use crate::{
    block_update::{ChunkKey, Level, Ticks},
    chunk::Chunk,
    generation::{Biome, Generator},
    light_queue,
    modding::{
        mod_events::{CameraView, PlayerView, WorldView},
        mod_pack::tests::write_mod,
        mod_ui::Source,
        mod_world::WorldComposite,
    },
    nbt::Tag,
    terrain::Terrain,
    world_tick::Weather,
};
use glam::{DVec3, IVec3, Mat4, Vec3};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// The visit's beats, as `visitor.luau` times them from the moment it found a place.
const GONE: f64 = 560.;
const SEARCH: f64 = 600.;
/// How far a part may move in a tick: the saucer leaves at over 40 blocks a tick, and
/// nothing of the cow moves a block in one.
const SAUCER_TOP: f64 = 45.;
const COW_TOP: f64 = 1.;
/// No more than a tenth of a frame's 20,000 vertices.
const MOST_VERTICES: usize = 2000;
/// The mod's models, in the order it loads them, and which are the cow's.
const MODELS: [&str; 7] = [
    "hull", "rim", "dome", "hatch", "cow_body", "cow_head", "cow_leg",
];

/// Chunks generated and decorated as the game does as it makes a world's spawn area.
struct Land<'a> {
    generator: &'a Generator,
    chunks: HashMap<ChunkKey, Arc<Chunk>>,
    populated: HashSet<ChunkKey>,
    lights: light_queue::Queue,
    ticks: Ticks,
}

impl Level for Land<'_> {
    fn loaded(&self, key: ChunkKey) -> bool {
        self.chunks.contains_key(&key)
    }
    fn chunk(&mut self, key: ChunkKey) -> &Chunk {
        let generator = self.generator;
        self.chunks
            .entry(key)
            .or_insert_with(|| generator.chunk(key.0, key.1))
    }
    fn chunk_mut(&mut self, key: ChunkKey) -> &mut Chunk {
        self.chunk(key);
        Arc::make_mut(self.chunks.get_mut(&key).expect("the chunk was just made"))
    }
    fn populated(&self, key: ChunkKey) -> bool {
        self.populated.contains(&key)
    }
    fn set_populated(&mut self, key: ChunkKey) {
        self.populated.insert(key);
    }
    fn add_tile_entity(&mut self, _key: ChunkKey, _tag: Tag) {}
    fn remove_tile_entity(&mut self, _p: IVec3) {}
    fn light_queue(&mut self) -> &mut light_queue::Queue {
        &mut self.lights
    }
    fn ticks(&mut self) -> &mut Ticks {
        &mut self.ticks
    }
    fn time(&self) -> i64 {
        0
    }
    fn weather(&self) -> Weather {
        Weather::default()
    }
    fn sky_subtracted(&self) -> i32 {
        0
    }
    fn biome(&self, x: i32, z: i32) -> Biome {
        Biome::of(&self.generator.climate, x, z)
    }
}

/// Beta's land for `seed`, `reach` chunks each way from the origin, decorated.
fn land(seed: i64, reach: i32) -> Terrain {
    let generator = Generator::new(seed);
    let chunks = std::thread::scope(|scope| {
        std::thread::Builder::new()
            // populate's springs run their flow at once, deep in the stack.
            .stack_size(256 << 20)
            .spawn_scoped(scope, || {
                let mut land = Land {
                    generator: &generator,
                    chunks: HashMap::new(),
                    populated: HashSet::new(),
                    lights: light_queue::Queue::default(),
                    ticks: Ticks::default(),
                };
                for cx in -reach - 1..=reach {
                    for cz in -reach - 1..=reach {
                        for key in [(cx, cz), (cx + 1, cz), (cx, cz + 1), (cx + 1, cz + 1)] {
                            land.chunk(key);
                        }
                        land.populated.insert((cx, cz));
                        crate::decoration::populate(&mut land, &generator, (cx, cz));
                        land.lights = light_queue::Queue::default();
                    }
                }
                land.chunks
            })
            .unwrap()
            .join()
            .unwrap()
    });
    let mut terrain = Terrain::empty();
    for (key, chunk) in chunks {
        if key.0.abs() <= reach && key.1.abs() <= reach {
            terrain.chunks.insert(key, chunk);
        }
    }
    terrain
}

fn stops(terrain: &Terrain, at: IVec3) -> bool {
    terrain.collision(at).next().is_some()
}

/// Where a player stands at a column, and what sort of place it is: in the open, on hills,
/// under trees, swimming, or (with `cave`) in a cave under it.
fn stand(terrain: &Terrain, x: i32, z: i32, cave: bool) -> Option<(DVec3, &'static str)> {
    let block = |y: i32| terrain.block(IVec3::new(x, y, z));
    let top = (1..127).rev().find(|&y| block(y) != crate::block::AIR)?;
    let feet = |y: i32| DVec3::new(f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5);
    let open =
        |y: i32| !stops(terrain, IVec3::new(x, y, z)) && !stops(terrain, IVec3::new(x, y + 1, z));
    if cave {
        // Air with a floor and a roof, well under the surface.
        let y = (8..top - 6).rev().find(|&y| {
            open(y)
                && stops(terrain, IVec3::new(x, y - 1, z))
                && block(y) == crate::block::AIR
                && (y + 2..top).any(|up| stops(terrain, IVec3::new(x, up, z)))
        })?;
        return Some((feet(y), "cave"));
    }
    match block(top) {
        8 | 9 => Some((feet(top) + DVec3::Y * 0.6, "water")),
        10 | 11 => None,
        18 => {
            // Under the crown, on the ground.
            let y = (2..top).rev().find(|&y| {
                let id = block(y - 1);
                stops(terrain, IVec3::new(x, y - 1, z)) && id != 18 && id != 17 && open(y)
            })?;
            Some((feet(y), "forest"))
        }
        _ => {
            let near = |id: u8| {
                (-6..=6).any(|dx| {
                    (-6..=6).any(|dz| {
                        (-3..=8).any(|dy| terrain.block(IVec3::new(x + dx, top + dy, z + dz)) == id)
                    })
                })
            };
            let heights: Vec<i32> = [(-16, 0), (16, 0), (0, -16), (0, 16)]
                .iter()
                .filter_map(|(dx, dz)| {
                    (1..127)
                        .rev()
                        .find(|&y| stops(terrain, IVec3::new(x + dx, y, z + dz)))
                })
                .collect();
            let rough = heights.iter().map(|h| (h - top).abs()).max().unwrap_or(0) >= 6;
            let kind = if near(18) {
                "forest"
            } else if rough {
                "hills"
            } else {
                "open"
            };
            Some((feet(top + 1), kind))
        }
    }
}

/// A random number from a seed, as the test picks places and times.
struct Roll(u64);
impl Roll {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Upset {
    None,
    WalksOff,
    Dies,
    Nether,
    Leaves,
}

/// A beat of the visit, as what is drawn shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Beat {
    Arrives,
    Beams,
    Takes,
    Leaves,
}

/// What the mod drew in a frame: each cube of its models, by the model, and the corners of
/// everything else.
#[derive(Default)]
struct Drawn {
    cubes: Vec<(usize, Vec<DVec3>)>,
    light: Vec<DVec3>,
    beam: bool,
    vertices: usize,
}

fn read(world: &WorldComposite, eye: DVec3, models: &HashMap<u32, usize>, beam: u32) -> Drawn {
    let mut drawn = Drawn {
        vertices: world.vertices.len(),
        ..Drawn::default()
    };
    let mut faces: Vec<Vec<[DVec3; 4]>> = vec![Vec::new(); MODELS.len()];
    for batch in &world.batches {
        let indices = &world.indices[batch.indices.start as usize..batch.indices.end as usize];
        for quad in indices.chunks(6) {
            let base = quad[0] as usize;
            let corners: [DVec3; 4] = std::array::from_fn(|i| {
                eye + Vec3::from_array(world.vertices[base + i].position).as_dvec3()
            });
            match batch.material.source {
                Source::Texture(id) if models.contains_key(&id) => faces[models[&id]].push(corners),
                Source::Texture(id) => {
                    drawn.beam |= id == beam;
                    drawn.light.extend(corners);
                }
                _ => drawn.light.extend(corners),
            }
        }
    }
    for (model, faces) in faces.into_iter().enumerate() {
        assert!(
            faces.len() % 6 == 0,
            "{} faces of the {}",
            faces.len(),
            MODELS[model]
        );
        for cube in faces.chunks(6) {
            drawn
                .cubes
                .push((model, cube.iter().flat_map(|face| *face).collect()));
        }
    }
    drawn
}

/// Whether a cube, as the corners of its faces, reaches inside a box, by separating axes:
/// the world's, the cube's edges and their crossings. Touching is not inside.
fn overlaps(corners: &[DVec3], low: DVec3, high: DVec3) -> bool {
    const INSIDE: f64 = 1e-4;
    let mut edges: Vec<DVec3> = Vec::new();
    for face in corners.chunks(4) {
        for (a, b) in [(0, 1), (1, 2)] {
            let edge = face[b] - face[a];
            if edge.length() > 1e-9 {
                let edge = edge.normalize();
                if !edges.iter().any(|known| known.cross(edge).length() < 1e-6) {
                    edges.push(edge);
                }
            }
        }
    }
    let mut axes = vec![DVec3::X, DVec3::Y, DVec3::Z];
    for (i, a) in edges.iter().enumerate() {
        for b in &edges[i + 1..] {
            axes.push(a.cross(*b));
        }
        for world in [DVec3::X, DVec3::Y, DVec3::Z] {
            axes.push(a.cross(world));
        }
    }
    let box_corners: Vec<DVec3> = (0..8)
        .map(|i| {
            DVec3::new(
                if i & 1 == 0 { low.x } else { high.x },
                if i & 2 == 0 { low.y } else { high.y },
                if i & 4 == 0 { low.z } else { high.z },
            )
        })
        .collect();
    for axis in axes {
        if axis.length() < 1e-9 {
            continue;
        }
        let axis = axis.normalize();
        let span = |points: &[DVec3]| {
            points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                let d = p.dot(axis);
                (lo.min(d), hi.max(d))
            })
        };
        let (a0, a1) = span(corners);
        let (b0, b1) = span(&box_corners);
        if a1 <= b0 + INSIDE || b1 <= a0 + INSIDE {
            return false;
        }
    }
    true
}

/// The first block that stops the player that the cube reaches into, if any.
fn inside(terrain: &Terrain, corners: &[DVec3]) -> Option<IVec3> {
    let (low, high) = corners
        .iter()
        .fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| {
            (lo.min(*p), hi.max(*p))
        });
    if low.y >= 128. || high.y < 0. {
        return None;
    }
    let (from, to) = (low.floor().as_ivec3() - IVec3::Y, high.floor().as_ivec3());
    for x in from.x..=to.x {
        for y in from.y.max(0)..=to.y.min(127) {
            for z in from.z..=to.z {
                let at = IVec3::new(x, y, z);
                if terrain
                    .collision(at)
                    .any(|bounds| overlaps(corners, bounds.min, bounds.max))
                {
                    return Some(at);
                }
            }
        }
    }
    None
}

fn point_inside(terrain: &Terrain, p: DVec3) -> bool {
    const INSIDE: f64 = 1e-3;
    p.y >= 0.
        && p.y < 128.
        && terrain.collision(p.floor().as_ivec3()).any(|b| {
            (0..3).all(|axis| p[axis] > b.min[axis] + INSIDE && p[axis] < b.max[axis] - INSIDE)
        })
}

/// One visit and what was found wrong with it.
#[derive(Default)]
struct Visit {
    kind: &'static str,
    found: bool,
    faults: Vec<String>,
    beats: Vec<Beat>,
    /// The frames drawn, each its vertices, kept for comparing two runs of one visit.
    frames: Vec<Vec<[f32; 3]>>,
    active: Vec<Duration>,
    idle: Vec<Duration>,
    most_vertices: usize,
}

struct Bed {
    terrain: Terrain,
    blocks: Arc<WorldView>,
    host: ModHost,
    root: PathBuf,
    models: HashMap<u32, usize>,
    beam: u32,
    world: String,
}

const CALLER: &str = r#"
oxide.events.on("chat", function(line)
    if line == "summon" then
        print("summoned", oxide.mods.call("better-night-sky", "visitor"))
    elseif line == "visits" then
        print("visits", oxide.mods.call("better-night-sky", "visits"))
    end
end)
"#;

fn bed(name: &str, seed: i64, terrain: Terrain) -> Bed {
    let root = scratch(name).join("mods");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/better-night-sky");
    copy_pack(&source, &root.join("local/better-night-sky"));
    write_mod(
        &root.join("local"),
        "visit.caller",
        r#","depends":{"better-night-sky":">=1.1"}"#,
        CALLER,
    );
    let mut host = host(&root);
    let (uploads, _) = host.take_textures();
    let squares: Vec<u32> = uploads
        .iter()
        .filter(|upload| (upload.width, upload.height) == (64, 64))
        .map(|upload| upload.id)
        .collect();
    assert_eq!(squares.len(), MODELS.len(), "{:#?}", host.log(30));
    let beam = uploads
        .iter()
        .find(|upload| (upload.width, upload.height) == (16, 64))
        .expect("the beam's picture")
        .id;
    let blocks = Arc::new(WorldView {
        chunks: terrain.chunks.clone(),
        ..WorldView::default()
    });
    Bed {
        terrain,
        blocks,
        host,
        root,
        models: squares
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect(),
        beam,
        world: format!("Visited {seed}"),
    }
}

fn view(bed: &Bed, feet: DVec3, yaw: f32, time: f64) -> HostView {
    let eye = feet + DVec3::Y * 1.62;
    let (yaw_r, pitch_r) = (yaw.to_radians(), (-8f32).to_radians());
    let look = Vec3::new(
        -yaw_r.sin() * pitch_r.cos(),
        -pitch_r.sin(),
        yaw_r.cos() * pitch_r.cos(),
    );
    let matrix = Mat4::perspective_rh(70f32.to_radians(), 16. / 9., 0.05, 1000.)
        * Mat4::look_to_rh(Vec3::ZERO, look, Vec3::Y);
    HostView {
        in_world: true,
        singleplayer: true,
        world: bed.world.clone(),
        username: "Steve".into(),
        gui: (427., 240.),
        gui_scale: 2.,
        window: (854, 480),
        player: PlayerView {
            position: feet.to_array(),
            yaw,
            pitch: -8.,
            health: 20,
            on_ground: true,
            ..PlayerView::default()
        },
        camera: Some(CameraView { matrix, eye }),
        blocks: Some(bed.blocks.clone()),
        time: Some(time),
        ..HostView::default()
    }
}

/// One tick: the game's update with `chat` for the mods, then a frame. How long the two
/// took.
fn tick(host: &mut ModHost, view: &HostView, chat: Vec<String>) -> Duration {
    let started = Instant::now();
    host.advance(
        view.clone(),
        false,
        chat,
        &[KeyCode::ControlLeft, KeyCode::KeyW],
        0.05,
    );
    host.frame(Some(view.clone()), 0.05, false);
    started.elapsed()
}

/// The newest line the caller logged that begins with `what`, split in words.
fn said(host: &ModHost, what: &str) -> Option<Vec<String>> {
    let prefix = format!("[visit.caller] {what}");
    host.log(50)
        .into_iter()
        .rev()
        .find(|line| line.starts_with(&prefix))
        .map(|line| line.split_whitespace().skip(1).map(str::to_owned).collect())
}

/// Calls a visit down with the player at `feet`, looking `yaw`, at `time`, and follows it
/// to its end, upset as `upset` says.
fn visit(
    bed: &mut Bed,
    feet: DVec3,
    yaw: f32,
    start: f64,
    upset: Upset,
    kind: &'static str,
) -> Visit {
    let mut out = Visit {
        kind,
        ..Visit::default()
    };
    // A few quiet ticks first: what the mod costs with no visit on.
    for step in 0..20 {
        let time = start - 20. + f64::from(step);
        let quiet = view(bed, feet, yaw, time);
        let spent = tick(&mut bed.host, &quiet, Vec::new());
        out.idle.push(spent);
    }
    // Called down as the player would: `/ufo` in chat, which the mod answers.
    let first = view(bed, feet, yaw, start);
    bed.host.advance(
        first.clone(),
        false,
        Vec::new(),
        &[KeyCode::ControlLeft, KeyCode::KeyW],
        0.,
    );
    if bed.host.command("/ufo") != Some(Vec::new()) {
        out.faults
            .push(format!("/ufo was not the mod's: {:#?}", bed.host.log(20)));
        return out;
    }
    let told = bed.host.take_chat();
    if !told.iter().any(|line| line.contains("Something is coming")) {
        out.faults.push(format!("/ufo said {told:?}"));
    }
    tick(&mut bed.host, &first, Vec::new());
    let mut spot: Option<(DVec3, f64)> = None;
    let mut world = WorldComposite::default();
    let mut last: HashMap<(usize, usize), (f64, Vec<DVec3>)> = HashMap::new();
    let mut player = feet;
    let mut cow_seen = false;
    let mut lowest_beat = None;
    let mut step = 1.;
    loop {
        let time = start + step;
        let age = spot.map(|(_, at)| time - at);
        // What happens to the player.
        let mut seen = view(bed, player, yaw, time);
        let mut hidden = false;
        if let Some(age) = age {
            match upset {
                Upset::WalksOff if age >= 250. => {
                    player = feet + DVec3::new(40., 0., 0.);
                    seen = view(bed, player, yaw, time);
                }
                Upset::Dies if (300. ..360.).contains(&age) => {
                    seen.player.health = 0;
                    seen.screen = Some("death");
                }
                Upset::Dies if age >= 360. => {
                    player = feet + DVec3::new(0., 0., -30.);
                    seen = view(bed, player, yaw, time);
                }
                Upset::Nether if (200. ..280.).contains(&age) => {
                    seen.player.dimension = -1;
                    hidden = true;
                }
                Upset::Leaves if (280. ..340.).contains(&age) => {
                    seen.in_world = false;
                    seen.time = None;
                    hidden = true;
                }
                _ => {}
            }
        }
        let spent = tick(&mut bed.host, &seen, Vec::new());
        if spot.is_none() {
            // Asked after the frame, in an update with no time in it: no tick passes.
            bed.host.advance(
                seen.clone(),
                false,
                vec!["visits".into()],
                &[KeyCode::ControlLeft, KeyCode::KeyW],
                0.,
            );
            if let Some(words) = said(&bed.host, "visits") {
                // visits <found> <missed> <on> [x y z at]
                if words.len() >= 8 {
                    let n = |i: usize| words[i].parse::<f64>().unwrap();
                    spot = Some((DVec3::new(n(4), n(5), n(6)), n(7)));
                    out.found = true;
                } else if words.get(3).map(String::as_str) == Some("false") {
                    break;
                }
            }
        }
        bed.host.compose_world(&mut world);
        let eye = seen.camera.unwrap().eye;
        let drawn = read(&world, eye, &bed.models, bed.beam);
        out.most_vertices = out.most_vertices.max(drawn.vertices);
        let Some((place, at)) = spot else {
            if drawn.vertices > 0 {
                out.faults
                    .push(format!("drawn before a place was found, at {step}"));
            }
            step += 1.;
            if step > SEARCH + 5. {
                out.faults.push("the search never ended".into());
                break;
            }
            continue;
        };
        let age = time - at;
        if drawn.vertices > 0 {
            out.active.push(spent);
        }
        out.frames
            .push(world.vertices.iter().map(|v| v.position).collect());
        if hidden && drawn.vertices > 0 {
            out.faults
                .push(format!("drawn at {age} with the player away ({upset:?})"));
        }
        if age >= GONE {
            if drawn.vertices > 0 {
                out.faults
                    .push(format!("{} vertices left at {age}", drawn.vertices));
            }
            if age >= GONE + 20. {
                break;
            }
            step += 1.;
            continue;
        }
        if !hidden && drawn.vertices == 0 && age >= 0. {
            out.faults.push(format!("nothing drawn at {age}"));
        }
        // Nothing inside a block.
        let mut ordinals = vec![0; MODELS.len()];
        let mut lowest_cow = f64::MAX;
        let mut hull = false;
        let mut cow = false;
        for (model, corners) in &drawn.cubes {
            if let Some(block) = inside(&bed.terrain, corners) {
                out.faults.push(format!(
                    "the {} is inside {block} ({}) at {age:.1}",
                    MODELS[*model],
                    bed.terrain.block(block)
                ));
            }
            let is_cow = *model >= 4;
            hull |= *model == 0;
            cow |= is_cow;
            if is_cow {
                lowest_cow = corners.iter().map(|p| p.y).fold(lowest_cow, f64::min);
            }
            // Nothing jumps.
            let key = (*model, ordinals[*model]);
            ordinals[*model] += 1;
            if let Some((then, before)) = last.get(&key) {
                let moved = before
                    .iter()
                    .zip(corners)
                    .map(|(a, b)| a.distance(*b))
                    .fold(0., f64::max);
                let top = if is_cow { COW_TOP } else { SAUCER_TOP } * (age - then).max(1.);
                if moved > top + 1e-6 {
                    out.faults.push(format!(
                        "the {} moved {moved:.2} blocks in {:.0} ticks at {age:.1}",
                        MODELS[*model],
                        age - then
                    ));
                }
            }
            last.insert(key, (age, corners.clone()));
        }
        for p in &drawn.light {
            if point_inside(&bed.terrain, *p) {
                out.faults
                    .push(format!("light inside a block at {p} at {age:.1}"));
                break;
            }
        }
        // The cow starts on the ground, on ground that holds it.
        if cow && !cow_seen {
            cow_seen = true;
            if (lowest_cow - place.y).abs() > 0.02 {
                out.faults.push(format!(
                    "the cow's hooves are at {lowest_cow}, the ground at {}",
                    place.y
                ));
            }
            let under = (place - DVec3::Y * 0.5).floor().as_ivec3();
            if !stops(&bed.terrain, under) {
                out.faults
                    .push(format!("nothing holds the cow up at {under}"));
            }
        }
        // The beats, in order.
        let beat = match (hull, cow, drawn.beam) {
            (_, true, _) if lowest_cow > place.y + 0.05 => Some(Beat::Takes),
            (_, true, true) => Some(Beat::Beams),
            (_, true, false) => Some(Beat::Arrives),
            (true, false, _) => Some(Beat::Leaves),
            _ => None,
        };
        if let Some(beat) = beat {
            if lowest_beat.is_some_and(|before| beat < before) {
                out.faults
                    .push(format!("{beat:?} after {lowest_beat:?} at {age:.1}"));
            }
            lowest_beat = Some(beat);
            if out.beats.last() != Some(&beat) {
                out.beats.push(beat);
            }
        }
        step += 1.;
    }
    let sends = bed.host.take_sends();
    if !sends.is_empty() {
        out.faults.push(format!("sent {sends:?}"));
    }
    out
}

fn percentile(times: &mut [Duration], share: f64) -> Duration {
    if times.is_empty() {
        return Duration::ZERO;
    }
    times.sort();
    times[((times.len() - 1) as f64 * share).round() as usize]
}

#[test]
fn the_visitor_comes_down_takes_a_cow_and_leaves_over_beta_land() {
    let runs: usize = std::env::var("OXIDE_VISITOR_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(40);
    const A_WORLD: usize = 10;
    let upsets = [
        Upset::None,
        Upset::WalksOff,
        Upset::Dies,
        Upset::Nether,
        Upset::Leaves,
    ];
    let mut visits: Vec<Visit> = Vec::new();
    let mut world_index = 0;
    let mut kept_first: Option<(usize, i64, DVec3, f32, f64, Upset, &'static str)> = None;
    let mut sounds: Vec<String> = Vec::new();
    while visits.len() < runs {
        let seed = 7_000 + world_index as i64 * 7_919;
        let started = Instant::now();
        let terrain = land(seed, 8);
        println!(
            "world {seed}: {} chunks in {:?}",
            terrain.chunks.len(),
            started.elapsed()
        );
        let mut bed = bed(&format!("host-visitor-{world_index}"), seed, terrain);
        let mut roll = Roll(seed as u64);
        let mut day = 3.;
        let mut tries = 0;
        while visits.len() < runs && tries < A_WORLD * 4 {
            tries += 1;
            let index = visits.len();
            let (x, z) = (
                (roll.next() * 96. - 48.) as i32,
                (roll.next() * 96. - 48.) as i32,
            );
            let cave = index % 6 == 5;
            let Some((feet, kind)) = stand(&bed.terrain, x, z, cave) else {
                continue;
            };
            let yaw = (roll.next() * 360.) as f32;
            let upset = upsets[index % upsets.len()];
            // By day, a visit called each morning: the nights' own visits keep away.
            let start = day * 24_000. + 1_000. + (roll.next() * 3_000.).floor();
            day += 1.;
            let one = visit(&mut bed, feet, yaw, start, upset, kind);
            if one.found && kept_first.is_none() {
                kept_first = Some((index, seed, feet, yaw, start, upset, kind));
            }
            visits.push(one);
            if visits.len() % A_WORLD == 0 {
                break;
            }
        }
        healthy_mod(&mut bed.host, "better-night-sky");
        sounds.extend(bed.host.take_sounds().into_iter().map(|sound| sound.name));
        let root = bed.root.clone();
        drop(bed);
        cleanup(&root);
        world_index += 1;
    }

    // The same visit again, from the start: the same frames.
    let (first, seed, feet, yaw, start, upset, kind) = kept_first.expect("no visit came down");
    let mut again = bed("host-visitor-again", seed, land(seed, 8));
    let repeat = visit(&mut again, feet, yaw, start, upset, kind);
    assert!(
        repeat.frames == visits[first].frames,
        "the same visit drew otherwise the second time ({} and {} frames)",
        repeat.frames.len(),
        visits[first].frames.len()
    );
    let root = again.root.clone();
    drop(again);
    cleanup(&root);

    // What was found.
    let found = visits.iter().filter(|v| v.found).count();
    let mut kinds: HashMap<&str, (usize, usize)> = HashMap::new();
    for v in &visits {
        let entry = kinds.entry(v.kind).or_default();
        entry.0 += 1;
        entry.1 += usize::from(v.found);
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort();
    println!(
        "{runs} visits called; {found} came down, {} found no place",
        runs - found
    );
    for (kind, (called, came)) in &kinds {
        println!("  {kind}: {came} of {called} came down");
    }
    let mut active: Vec<Duration> = visits
        .iter()
        .flat_map(|v| v.active.iter().copied())
        .collect();
    let mut idle: Vec<Duration> = visits.iter().flat_map(|v| v.idle.iter().copied()).collect();
    let (a50, a99) = (percentile(&mut active, 0.5), percentile(&mut active, 0.99));
    let (i50, i99) = (percentile(&mut idle, 0.5), percentile(&mut idle, 0.99));
    println!(
        "a tick and a frame with a visit on: p50 {a50:?}, p99 {a99:?}; without: p50 {i50:?}, p99 {i99:?}"
    );
    println!(
        "the visit's own share: p50 {:?}, p99 {:?}",
        a50.saturating_sub(i50),
        a99.saturating_sub(i99)
    );
    let most = visits.iter().map(|v| v.most_vertices).max().unwrap_or(0);
    println!("at most {most} vertices in a frame");
    let faults: Vec<String> = visits
        .iter()
        .enumerate()
        .flat_map(|(i, v)| {
            v.faults
                .iter()
                .take(5)
                .map(move |f| format!("visit {i} ({}): {f}", v.kind))
        })
        .collect();
    assert!(
        faults.is_empty(),
        "{} faults:\n{}",
        faults.len(),
        faults
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(most <= MOST_VERTICES, "{most} vertices in a frame");
    // Every undisturbed visit that came down went through all four beats.
    for (i, v) in visits.iter().enumerate() {
        if v.found && i % upsets.len() == 0 {
            assert_eq!(
                v.beats,
                [Beat::Arrives, Beat::Beams, Beat::Takes, Beat::Leaves],
                "visit {i}"
            );
        }
    }
    assert!(
        found * 2 >= runs,
        "only {found} of {runs} visits found a place"
    );
    assert!(sounds.iter().any(|s| s == "mob.cowhurt"), "{sounds:?}");
}

/// A night with a visit due brings one of its own, near the player, with no one asking.
#[test]
fn a_visit_comes_on_its_own_night() {
    // A world with open ground near its middle, and a player standing there.
    let (seed, terrain, feet) = (1..)
        .map(|k| 7_000 + k * 7_919)
        .find_map(|seed| {
            let terrain = land(seed, 4);
            let feet = (-40..40)
                .flat_map(|x| (-40..40).map(move |z| (x, z)))
                .find_map(|(x, z)| {
                    stand(&terrain, x, z, false).filter(|(_, kind)| *kind == "open")
                })?
                .0;
            Some((seed, terrain, feet))
        })
        .unwrap();
    let mut bed = bed("host-visitor-night", seed, terrain);
    // The nights from the first on, at the hour each visit begins looking.
    let mut came = None;
    'nights: for night in 0..400 {
        let mut time = f64::from(night) * 24_000. + 0.6 * 24_000.;
        while time < (f64::from(night) + 0.86) * 24_000. + SEARCH {
            let seen = view(&bed, feet, 90., time);
            tick(&mut bed.host, &seen, vec!["visits".into()]);
            let words = said(&bed.host, "visits").unwrap();
            if words.len() >= 8 {
                came = Some((night, words));
                break 'nights;
            }
            time += if words[3] == "true" { 1. } else { 600. };
        }
    }
    let (night, words) = came.expect("no visit in 400 nights");
    println!("a visit on night {night}: {words:?}");
    healthy_mod(&mut bed.host, "better-night-sky");
    let root = bed.root.clone();
    drop(bed);
    cleanup(&root);
}
