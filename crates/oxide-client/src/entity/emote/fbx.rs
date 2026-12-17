//! Binary FBX animation files, read into a [`Motion`]: a skeleton, its rest pose and where
//! each joint is at every tick. `retarget` then fits that to the player.
//!
//! This is an independent reader of the format's published layout, enough of it for a
//! skeleton and its animation curves:
//!
//! - The file is a tree of nodes after a 27 byte header; each node has a name, typed
//!   properties (numbers, strings, arrays that may be zlib-compressed) and child nodes. Files
//!   of version 7500 and later count node sizes in 64 bits.
//! - `Objects` holds the `Model`s (bones, with their resting translation, rotation, scale,
//!   pre- and post-rotation and rotation order under `Properties70`), the skin's `Cluster`s
//!   (whose `TransformLink` is a bone's place in the world when the mesh was bound to it: the
//!   rest pose), and the `AnimationCurve`s (key times in 1/46186158000 s, and values).
//! - `Connections` ties them: a model to its parent, a cluster to its bone, a curve to one axis
//!   (`d|X`) of a curve node, a curve node to a model's `Lcl Translation`, `Lcl Rotation` or
//!   `Lcl Scaling`.
//!
//! A bone's own transform is `T * Roff * Rp * Rpre * R * Rpost^-1 * Rp^-1 * S`; scale pivots,
//! which skeletons do not use, are left out, and curves are read as straight lines between
//! their keys, which is what baked motion is.

use super::retarget::{Joint, Motion};
use anyhow::{Context, Result, bail, ensure};
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use std::collections::HashMap;

const MAGIC: &[u8] = b"Kaydara FBX Binary  \0";
/// FBX's clock: this many ticks to the second.
const TIME: f64 = 46_186_158_000.;
const MAX_FILE: usize = 256 * 1024 * 1024;
const MAX_ARRAY: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_JOINTS: usize = 4096;
/// The longest motion read, in seconds: a clip is no longer than this either.
const MAX_SECONDS: f64 = 120.;

/// Whether `bytes` begin as a binary FBX file does.
pub fn is_fbx(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Whether `bytes` are FBX's text form, which this client does not read.
pub fn is_text_fbx(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    std::str::from_utf8(head).is_ok_and(|text| text.contains("FBXHeaderExtension"))
}

#[derive(Clone, Copy)]
enum Property<'a> {
    Integer(i64),
    Number(f64),
    Text(&'a [u8]),
    /// An array, still as the file has it: its element type, count, whether it is deflated,
    /// and its bytes.
    Array(u8, usize, bool, &'a [u8]),
    Raw,
}
impl<'a> Property<'a> {
    fn integer(&self) -> Option<i64> {
        match *self {
            Self::Integer(value) => Some(value),
            Self::Number(value) => Some(value as i64),
            _ => None,
        }
    }

    fn number(&self) -> Option<f64> {
        match *self {
            Self::Integer(value) => Some(value as f64),
            Self::Number(value) => Some(value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&'a str> {
        match *self {
            Self::Text(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    /// The array's values as numbers, inflated if need be.
    fn numbers(&self) -> Result<Vec<f64>> {
        let Self::Array(kind, count, deflated, bytes) = *self else {
            bail!("an array was expected");
        };
        let width = match kind {
            b'f' | b'i' => 4,
            b'd' | b'l' => 8,
            b'b' => 1,
            other => bail!("unknown array type {other}"),
        };
        let wanted = count
            .checked_mul(width)
            .filter(|bytes| *bytes <= MAX_ARRAY)
            .context("an array is too large")?;
        let inflated;
        let bytes = if deflated {
            use std::io::Read;
            let mut out = Vec::with_capacity(wanted);
            flate2::read::ZlibDecoder::new(bytes)
                .take(wanted as u64 + 1)
                .read_to_end(&mut out)
                .context("an array does not inflate")?;
            inflated = out;
            &inflated[..]
        } else {
            bytes
        };
        ensure!(bytes.len() == wanted, "an array is not as long as it says");
        Ok(bytes
            .chunks_exact(width)
            .map(|chunk| match kind {
                b'f' => f64::from(f32::from_le_bytes(chunk.try_into().unwrap())),
                b'd' => f64::from_le_bytes(chunk.try_into().unwrap()),
                b'i' => f64::from(i32::from_le_bytes(chunk.try_into().unwrap())),
                b'l' => i64::from_le_bytes(chunk.try_into().unwrap()) as f64,
                _ => f64::from(chunk[0]),
            })
            .collect())
    }
}

struct Node<'a> {
    name: &'a str,
    properties: Vec<Property<'a>>,
    children: Vec<Node<'a>>,
}
impl<'a> Node<'a> {
    fn child(&self, name: &str) -> Option<&Node<'a>> {
        self.children.iter().find(|child| child.name == name)
    }

    fn all<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Node<'a>> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// The object's id: the first property of everything under `Objects`.
    fn id(&self) -> Option<i64> {
        self.properties.first()?.integer()
    }

    /// The object's own name: FBX writes it before a zero byte and its class.
    fn object_name(&self) -> &'a str {
        let name = self
            .properties
            .get(1)
            .and_then(Property::text)
            .unwrap_or("");
        name.split('\0').next().unwrap_or("")
    }

    fn subtype(&self) -> &'a str {
        self.properties
            .get(2)
            .and_then(Property::text)
            .unwrap_or("")
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    wide: bool,
}
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .context("the file ends early")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?) as usize)
    }

    /// A node header's count: 32 bits before version 7500, 64 after.
    fn size(&mut self) -> Result<usize> {
        if self.wide {
            usize::try_from(u64::from_le_bytes(self.take(8)?.try_into()?))
                .context("a node is too large")
        } else {
            self.u32()
        }
    }

    fn property(&mut self) -> Result<Property<'a>> {
        let kind = self.take(1)?[0];
        Ok(match kind {
            b'Y' => Property::Integer(i64::from(i16::from_le_bytes(self.take(2)?.try_into()?))),
            b'C' => Property::Integer(i64::from(self.take(1)?[0])),
            b'I' => Property::Integer(i64::from(i32::from_le_bytes(self.take(4)?.try_into()?))),
            b'L' => Property::Integer(i64::from_le_bytes(self.take(8)?.try_into()?)),
            b'F' => Property::Number(f64::from(f32::from_le_bytes(self.take(4)?.try_into()?))),
            b'D' => Property::Number(f64::from_le_bytes(self.take(8)?.try_into()?)),
            b'f' | b'd' | b'l' | b'i' | b'b' => {
                let count = self.u32()?;
                let deflated = self.u32()? != 0;
                let length = self.u32()?;
                Property::Array(kind, count, deflated, self.take(length)?)
            }
            b'S' => {
                let length = self.u32()?;
                Property::Text(self.take(length)?)
            }
            b'R' => {
                let length = self.u32()?;
                self.take(length)?;
                Property::Raw
            }
            other => bail!("unknown property type {other}"),
        })
    }

    /// The node at the reader, or `None` at the empty record that ends a list of nodes.
    fn node(&mut self, depth: usize) -> Result<Option<Node<'a>>> {
        ensure!(depth <= MAX_DEPTH, "the file's nodes are nested too deep");
        let end = self.size()?;
        let properties = self.size()?;
        let _property_bytes = self.size()?;
        let name = self.take(1)?[0] as usize;
        if end == 0 {
            return Ok(None);
        }
        ensure!(
            end <= self.bytes.len() && end >= self.at,
            "a node runs past the file"
        );
        let name = std::str::from_utf8(self.take(name)?).context("a node's name is not text")?;
        ensure!(properties <= MAX_ARRAY, "a node has too many properties");
        let mut read = Vec::with_capacity(properties.min(64));
        for _ in 0..properties {
            read.push(self.property()?);
        }
        let mut children = Vec::new();
        while self.at < end {
            match self.node(depth + 1)? {
                Some(child) => children.push(child),
                None => break,
            }
        }
        self.at = end;
        Ok(Some(Node {
            name,
            properties: read,
            children,
        }))
    }
}

/// The values of a `Properties70` entry named `name`: what follows its name, type and flags.
fn property70<'b, 'a>(node: &'b Node<'a>, name: &str) -> Option<&'b [Property<'a>]> {
    node.child("Properties70")?
        .all("P")
        .find(|entry| entry.properties.first().and_then(Property::text) == Some(name))
        .and_then(|entry| entry.properties.get(4..))
}

fn vector(node: &Node<'_>, name: &str, default: DVec3) -> DVec3 {
    property70(node, name)
        .filter(|values| values.len() >= 3)
        .and_then(|values| {
            Some(DVec3::new(
                values[0].number()?,
                values[1].number()?,
                values[2].number()?,
            ))
        })
        .filter(|value| value.is_finite())
        .unwrap_or(default)
}

/// Euler angles in degrees as a turn, in FBX's rotation orders: 0 is XYZ, the X turn made
/// first.
fn euler(degrees: DVec3, order: i64) -> DQuat {
    let [x, y, z] = [
        DQuat::from_rotation_x(degrees.x.to_radians()),
        DQuat::from_rotation_y(degrees.y.to_radians()),
        DQuat::from_rotation_z(degrees.z.to_radians()),
    ];
    match order {
        1 => y * z * x,
        2 => x * z * y,
        3 => z * x * y,
        4 => y * x * z,
        5 => x * y * z,
        _ => z * y * x,
    }
}

/// One animated value: its key times in seconds and its values.
struct Curve {
    times: Vec<f64>,
    values: Vec<f64>,
}
impl Curve {
    fn at(&self, time: f64) -> f64 {
        let next = self.times.partition_point(|key| *key <= time);
        if next == 0 {
            return self.values[0];
        }
        if next == self.times.len() {
            return self.values[next - 1];
        }
        let (from, to) = (self.times[next - 1], self.times[next]);
        let share = (time - from) / (to - from).max(f64::EPSILON);
        self.values[next - 1] + (self.values[next] - self.values[next - 1]) * share
    }
}

struct Bone<'a> {
    id: i64,
    name: &'a str,
    parent: Option<usize>,
    translation: DVec3,
    rotation: DVec3,
    scaling: DVec3,
    pre: DQuat,
    post: DQuat,
    order: i64,
    offset: DVec3,
    pivot: DVec3,
    /// The curves of its translation, rotation and scaling, an axis apiece.
    curves: [[Option<usize>; 3]; 3],
}
impl Bone<'_> {
    /// The bone's own transform at `time`, or at rest with no curves to move it.
    fn local(&self, curves: Option<&[Curve]>, time: f64) -> DMat4 {
        let value = |channel: usize, rest: DVec3| {
            DVec3::from_array(std::array::from_fn(|axis| {
                match (curves, self.curves[channel][axis]) {
                    (Some(curves), Some(curve)) => curves[curve].at(time),
                    _ => rest[axis],
                }
            }))
        };
        let turn = self.pre * euler(value(1, self.rotation), self.order) * self.post.inverse();
        DMat4::from_translation(value(0, self.translation) + self.offset + self.pivot)
            * DMat4::from_quat(turn)
            * DMat4::from_translation(-self.pivot)
            * DMat4::from_scale(value(2, self.scaling))
    }
}

/// Reads a binary FBX file's skeleton and animation, sampled `per_second` times a second.
pub fn read(bytes: &[u8], per_second: f32) -> Result<Motion> {
    ensure!(is_fbx(bytes), "not a binary FBX file");
    ensure!(bytes.len() <= MAX_FILE, "the file is too large");
    ensure!(bytes.len() >= 27, "the file ends early");
    let version = u32::from_le_bytes(bytes[23..27].try_into()?);
    let mut reader = Reader {
        bytes,
        at: 27,
        wide: version >= 7500,
    };
    let mut top = Vec::new();
    while reader.at < bytes.len() {
        match reader.node(0)? {
            Some(node) => top.push(node),
            None => break,
        }
    }
    let find = |name: &str| top.iter().find(|node| node.name == name);
    let objects = find("Objects").context("the file has no objects")?;
    let connections = find("Connections").context("the file has no connections")?;

    // Which way is up: 0, 1 or 2 for X, Y or Z, and its sign.
    let up = find("GlobalSettings").map_or(Vec3::Y, |settings| {
        let setting = |name: &str, default: i64| {
            property70(settings, name)
                .and_then(|values| values.first()?.integer())
                .unwrap_or(default)
        };
        let mut up = Vec3::ZERO;
        up[setting("UpAxis", 1).clamp(0, 2) as usize] = if setting("UpAxisSign", 1) < 0 {
            -1.
        } else {
            1.
        };
        up
    });

    let mut bones: Vec<Bone<'_>> = Vec::new();
    for model in objects.all("Model") {
        let Some(id) = model.id() else {
            continue;
        };
        // Meshes, cameras and lights are no part of a skeleton.
        if !matches!(model.subtype(), "LimbNode" | "Root" | "Null") {
            continue;
        }
        ensure!(bones.len() < MAX_JOINTS, "the skeleton has too many joints");
        let order = property70(model, "RotationOrder")
            .and_then(|values| values.first()?.integer())
            .unwrap_or(0);
        bones.push(Bone {
            id,
            name: model.object_name(),
            parent: None,
            translation: vector(model, "Lcl Translation", DVec3::ZERO),
            rotation: vector(model, "Lcl Rotation", DVec3::ZERO),
            scaling: vector(model, "Lcl Scaling", DVec3::ONE),
            pre: euler(vector(model, "PreRotation", DVec3::ZERO), 0),
            post: euler(vector(model, "PostRotation", DVec3::ZERO), 0),
            order,
            offset: vector(model, "RotationOffset", DVec3::ZERO),
            pivot: vector(model, "RotationPivot", DVec3::ZERO),
            curves: [[None; 3]; 3],
        });
    }
    ensure!(!bones.is_empty(), "the file has no skeleton");
    let bone_of: HashMap<i64, usize> = bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.id, index))
        .collect();

    // The rest pose: each skin cluster's TransformLink is its bone's place when bound.
    let mut cluster_links: HashMap<i64, DMat4> = HashMap::new();
    for deformer in objects.all("Deformer") {
        if deformer.subtype() != "Cluster" {
            continue;
        }
        if let (Some(id), Some(link)) = (deformer.id(), deformer.child("TransformLink"))
            && let Some(values) = link.properties.first()
            && let Ok(values) = values.numbers()
            && values.len() == 16
            && values.iter().all(|value| value.is_finite())
        {
            cluster_links.insert(id, DMat4::from_cols_array(&values.try_into().unwrap()));
        }
    }

    let mut curves: Vec<Curve> = Vec::new();
    // Curves of which a key's time or value is no number, as a failed export leaves them.
    let (mut listed, mut broken) = (0, 0);
    let mut curve_of: HashMap<i64, usize> = HashMap::new();
    for curve in objects.all("AnimationCurve") {
        let (Some(id), Some(times), Some(values)) = (
            curve.id(),
            curve
                .child("KeyTime")
                .and_then(|node| node.properties.first()),
            curve
                .child("KeyValueFloat")
                .and_then(|node| node.properties.first()),
        ) else {
            continue;
        };
        let times: Vec<f64> = times
            .numbers()?
            .into_iter()
            .map(|time| time / TIME)
            .collect();
        let values = values.numbers()?;
        listed += 1;
        if !times.iter().chain(&values).all(|value| value.is_finite()) {
            broken += 1;
            continue;
        }
        if times.is_empty()
            || times.len() != values.len()
            || !times.windows(2).all(|pair| pair[0] <= pair[1])
        {
            continue;
        }
        curve_of.insert(id, curves.len());
        curves.push(Curve { times, values });
    }
    // What is left may still be a motion; if none of it moves, the motion was in the rest.
    ensure!(
        broken == 0
            || curves
                .iter()
                .any(|curve| curve.values.iter().any(|value| *value != curve.values[0])),
        "the animation was lost when the file was exported: {broken} of its {listed} curves \
         hold no numbers. If it was made in Blockbench, use Animation > Export Animations and \
         put that .json in the emotes folder instead"
    );
    let curve_nodes: std::collections::HashSet<i64> = objects
        .all("AnimationCurveNode")
        .filter_map(Node::id)
        .collect();

    // Connections: a child, then what it belongs to, then for "OP" the property it drives.
    let mut bind: Vec<Option<DMat4>> = vec![None; bones.len()];
    let mut node_curves: HashMap<i64, [Option<usize>; 3]> = HashMap::new();
    let mut node_targets: Vec<(i64, usize, usize)> = Vec::new();
    for connection in connections.all("C") {
        let properties = &connection.properties;
        let (Some(kind), Some(child), Some(parent)) = (
            properties.first().and_then(Property::text),
            properties.get(1).and_then(Property::integer),
            properties.get(2).and_then(Property::integer),
        ) else {
            continue;
        };
        let property = properties.get(3).and_then(Property::text).unwrap_or("");
        match kind {
            "OO" => {
                if let (Some(&child), Some(&parent)) = (bone_of.get(&child), bone_of.get(&parent)) {
                    bones[child].parent = Some(parent);
                } else if let (Some(&bone), Some(link)) =
                    (bone_of.get(&child), cluster_links.get(&parent))
                {
                    bind[bone] = Some(*link);
                }
            }
            "OP" => {
                if let (Some(&curve), true) = (curve_of.get(&child), curve_nodes.contains(&parent))
                {
                    let axis = match property {
                        "d|X" => 0,
                        "d|Y" => 1,
                        "d|Z" => 2,
                        _ => continue,
                    };
                    node_curves.entry(parent).or_default()[axis] = Some(curve);
                } else if let (true, Some(&bone)) =
                    (curve_nodes.contains(&child), bone_of.get(&parent))
                {
                    let channel = match property {
                        "Lcl Translation" => 0,
                        "Lcl Rotation" => 1,
                        "Lcl Scaling" => 2,
                        _ => continue,
                    };
                    node_targets.push((child, bone, channel));
                }
            }
            _ => {}
        }
    }
    for (node, bone, channel) in node_targets {
        if let Some(axes) = node_curves.get(&node) {
            for (axis, curve) in axes.iter().enumerate() {
                if curve.is_some() {
                    bones[bone].curves[channel][axis] = *curve;
                }
            }
        }
    }

    // Parents before children, so each joint's place follows from its parent's.
    let mut order: Vec<usize> = Vec::with_capacity(bones.len());
    let mut placed = vec![false; bones.len()];
    while order.len() < bones.len() {
        let before = order.len();
        for index in 0..bones.len() {
            if !placed[index] && bones[index].parent.is_none_or(|parent| placed[parent]) {
                placed[index] = true;
                order.push(index);
            }
        }
        ensure!(
            order.len() > before,
            "the skeleton's joints are their own ancestors"
        );
    }
    let slot: Vec<usize> = {
        let mut slot = vec![0; bones.len()];
        for (at, &bone) in order.iter().enumerate() {
            slot[bone] = at;
        }
        slot
    };

    let used = bones
        .iter()
        .flat_map(|bone| bone.curves.iter().flatten().flatten())
        .map(|&curve| &curves[curve]);
    let (mut start, mut end) = (f64::MAX, f64::MIN);
    for curve in used {
        start = start.min(curve.times[0]);
        end = end.max(*curve.times.last().unwrap());
    }
    ensure!(start <= end, "the file has no animation");
    ensure!(
        end - start <= MAX_SECONDS,
        "the animation is longer than two minutes"
    );
    let per_second = f64::from(per_second);
    let frames = ((end - start) * per_second).round() as usize + 1;

    let pose = |time: f64| -> Vec<DMat4> {
        let mut world: Vec<DMat4> = Vec::with_capacity(order.len());
        for &bone in &order {
            let local = bones[bone].local(Some(&curves), time);
            world.push(match bones[bone].parent {
                Some(parent) => world[slot[parent]] * local,
                None => local,
            });
        }
        world
    };
    // Where the skin does not say, a joint rests as its own resting values place it under
    // its parent's rest.
    let rest: Vec<DMat4> = {
        let mut rest: Vec<DMat4> = Vec::with_capacity(order.len());
        for &bone in &order {
            let local = bones[bone].local(None, 0.);
            let follows = match bones[bone].parent {
                Some(parent) => rest[slot[parent]] * local,
                None => local,
            };
            rest.push(bind[bone].unwrap_or(follows));
        }
        rest
    };
    let single = |matrix: &DMat4| Mat4::from_cols_array(&matrix.to_cols_array().map(|v| v as f32));
    Ok(Motion {
        joints: order
            .iter()
            .map(|&bone| Joint {
                name: bones[bone].name.to_owned(),
                parent: bones[bone].parent.map(|parent| slot[parent]),
            })
            .collect(),
        rest: rest.iter().map(single).collect(),
        frames: (0..frames)
            .map(|frame| {
                pose(start + frame as f64 / per_second)
                    .iter()
                    .map(single)
                    .collect()
            })
            .collect(),
        up,
    })
}

#[cfg(test)]
pub(crate) mod tests;
