//! The models an emote brings (`emote::model`), drawn on the player: each rides one of the
//! player's sockets, in the pose it was made in over a player at rest.

use super::*;
use crate::emote::{
    BonePose, Target,
    model::{Cube, CubeUv, SOCKETS, Socket, layers},
};

fn at(point: impl Into<Vec3>) -> Mat4 {
    Mat4::from_translation(point.into())
}

/// ModelRenderer's turn, in Java's axes: about X, then Y, then Z.
fn turn([x, y, z]: [f32; 3]) -> Mat4 {
    Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, z, y, x))
}

/// Where each of the player's parts has gone: for every socket, the move that takes a point of
/// the player at rest (Java model coordinates) to where the pose puts it, the root's own move
/// apart (`Builder::java_frame` has that).
pub(super) fn sockets(pose: &BipedPose, slim: bool) -> [Mat4; SOCKETS] {
    let emote = &pose.emote;
    // What the waist bend does to all that rides above it, as the head and arms have it.
    let waist = emote
        .waist_matrix(pose.body_pivot())
        .map_or(Mat4::IDENTITY, |waist| {
            java_mirror() * waist * java_mirror()
        });
    // A box's lower half, folded about the joint in its middle.
    let fold = |joint: Vec3, bend: [f32; 3], forward: f32, scale: Vec3| {
        let joint = joint * scale;
        bend_turn(bend, forward).map_or(Mat4::IDENTITY, |turn| {
            at(joint) * Mat4::from_quat(turn) * at(-joint)
        })
    };
    let torso = at(pose.body_pivot()) * turn(pose.body);
    // The torso's upper half makes the waist's turn in the torso's own box.
    let waist_joint = Vec3::new(0., WAIST, 0.);
    let chest = torso
        * bend_turn(emote.waist, 1.).map_or(Mat4::IDENTITY, |turn| {
            at(waist_joint) * Mat4::from_quat(turn) * at(-waist_joint)
        });
    let head = waist
        * at(pose.head_pivot())
        * turn([pose.head[0], pose.head[1], emote.head_roll])
        * Mat4::from_scale(emote.head_scale.into());
    let mut out = [Mat4::IDENTITY; SOCKETS];
    out[Socket::Hips as usize] = torso;
    out[Socket::Chest as usize] = chest;
    out[Socket::Head as usize] = head;
    for (i, (upper, lower)) in [
        (Socket::RightArm, Socket::RightForearm),
        (Socket::LeftArm, Socket::LeftForearm),
    ]
    .into_iter()
    .enumerate()
    {
        let side = if i == 0 { -1. } else { 1. };
        let rest = Vec3::new(side * 5., 2., 0.);
        let scale = Vec3::from(emote.arm_scales[i]);
        // The elbow is in the middle of the arm's box, which a slim arm has a pixel narrower.
        let joint = Vec3::new(side * if slim { 0.5 } else { 1. }, 4., 0.);
        let arm = waist * at(pose.arm_pivots[i]) * turn(pose.arms[i]);
        out[upper as usize] = arm * Mat4::from_scale(scale) * at(-rest);
        out[lower as usize] =
            arm * fold(joint, emote.arm_bends[i], -1., scale) * Mat4::from_scale(scale) * at(-rest);
    }
    for (i, (upper, lower)) in [
        (Socket::RightLeg, Socket::RightShin),
        (Socket::LeftLeg, Socket::LeftShin),
    ]
    .into_iter()
    .enumerate()
    {
        let side = if i == 0 { -1. } else { 1. };
        let rest = Vec3::new(side * 2., 12., 0.);
        let scale = Vec3::from(emote.leg_scales[i]);
        let joint = Vec3::new(0., 6., 0.);
        let leg = at(pose.leg_pivots[i]) * turn(pose.legs[i]);
        out[upper as usize] = leg * Mat4::from_scale(scale) * at(-rest);
        out[lower as usize] =
            leg * fold(joint, emote.leg_bends[i], 1., scale) * Mat4::from_scale(scale) * at(-rest);
    }
    out
}

/// A model bone's own move: its keys' offset, turn (added to its turn at rest) and scale,
/// about its pivot.
fn local(pivot: [f32; 3], rest: [f32; 3], pose: &BonePose) -> Mat4 {
    let pivot = Vec3::from(pivot);
    let rot = pose.rot.unwrap_or_default();
    at(pivot + Vec3::from(pose.pos.unwrap_or_default()))
        * turn(std::array::from_fn(|axis| rest[axis] + rot[axis]))
        * Mat4::from_scale(pose.scale.unwrap_or([1.; 3]).into())
        * at(-pivot)
}

/// The player's bone a socket is part of, for the editor to select by.
fn socket_bone(socket: Socket) -> crate::emote::Bone {
    use crate::emote::Bone;
    match socket {
        Socket::Root => Bone::Root,
        Socket::Hips | Socket::Chest => Bone::Torso,
        Socket::Head => Bone::Head,
        Socket::RightArm | Socket::RightForearm => Bone::RightArm,
        Socket::LeftArm | Socket::LeftForearm => Bone::LeftArm,
        Socket::RightLeg | Socket::RightShin => Bone::RightLeg,
        Socket::LeftLeg | Socket::LeftShin => Bone::LeftLeg,
    }
}

/// Draws the models of the pose's emote. `slim` is whether the player's arms are.
pub(super) fn models(b: &mut Builder<'_>, pose: &BipedPose, slim: bool) {
    let emitting = b.emitters.is_some() && !pose.emote.emitters.is_empty();
    if pose.emote.models.is_empty() && !emitting {
        return;
    }
    let sockets = sockets(pose, slim);
    let frame = b.java_frame();
    // Where the emitters on the player's own bones have got to: the mouth's smoke, say.
    if let Some(emitters) = &mut b.emitters {
        use crate::emote::Bone;
        for (index, (on, at, velocity)) in pose.emote.emitters.iter().enumerate() {
            let Target::Bone(bone) = *on else {
                continue;
            };
            let part = match bone {
                Bone::Root => Mat4::IDENTITY,
                Bone::Head => sockets[Socket::Head as usize],
                Bone::Torso => sockets[Socket::Chest as usize],
                Bone::RightArm => sockets[Socket::RightArm as usize],
                Bone::LeftArm => sockets[Socket::LeftArm as usize],
                Bone::RightLeg => sockets[Socket::RightLeg as usize],
                Bone::LeftLeg => sockets[Socket::LeftLeg as usize],
            };
            let placed = frame * part;
            emitters.push((
                index,
                placed.transform_point3(Vec3::from(*at)),
                placed.transform_vector3(Vec3::from(*velocity)),
            ));
        }
    }
    for (model_index, posed) in pose.emote.models.iter().enumerate() {
        // Every texture layer is taken this frame: the model waits for one, placed but not
        // drawn.
        let layer = layers::layer(&posed.model.texture);
        let model = &posed.model;
        // The model as a whole turns and grows about its own middle.
        let whole = local(model.center, [0.; 3], &posed.pose.root);
        let mut placed: Vec<Mat4> = Vec::with_capacity(model.bones.len());
        for (bone_index, bone) in model.bones.iter().enumerate() {
            let keys = posed
                .pose
                .bones
                .get(bone_index)
                .copied()
                .unwrap_or_default();
            let (matrix, target) = match (bone.bound, bone.parent) {
                // One of the player's own bones: where the player has it.
                (Some(socket), _) => (sockets[socket as usize], Target::Bone(socket_bone(socket))),
                (None, Some(parent)) => (
                    placed[parent] * local(bone.pivot, bone.rotation, &keys),
                    Target::ModelBone(model_index, bone_index),
                ),
                (None, None) => (
                    sockets[bone.rides.unwrap_or(posed.socket) as usize]
                        * whole
                        * local(bone.pivot, bone.rotation, &keys),
                    Target::ModelBone(model_index, bone_index),
                ),
            };
            placed.push(matrix);
            let Some(layer) = layer else {
                continue;
            };
            let start = b.mesh.vertices.len();
            for cube in &bone.cubes {
                cube_faces(b, frame * matrix, cube, model.uv_size, layer);
            }
            b.pick(target, start);
        }
        // Where the model's emitters have got to, for the particles they give off.
        if let Some(emitters) = &mut b.emitters {
            for (index, (on, at, velocity)) in pose.emote.emitters.iter().enumerate() {
                let matrix = match *on {
                    Target::ModelBone(model, bone) if model == model_index => placed.get(bone),
                    // The model as a whole: its first loose bone carries the point.
                    Target::Model(model) if model == model_index => model_root(posed, &placed),
                    _ => None,
                };
                if let Some(matrix) = matrix {
                    let placed = frame * *matrix;
                    emitters.push((
                        index,
                        placed.transform_point3(Vec3::from(*at)),
                        placed.transform_vector3(Vec3::from(*velocity)),
                    ));
                }
            }
        }
    }
}

/// The move of the first of a model's bones that is its own and has no parent: what the model
/// as a whole goes by.
fn model_root<'a>(posed: &crate::emote::PosedModel, placed: &'a [Mat4]) -> Option<&'a Mat4> {
    let root = posed
        .model
        .bones
        .iter()
        .position(|bone| bone.bound.is_none() && bone.parent.is_none())?;
    placed.get(root)
}

/// ModelBox's corners and faces (+X, -X, -Y, +Y, -Z, +Z), as `model_box::cuboid` has them, for
/// a cube of any size with its texture counted in the model's own texels.
pub(super) fn cube_faces(
    b: &mut Builder<'_>,
    transform: Mat4,
    cube: &Cube,
    uv_size: [f32; 2],
    layer: u32,
) {
    each_face(transform, cube, uv_size, |corners, shade| {
        let base = b.mesh.vertices.len() as u32;
        for (position, uv) in corners {
            b.mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: position.to_array(),
                uv,
                tint: b.tint,
                shade,
                mode: 15.,
                tile: layer,
            });
        }
        b.mesh
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    });
}

/// A model as it was made, standing by itself: each face's corners with their places on the
/// texture, and its shade. In blocks, Y up, with the model's own origin at the foot.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rest_faces(
    model: &crate::emote::model::Model,
    mut each: impl FnMut([(Vec3, [f32; 2]); 4], f32),
) {
    // Java's model space, as RenderLiving takes it to the world: pixels, Y down from 24.
    let frame = Mat4::from_scale(Vec3::new(-1., -1., 1.) / 16.) * at([0., -24., 0.]);
    let mut placed: Vec<Mat4> = Vec::with_capacity(model.bones.len());
    for bone in &model.bones {
        let own = at(bone.pivot) * turn(bone.rotation) * at(-Vec3::from(bone.pivot));
        let matrix = bone.parent.map_or(frame, |parent| placed[parent]) * own;
        placed.push(matrix);
        for cube in &bone.cubes {
            each_face(matrix, cube, model.uv_size, &mut each);
        }
    }
}

/// How one bone of a model is held for a frame, in place of how it rests.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PartPose {
    /// Its turn, as ModelRenderer's rotateAngleX, Y and Z; the one it rests with if left out.
    pub rotation: Option<[f32; 3]>,
    /// Where its pivot is (rotationPointX, Y and Z); its own if left out. Its cubes go with it.
    pub pivot: Option<[f32; 3]>,
    /// How large it is about its pivot, each way.
    pub scale: [f32; 3],
    pub hidden: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for PartPose {
    fn default() -> Self {
        Self {
            rotation: None,
            pivot: None,
            scale: [1.; 3],
            hidden: false,
        }
    }
}

/// A model held as `pose` says, bone by bone: `rest_faces` for a model that moves. A hidden
/// bone hides those that hang from it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn posed_faces(
    model: &crate::emote::model::Model,
    pose: impl Fn(usize, &crate::emote::model::ModelBone) -> PartPose,
    mut each: impl FnMut([(Vec3, [f32; 2]); 4], f32),
) {
    let frame = Mat4::from_scale(Vec3::new(-1., -1., 1.) / 16.) * at([0., -24., 0.]);
    let mut placed: Vec<Option<Mat4>> = Vec::with_capacity(model.bones.len());
    for (number, bone) in model.bones.iter().enumerate() {
        let held = pose(number, bone);
        let parent = match bone.parent {
            Some(parent) => placed[parent],
            None => Some(frame),
        };
        let Some(parent) = parent.filter(|_| !held.hidden) else {
            placed.push(None);
            continue;
        };
        let own = at(held.pivot.unwrap_or(bone.pivot))
            * turn(held.rotation.unwrap_or(bone.rotation))
            * Mat4::from_scale(Vec3::from(held.scale))
            * at(-Vec3::from(bone.pivot));
        let matrix = parent * own;
        placed.push(Some(matrix));
        for cube in &bone.cubes {
            each_face(matrix, cube, model.uv_size, &mut each);
        }
    }
}

/// A model with all that is the same however it is held worked out: one a mod draws many times
/// a frame, each time in another pose.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ReadyModel {
    bones: Vec<ReadyBone>,
    /// Where the bones are, for the pose being drawn.
    placed: std::cell::RefCell<Vec<Option<Mat4>>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct ReadyBone {
    name: String,
    parent: Option<usize>,
    pivot: [f32; 3],
    rotation: [f32; 3],
    cubes: Vec<ReadyCube>,
}

#[cfg(not(target_arch = "wasm32"))]
struct ReadyCube {
    /// Its own turn within the bone, if it has one.
    turned: Option<Mat4>,
    corners: [Vec3; 8],
    faces: Vec<CubeFace>,
}

/// A cube as it is held: its corners, and the faces of it, each which corners it has, their
/// places on the texture, and its shade.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type HeldCube<'a> = (
    [Vec3; 8],
    &'a mut dyn Iterator<Item = ([usize; 4], [[f32; 2]; 4], f32)>,
);

#[cfg(not(target_arch = "wasm32"))]
impl ReadyModel {
    pub fn new(model: &crate::emote::model::Model) -> Self {
        let cube = |cube: &Cube| ReadyCube {
            turned: (cube.rotation != [0.; 3])
                .then(|| at(cube.pivot) * turn(cube.rotation) * at(-Vec3::from(cube.pivot))),
            corners: cube_corners(cube),
            faces: (quads_of(cube, model.uv_size).into_iter().flatten()).collect(),
        };
        Self {
            bones: (model.bones.iter())
                .map(|bone| ReadyBone {
                    name: bone.name.clone(),
                    parent: bone.parent,
                    pivot: bone.pivot,
                    rotation: bone.rotation,
                    cubes: bone.cubes.iter().map(cube).collect(),
                })
                .collect(),
            placed: Default::default(),
        }
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    /// The number of the bone of this name.
    pub fn bone(&self, name: &[u8]) -> Option<usize> {
        (self.bones.iter()).position(|bone| bone.name.as_bytes() == name)
    }

    pub fn pivot(&self, bone: usize) -> [f32; 3] {
        self.bones[bone].pivot
    }

    /// `posed_faces`, cube by cube.
    pub fn held(&self, poses: &[PartPose], mut each: impl FnMut(HeldCube<'_>)) {
        let frame = Mat4::from_scale(Vec3::new(-1., -1., 1.) / 16.) * at([0., -24., 0.]);
        let mut placed = self.placed.borrow_mut();
        placed.clear();
        for (bone, held) in self.bones.iter().zip(poses) {
            let parent = match bone.parent {
                Some(parent) => placed[parent],
                None => Some(frame),
            };
            let Some(parent) = parent.filter(|_| !held.hidden) else {
                placed.push(None);
                continue;
            };
            let own = at(held.pivot.unwrap_or(bone.pivot))
                * turn(held.rotation.unwrap_or(bone.rotation))
                * Mat4::from_scale(Vec3::from(held.scale))
                * at(-Vec3::from(bone.pivot));
            let matrix = parent * own;
            placed.push(Some(matrix));
            for cube in &bone.cubes {
                let transform = cube.turned.map_or(matrix, |turned| matrix * turned);
                let corners = cube.corners.map(|at| transform.transform_point3(at));
                let mut faces = cube.faces.iter().filter_map(|(quad, uvs)| {
                    let shade = face_shade(quad.map(|corner| corners[corner]))?;
                    Some((*quad, *uvs, shade))
                });
                each((corners, &mut faces));
            }
        }
    }
}

/// The faces of one cube, each its corners with their places on the texture, and its shade.
fn each_face(
    transform: Mat4,
    cube: &Cube,
    uv_size: [f32; 2],
    mut each: impl FnMut([(Vec3, [f32; 2]); 4], f32),
) {
    let transform = if cube.rotation == [0.; 3] {
        transform
    } else {
        transform * at(cube.pivot) * turn(cube.rotation) * at(-Vec3::from(cube.pivot))
    };
    let corners = cube_corners(cube).map(|corner| transform.transform_point3(corner));
    for (quad, uvs) in quads_of(cube, uv_size).into_iter().flatten() {
        let quad = quad.map(|corner| corners[corner]);
        if let Some(shade) = face_shade(quad) {
            each(
                std::array::from_fn(|corner| (quad[corner], uvs[corner])),
                shade,
            );
        }
    }
}

/// The shade of a face with these corners; `None` for a flat cube's sides, or a bone's scaled
/// away to nothing.
fn face_shade(quad: [Vec3; 4]) -> Option<f32> {
    let normal = (quad[1] - quad[0]).cross(quad[2] - quad[0]);
    (normal.length_squared() >= 1e-12 && normal.is_finite())
        .then(|| crate::lighting::model_light(normal.normalize()))
}

/// The eight corners of a cube as its bone rests.
fn cube_corners(cube: &Cube) -> [Vec3; 8] {
    let (min, size) = (Vec3::from(cube.min), Vec3::from(cube.size));
    [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ]
    .map(|corner| {
        let mut corner = Vec3::from_array(corner);
        if cube.mirror {
            corner.x = 1. - corner.x;
        }
        min - Vec3::splat(cube.inflate) + corner * (size + Vec3::splat(cube.inflate * 2.))
    })
}

/// One face of a cube: which of its corners it has, and the place of each on the texture.
type CubeFace = ([usize; 4], [[f32; 2]; 4]);

/// The faces of a cube that have a place on the texture.
fn quads_of(cube: &Cube, uv_size: [f32; 2]) -> [Option<CubeFace>; 6] {
    const INDICES: [[usize; 4]; 6] = [
        [5, 1, 2, 6],
        [0, 4, 7, 3],
        [5, 4, 0, 1],
        [2, 3, 7, 6],
        [1, 0, 3, 2],
        [4, 5, 6, 7],
    ];
    // Box UV counts whole texels of each side, as ModelBox does. The underside is read from
    // its far row up, as Bedrock and Blockbench lay it out (and Java since 1.8, not Beta's
    // ModelBox): its front edge is the row nearest the front face, as the top's is.
    let [w, h, d] = cube.size.map(f32::floor);
    let rects: [Option<[f32; 4]>; 6] = match cube.uv {
        CubeUv::Box([u, v]) => [
            [u + d + w, v + d, d, h],
            [u, v + d, d, h],
            [u + d, v, w, d],
            [u + d + w, v + d, w, -d],
            [u + d, v + d, w, h],
            [u + d + w + d, v + d, w, h],
        ]
        .map(Some),
        CubeUv::Faces(faces) => faces,
    };
    // A quad's corners take its rectangle's right top, left top, left bottom, right bottom.
    const SPREAD: [[f32; 2]; 4] = [[1., 0.], [0., 0.], [0., 1.], [1., 1.]];
    // Kept a twentieth of a layer's texel inside the rectangle, so no neighbour bleeds in.
    let inset = 0.05 / emote_texture_side();
    std::array::from_fn(|face| {
        let [u, v, width, height] = rects[face]?;
        let mut quad = INDICES[face];
        let mut spread = SPREAD;
        if cube.mirror {
            quad.reverse();
            spread.reverse();
        }
        let along = |start: f32, extent: f32, share: f32, side: f32| {
            let edge = (start + extent * share) / side;
            let middle = (start + extent * 0.5) / side;
            edge + (middle - edge).signum() * inset * f32::from(extent != 0.)
        };
        let uvs = spread.map(|[s, t]| {
            [
                along(u, width, s, uv_size[0]),
                along(v, height, t, uv_size[1]),
            ]
        });
        Some((quad, uvs))
    })
}

fn emote_texture_side() -> f32 {
    crate::emote::model::TEXTURE_SIDE as f32
}
