//! Binary glTF (`.glb`) animation files, read into a [`Motion`]: a skeleton, its rest pose and
//! where each joint is at every tick. `retarget` then fits that to the player.
//!
//! This is an independent reader of the format's published layout (glTF 2.0), enough of it
//! for a skeleton and its animation:
//!
//! - The file is a 12 byte header (`glTF`, the version, the length) and chunks, each a length,
//!   a type and its bytes: one of JSON, which describes everything, and usually one of binary
//!   data, which the JSON's first buffer stands for. A buffer may instead be a `data:` URI.
//! - `nodes` are the scene's tree: each has a name, its children, and where it sits under its
//!   parent as a translation, a rotation (a quaternion, `x y z w`) and a scale, or as one
//!   matrix. Bones are nodes like any other, so every node is a joint here but the leaves that
//!   only hold a mesh or a camera. A bone named after the armature node above it
//!   (`upperarm_r_Body.ao` under `Body.ao`, as Sketchfab writes them) goes by its own name.
//! - `skins` list the nodes a mesh is bound to and, in `inverseBindMatrices`, the inverse of
//!   each one's place when it was bound: the rest pose, in the skin's own space, which the
//!   nodes above the skeleton carry into the world.
//! - `animations` are channels, each driving one node's translation, rotation or scale from a
//!   sampler: key times in seconds and their values, joined by straight lines, steps or cubic
//!   splines (whose keys carry a tangent either side of the value).
//! - Numbers live in `accessors`: a count of scalars, vectors or matrices of one component
//!   type, at an offset and stride into a `bufferView`, itself a slice of a buffer.
//!
//! A file with several animations gives its first that moves a joint. glTF's world has Y up.

use super::retarget::{Joint, Motion};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use serde_json::Value;

const MAGIC: &[u8] = b"glTF";
const JSON_CHUNK: u32 = 0x4e4f_534a;
const BINARY_CHUNK: u32 = 0x004e_4942;
const MAX_FILE: usize = 256 * 1024 * 1024;
/// The most numbers one accessor may hold.
const MAX_NUMBERS: usize = 16 * 1024 * 1024;
const MAX_JOINTS: usize = 4096;
/// The longest motion read, in seconds: a clip is no longer than this either.
const MAX_SECONDS: f64 = 120.;

/// Whether `bytes` begin as a binary glTF file does.
pub fn is_glb(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// A JSON number as an index or a size.
fn index(value: &Value) -> Option<usize> {
    value.as_u64().and_then(|value| usize::try_from(value).ok())
}

/// A JSON list of exactly `N` finite numbers.
fn numbers<const N: usize>(value: &Value) -> Option<[f64; N]> {
    let list = value.as_array().filter(|list| list.len() == N)?;
    let mut out = [0.; N];
    for (slot, number) in out.iter_mut().zip(list) {
        *slot = number.as_f64().filter(|number| number.is_finite())?;
    }
    Some(out)
}

/// The file's JSON and its binary chunk.
fn chunks(bytes: &[u8]) -> Result<(Value, Option<&[u8]>)> {
    let word = |at: usize| -> Result<u32> {
        at.checked_add(4)
            .and_then(|end| bytes.get(at..end))
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
            .context("the file ends early")
    };
    let version = word(4)?;
    ensure!(
        version == 2,
        "glTF version {version} is not supported (this client reads 2)"
    );
    let length = word(8)? as usize;
    ensure!(length <= bytes.len(), "the file ends early");
    let (mut json, mut binary) = (None, None);
    let mut at = 12;
    while at < length {
        let size = word(at)? as usize;
        let kind = word(at + 4)?;
        let data = (at + 8)
            .checked_add(size)
            .filter(|end| *end <= length)
            .map(|end| &bytes[at + 8..end])
            .context("a chunk runs past the end of the file")?;
        match kind {
            JSON_CHUNK if json.is_none() => json = Some(data),
            BINARY_CHUNK if binary.is_none() => binary = Some(data),
            _ => {}
        }
        at += 8 + size;
    }
    let json = json.context("the file has no JSON chunk")?;
    let json = serde_json::from_slice(json).context("the file's JSON is not valid")?;
    Ok((json, binary))
}

/// The file's description with the bytes its buffers stand for.
struct Document<'a> {
    json: &'a Value,
    /// Each buffer's bytes, or why they could not be had.
    buffers: Vec<Result<std::borrow::Cow<'a, [u8]>, &'static str>>,
}
impl<'a> Document<'a> {
    fn new(json: &'a Value, binary: Option<&'a [u8]>) -> Self {
        let buffers = json["buffers"]
            .as_array()
            .map(|buffers| {
                buffers
                    .iter()
                    .enumerate()
                    .map(|(at, buffer)| match buffer["uri"].as_str() {
                        None if at == 0 => binary
                            .map(std::borrow::Cow::Borrowed)
                            .ok_or("the file has no binary chunk"),
                        None => Err("a buffer has no data"),
                        Some(uri) => uri
                            .strip_prefix("data:")
                            .and_then(|uri| uri.split_once(";base64,"))
                            .ok_or(
                                "the file keeps its data in another file: export it as a \
                                 single .glb",
                            )
                            .and_then(|(_, data)| {
                                base64::engine::general_purpose::STANDARD
                                    .decode(data)
                                    .map(std::borrow::Cow::Owned)
                                    .map_err(|_| "a buffer's data is not valid base64")
                            }),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { json, buffers }
    }

    /// An accessor's numbers, and how many make one element. Whole-number components marked
    /// `normalized` are read as the fractions they stand for.
    fn accessor(&self, at: &Value) -> Result<(Vec<f64>, usize)> {
        let accessor = index(at)
            .and_then(|at| self.json["accessors"].get(at))
            .context("an accessor is missing")?;
        ensure!(
            accessor["sparse"].is_null(),
            "sparse accessors are not supported"
        );
        let count = index(&accessor["count"]).context("an accessor has no count")?;
        let width = match accessor["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => bail!("an accessor is of a type animations do not use"),
        };
        let component = accessor["componentType"].as_u64().unwrap_or(0);
        let size = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => bail!("an accessor's component type {component} is not known"),
        };
        let total = count
            .checked_mul(width)
            .filter(|total| *total <= MAX_NUMBERS)
            .context("an accessor is too large")?;
        if accessor["bufferView"].is_null() {
            // No data is all zeros.
            return Ok((vec![0.; total], width));
        }
        let view = index(&accessor["bufferView"])
            .and_then(|at| self.json["bufferViews"].get(at))
            .context("a buffer view is missing")?;
        ensure!(
            view["extensions"]["EXT_meshopt_compression"].is_null(),
            "the file is compressed with meshopt: export it without compression"
        );
        let buffer = self
            .buffers
            .get(index(&view["buffer"]).unwrap_or(usize::MAX))
            .context("a buffer is missing")?
            .as_ref()
            .map_err(|reason| anyhow::anyhow!(*reason))?;
        let element = size * width;
        let stride = match &view["byteStride"] {
            Value::Null => element,
            stride => index(stride)
                .filter(|stride| *stride >= element)
                .context("a buffer view's stride is too small")?,
        };
        let view_start = index(&view["byteOffset"]).unwrap_or(0);
        let view_end = index(&view["byteLength"])
            .and_then(|length| view_start.checked_add(length))
            .filter(|end| *end <= buffer.len())
            .context("a buffer view runs past its buffer")?;
        let start = view_start
            .checked_add(index(&accessor["byteOffset"]).unwrap_or(0))
            .context("an accessor runs past its buffer view")?;
        if count > 0 {
            stride
                .checked_mul(count - 1)
                .and_then(|span| span.checked_add(element))
                .and_then(|span| span.checked_add(start))
                .filter(|end| *end <= view_end)
                .context("an accessor runs past its buffer view")?;
        }
        let normalized = accessor["normalized"].as_bool().unwrap_or(false);
        let mut out = Vec::with_capacity(total);
        for item in 0..count {
            for part in 0..width {
                let at = start + item * stride + part * size;
                let bytes = &buffer[at..at + size];
                out.push(match component {
                    5120 => {
                        let value = f64::from(bytes[0] as i8);
                        if normalized {
                            (value / 127.).max(-1.)
                        } else {
                            value
                        }
                    }
                    5121 => f64::from(bytes[0]) / if normalized { 255. } else { 1. },
                    5122 => {
                        let value = f64::from(i16::from_le_bytes([bytes[0], bytes[1]]));
                        if normalized {
                            (value / 32767.).max(-1.)
                        } else {
                            value
                        }
                    }
                    5123 => {
                        f64::from(u16::from_le_bytes([bytes[0], bytes[1]]))
                            / if normalized { 65535. } else { 1. }
                    }
                    5125 => f64::from(u32::from_le_bytes(bytes.try_into().unwrap())),
                    _ => f64::from(f32::from_le_bytes(bytes.try_into().unwrap())),
                });
            }
        }
        Ok((out, width))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Join {
    Linear,
    Step,
    /// Each key is a tangent in, the value, and a tangent out.
    Cubic,
}

/// One animated property: its key times in seconds and their values, `width` numbers each.
struct Sampler {
    times: Vec<f64>,
    values: Vec<f64>,
    width: usize,
    join: Join,
}
impl Sampler {
    /// The `part` of key `key`: for a cubic key 0, 1 and 2 are its tangent in, its value and
    /// its tangent out; other keys have only part 0.
    fn key(&self, key: usize, part: usize) -> [f64; 4] {
        let parts = if self.join == Join::Cubic { 3 } else { 1 };
        let from = (key * parts + part) * self.width;
        std::array::from_fn(|i| {
            if i < self.width {
                self.values[from + i]
            } else {
                0.
            }
        })
    }

    /// The value at `time`, held at the first and last keys outside them. A `turn` is a
    /// quaternion: it goes the short way round, and comes back of unit length.
    fn at(&self, time: f64, turn: bool) -> [f64; 4] {
        let own = usize::from(self.join == Join::Cubic);
        let unit = |value: [f64; 4]| {
            if turn {
                quaternion(value).to_array()
            } else {
                value
            }
        };
        let next = self.times.partition_point(|key| *key <= time);
        if next == 0 {
            return unit(self.key(0, own));
        }
        if next == self.times.len() {
            return unit(self.key(next - 1, own));
        }
        let (a, b) = (next - 1, next);
        let span = self.times[b] - self.times[a];
        let t = ((time - self.times[a]) / span.max(f64::EPSILON)).clamp(0., 1.);
        match self.join {
            Join::Step => unit(self.key(a, own)),
            Join::Linear if turn => quaternion(self.key(a, 0))
                .slerp(quaternion(self.key(b, 0)), t)
                .to_array(),
            Join::Linear => {
                let (from, to) = (self.key(a, 0), self.key(b, 0));
                std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
            }
            Join::Cubic => {
                let (from, out) = (self.key(a, 1), self.key(a, 2));
                let (into, to) = (self.key(b, 0), self.key(b, 1));
                let (t2, t3) = (t * t, t * t * t);
                unit(std::array::from_fn(|i| {
                    (2. * t3 - 3. * t2 + 1.) * from[i]
                        + (t3 - 2. * t2 + t) * span * out[i]
                        + (-2. * t3 + 3. * t2) * to[i]
                        + (t3 - t2) * span * into[i]
                }))
            }
        }
    }
}

/// `x y z w` as a turn; one of no length is no turn.
fn quaternion([x, y, z, w]: [f64; 4]) -> DQuat {
    let turn = DQuat::from_xyzw(x, y, z, w);
    if turn.length_squared() > 1e-12 {
        turn.normalize()
    } else {
        DQuat::IDENTITY
    }
}

struct Node<'a> {
    name: &'a str,
    parent: Option<usize>,
    translation: DVec3,
    rotation: DQuat,
    scale: DVec3,
    /// Its transform given whole, for a node nothing animates.
    matrix: Option<DMat4>,
    /// The samplers of its translation, rotation and scale.
    channels: [Option<usize>; 3],
    /// A leaf that only holds a mesh or a camera: no part of a skeleton.
    skipped: bool,
}
impl Node<'_> {
    /// The node's own transform at `time`, or at rest with no samplers to move it.
    fn local(&self, samplers: Option<&[Sampler]>, time: f64) -> DMat4 {
        let sampled = |channel: usize| {
            samplers
                .zip(self.channels[channel])
                .map(|(samplers, sampler)| samplers[sampler].at(time, channel == 1))
        };
        if let Some(matrix) = self.matrix
            && (samplers.is_none() || self.channels.iter().all(Option::is_none))
        {
            return matrix;
        }
        let vector = |channel: usize, rest: DVec3| {
            sampled(channel).map_or(rest, |[x, y, z, _]| DVec3::new(x, y, z))
        };
        DMat4::from_scale_rotation_translation(
            vector(2, self.scale),
            sampled(1).map_or(self.rotation, quaternion),
            vector(0, self.translation),
        )
    }
}

/// Reads a binary glTF file's skeleton and animation, sampled `per_second` times a second.
pub fn read(bytes: &[u8], per_second: f32) -> Result<Motion> {
    ensure!(is_glb(bytes), "not a binary glTF file");
    ensure!(bytes.len() <= MAX_FILE, "the file is too large");
    let (json, binary) = chunks(bytes)?;
    if let Some(required) = json["extensionsRequired"].as_array() {
        ensure!(
            !required
                .iter()
                .any(|name| name.as_str() == Some("EXT_meshopt_compression")),
            "the file is compressed with meshopt: export it without compression"
        );
    }
    let document = Document::new(&json, binary);

    let listed = json["nodes"]
        .as_array()
        .filter(|nodes| !nodes.is_empty())
        .context("the file has no skeleton")?;
    ensure!(
        listed.len() <= MAX_JOINTS,
        "the skeleton has too many joints"
    );
    let mut nodes: Vec<Node<'_>> = listed
        .iter()
        .map(|node| {
            let matrix = numbers::<16>(&node["matrix"]).map(|m| DMat4::from_cols_array(&m));
            // A matrix is also taken apart, for an animation that moves the node after all.
            let parts = matrix
                .map(|matrix| matrix.to_scale_rotation_translation())
                .filter(|(scale, turn, at)| {
                    scale.is_finite() && turn.is_finite() && at.is_finite()
                });
            let has_children = node["children"]
                .as_array()
                .is_some_and(|children| !children.is_empty());
            Node {
                name: node["name"].as_str().unwrap_or(""),
                parent: None,
                translation: numbers::<3>(&node["translation"])
                    .map(DVec3::from_array)
                    .or(parts.map(|parts| parts.2))
                    .unwrap_or(DVec3::ZERO),
                rotation: numbers::<4>(&node["rotation"])
                    .map(quaternion)
                    .or(parts.map(|parts| parts.1.normalize()))
                    .unwrap_or(DQuat::IDENTITY),
                scale: numbers::<3>(&node["scale"])
                    .map(DVec3::from_array)
                    .or(parts.map(|parts| parts.0))
                    .unwrap_or(DVec3::ONE),
                matrix,
                channels: [None; 3],
                skipped: !has_children && (!node["mesh"].is_null() || !node["camera"].is_null()),
            }
        })
        .collect();
    for (parent, node) in listed.iter().enumerate() {
        for child in node["children"].as_array().into_iter().flatten() {
            let child = index(child)
                .filter(|child| *child < nodes.len())
                .context("a node's child is missing")?;
            ensure!(
                nodes[child].parent.is_none() && child != parent,
                "a node has two parents"
            );
            nodes[child].parent = Some(parent);
        }
    }
    // Some exporters (Sketchfab's) write a bone as its own name, an underscore and the name
    // of the armature node it hangs under: `upperarm_r_Body.ao` under `Body.ao`. The bone's
    // own name is what a rig is known by.
    for at in 0..nodes.len() {
        let mut above = nodes[at].parent;
        // No further up than there are nodes, whatever loops the file's tree has.
        for _ in 0..nodes.len() {
            let Some(parent) = above else {
                break;
            };
            let owner = nodes[parent].name;
            if let Some(own) = nodes[at]
                .name
                .strip_suffix(owner)
                .and_then(|name| name.strip_suffix('_'))
                .filter(|name| !owner.is_empty() && !name.is_empty())
            {
                nodes[at].name = own;
                break;
            }
            above = nodes[parent].parent;
        }
    }

    // The rest pose: each skin's inverse bind matrices, turned back round. That is where a
    // joint was in the skin's own space, so each is kept with which skin it is of.
    let mut bind: Vec<Option<(usize, DMat4)>> = vec![None; nodes.len()];
    for (of, skin) in json["skins"].as_array().into_iter().flatten().enumerate() {
        let Some(joints) = skin["joints"].as_array() else {
            continue;
        };
        for joint in joints {
            // A bone is a joint however little hangs from it.
            if let Some(node) = index(joint).and_then(|joint| nodes.get_mut(joint)) {
                node.skipped = false;
            }
        }
        if skin["inverseBindMatrices"].is_null() {
            continue;
        }
        let (values, width) = document.accessor(&skin["inverseBindMatrices"])?;
        if width != 16 {
            continue;
        }
        for (joint, matrix) in joints.iter().zip(values.chunks_exact(16)) {
            let matrix = DMat4::from_cols_array(matrix.try_into().unwrap());
            if let Some(joint) = index(joint).filter(|joint| *joint < nodes.len())
                && bind[joint].is_none()
                && matrix.is_finite()
                && matrix.determinant().abs() > 1e-12
            {
                bind[joint] = Some((of, matrix.inverse()));
            }
        }
    }

    // The first animation that moves a joint.
    let mut samplers: Vec<Sampler> = Vec::new();
    for animation in json["animations"].as_array().into_iter().flatten() {
        for channel in animation["channels"].as_array().into_iter().flatten() {
            let target = &channel["target"];
            let (path, width) = match target["path"].as_str() {
                Some("translation") => (0, 3),
                Some("rotation") => (1, 4),
                Some("scale") => (2, 3),
                _ => continue,
            };
            let Some(node) = index(&target["node"]).filter(|node| *node < nodes.len()) else {
                continue;
            };
            let Some(sampler) =
                index(&channel["sampler"]).and_then(|at| animation["samplers"].get(at))
            else {
                continue;
            };
            let join = match sampler["interpolation"].as_str() {
                None | Some("LINEAR") => Join::Linear,
                Some("STEP") => Join::Step,
                Some("CUBICSPLINE") => Join::Cubic,
                Some(_) => continue,
            };
            let (times, time_width) = document.accessor(&sampler["input"])?;
            let (values, value_width) = document.accessor(&sampler["output"])?;
            let parts = if join == Join::Cubic { 3 } else { 1 };
            if times.is_empty()
                || time_width != 1
                || value_width != width
                || values.len() != times.len() * width * parts
                || !times.iter().chain(&values).all(|value| value.is_finite())
                || !times.windows(2).all(|pair| pair[0] <= pair[1])
                || nodes[node].channels[path].is_some()
            {
                continue;
            }
            nodes[node].channels[path] = Some(samplers.len());
            samplers.push(Sampler {
                times,
                values,
                width,
                join,
            });
        }
        if !samplers.is_empty() {
            break;
        }
    }
    ensure!(!samplers.is_empty(), "the file has no animation");

    // Parents before children, so each joint's place follows from its parent's.
    let joints = nodes.iter().filter(|node| !node.skipped).count();
    let mut order: Vec<usize> = Vec::with_capacity(joints);
    let mut placed = vec![false; nodes.len()];
    while order.len() < joints {
        let before = order.len();
        for at in 0..nodes.len() {
            if !placed[at]
                && !nodes[at].skipped
                && nodes[at].parent.is_none_or(|parent| placed[parent])
            {
                placed[at] = true;
                order.push(at);
            }
        }
        ensure!(
            order.len() > before,
            "the skeleton's joints are their own ancestors"
        );
    }
    let slot: Vec<usize> = {
        let mut slot = vec![0; nodes.len()];
        for (at, &node) in order.iter().enumerate() {
            slot[node] = at;
        }
        slot
    };

    let (mut start, mut end) = (f64::MAX, f64::MIN);
    for sampler in &samplers {
        start = start.min(sampler.times[0]);
        end = end.max(*sampler.times.last().unwrap());
    }
    ensure!(
        end - start <= MAX_SECONDS,
        "the animation is longer than two minutes"
    );
    let per_second = f64::from(per_second);
    let frames = ((end - start) * per_second).round() as usize + 1;

    let pose = |samplers: Option<&[Sampler]>, time: f64| -> Vec<DMat4> {
        let mut world: Vec<DMat4> = Vec::with_capacity(order.len());
        for &node in &order {
            let local = nodes[node].local(samplers, time);
            world.push(match nodes[node].parent {
                Some(parent) => world[slot[parent]] * local,
                None => local,
            });
        }
        world
    };
    // A skin's rest is in the skin's own space, which is seldom the world's: the nodes above
    // a skeleton turn it upright and bring it to the file's units (Sketchfab's stand a Z-up
    // model in centimetres under one such node). What carries that space into the world
    // shows at each joint, as where the joint's own values put it in the world against where
    // the skin says it was bound. Joints at rest all show the same. But a file's nodes may
    // hold a moment of the motion, and then each joint shows its own turn since rest too;
    // and a root joint no mesh is bound to may be bound any way round.
    //
    // So the skin's space is taken to be that of a node above its joints, or the world's
    // own: whichever most of the joints are nearest to showing. That is exact, where any one
    // joint's showing has its pose in it. Only if none of those is near does the skin go by
    // the joint the others agree with most.
    let own = pose(None, 0.);
    // A transform's turn, and the size it scales by.
    let turn_of = |matrix: &DMat4| {
        let turn = glam::DMat3::from_mat4(*matrix);
        let size = turn.determinant().abs().cbrt();
        (matrix.is_finite() && size > 1e-12).then(|| (turn * (1. / size), size))
    };
    // How far two turns are apart: 0 for the same, 2 for a quarter turn, 8 for a half.
    let apart = |a: &glam::DMat3, b: &glam::DMat3| {
        (0..3)
            .map(|axis| a.col(axis).distance_squared(b.col(axis)))
            .sum::<f64>()
    };
    let middle = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let skins = bind
        .iter()
        .flatten()
        .map(|(of, _)| of + 1)
        .max()
        .unwrap_or(0);
    let into_world: Vec<Option<DMat4>> = (0..skins)
        .map(|skin| {
            let bound: Vec<usize> = order
                .iter()
                .copied()
                .filter(|&node| bind[node].is_some_and(|(of, _)| of == skin))
                .collect();
            let shown: Vec<(DMat4, glam::DMat3, f64)> = bound
                .iter()
                .filter_map(|&node| {
                    let carries = own[slot[node]] * bind[node]?.1.inverse();
                    let (turn, size) = turn_of(&carries)?;
                    Some((carries, turn, size))
                })
                .collect();
            if shown.is_empty() {
                return None;
            }
            let size = middle(shown.iter().map(|shown| shown.2).collect());
            // The nodes above the skin's joints that are not joints of it themselves.
            let mut above = vec![false; nodes.len()];
            for &node in &bound {
                let mut up = nodes[node].parent;
                while let Some(parent) = up {
                    if above[parent] {
                        break;
                    }
                    above[parent] = bind[parent].is_none();
                    up = nodes[parent].parent;
                }
            }
            let spaces = std::iter::once(DMat4::IDENTITY).chain(
                order
                    .iter()
                    .filter(|&&node| above[node])
                    .map(|&node| own[slot[node]]),
            );
            let nearest = spaces
                .filter_map(|space| {
                    let (turn, scale) = turn_of(&space)?;
                    // Of the skin's units, and as far from the joints as the middle one is.
                    (0.9..=1.1).contains(&(size / scale)).then(|| {
                        let off =
                            middle(shown.iter().map(|shown| apart(&turn, &shown.1)).collect());
                        (off, space)
                    })
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            // Within some forty degrees of most joints: a pose's worth, not another space.
            if let Some((off, space)) = nearest
                && off < 1.
            {
                return Some(space);
            }
            shown
                .iter()
                .map(|(carries, turn, _)| {
                    let off: f64 = shown.iter().map(|other| apart(turn, &other.1)).sum();
                    (off, carries)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, carries)| *carries)
        })
        .collect();
    // Where the skin does not say, a joint rests as its own values place it under its
    // parent's rest.
    let rest: Vec<DMat4> = {
        let mut rest: Vec<DMat4> = Vec::with_capacity(order.len());
        for &node in &order {
            let local = nodes[node].local(None, 0.);
            let follows = match nodes[node].parent {
                Some(parent) => rest[slot[parent]] * local,
                None => local,
            };
            let bound = bind[node]
                .and_then(|(of, bound)| Some(into_world[of]? * bound))
                .filter(DMat4::is_finite);
            rest.push(bound.unwrap_or(follows));
        }
        rest
    };
    let single = |matrix: &DMat4| Mat4::from_cols_array(&matrix.to_cols_array().map(|v| v as f32));
    Ok(Motion {
        joints: order
            .iter()
            .map(|&node| Joint {
                name: nodes[node].name.to_owned(),
                parent: nodes[node].parent.map(|parent| slot[parent]),
            })
            .collect(),
        rest: rest.iter().map(single).collect(),
        frames: (0..frames)
            .map(|frame| {
                pose(Some(&samplers), start + frame as f64 / per_second)
                    .iter()
                    .map(single)
                    .collect()
            })
            .collect(),
        up: Vec3::Y,
    })
}

#[cfg(test)]
mod tests;
