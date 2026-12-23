//! Classic cuboid skins and baseline model poses. Fine animation, armor, special
//! render passes and the remaining object models are separate parity work.
use crate::{
    assets::Skin,
    entities::{Entities, Entity, Kind, ModelAngles, animation_cos, animation_sin},
    mesh::{Mesh, Vertex},
};
use glam::{Mat4, Quat, Vec3};
use web_time::Instant;

pub fn skin_rectangle(skin: Skin, rect: [u8; 4]) -> u32 {
    let [u, v, w, h] = rect;
    debug_assert!(
        u < 64
            && v < 64
            && w > 0
            && h > 0
            && u16::from(u) + u16::from(w) <= 64
            && u16::from(v) + u16::from(h) <= 64
    );
    // The layer's five low bits, and the rest of it above the rectangle.
    skin as u32 & 31
        | (skin as u32 >> 5) << 29
        | (u32::from(u) << 5)
        | (u32::from(v) << 11)
        | (u32::from(w) << 17)
        | (u32::from(h) << 23)
}

/// Whether a player-texture layer is drawn red when its owner is hurt: a skin (the even
/// layers; a cape is the odd one after it) or an emote's model, but not a cape.
fn skin_layer(layer: u32) -> bool {
    layer.is_multiple_of(2) || layer >= crate::emote::model::layers::FIRST
}

#[derive(Clone)]
struct Part {
    pivot: Vec3,
    min: Vec3,
    size: Vec3,
    uv: [u8; 2],
    rotation: Quat,
    inflation: f32,
    mirror: bool,
    /// A fold halfway down the box, about its middle.
    bend: Option<Bend>,
    /// An emote's scale of the box about its pivot.
    scale: Vec3,
    /// Rides on the torso's upper half: the head and the arms, which a waist bend carries.
    upper: bool,
}

/// An elbow, a knee or the waist: the turn one half of a box makes about its middle, in Java
/// box coordinates. A limb's lower half moves; at the waist the upper half does.
#[derive(Clone, Copy)]
struct Bend {
    turn: Quat,
    upper: bool,
}
impl Part {
    fn new(pivot: [f32; 3], min: [f32; 3], size: [f32; 3], uv: [u8; 2]) -> Self {
        Self {
            pivot: pivot.into(),
            min: min.into(),
            size: size.into(),
            uv,
            rotation: Quat::IDENTITY,
            inflation: 0.,
            mirror: false,
            bend: None,
            scale: Vec3::ONE,
            upper: false,
        }
    }
    fn rotate(mut self, x: f32, y: f32, z: f32) -> Self {
        self.rotation = Quat::from_euler(glam::EulerRot::ZYX, z, y, x);
        self
    }
    fn java(pivot: [f32; 3], min: [f32; 3], size: [f32; 3], uv: [u8; 2]) -> Self {
        Self::new(
            [pivot[0], 24. - pivot[1], pivot[2]],
            [min[0], -min[1] - size[1], min[2]],
            size,
            uv,
        )
    }
    fn java_rotate(self, x: f32, y: f32, z: f32) -> Self {
        self.rotate(-x, y, -z)
    }
    fn mirror(mut self) -> Self {
        self.mirror = true;
        self
    }
    fn inflate(mut self, value: f32) -> Self {
        self.inflation = value;
        self
    }
    /// Folds the lower half by an emote's `[angle, hinge turn, twist]`. `forward` is -1 for an
    /// arm, whose forearm folds toward the front, and 1 for a leg, whose shin folds back.
    fn bend(mut self, bend: [f32; 3], forward: f32) -> Self {
        self.bend = bend_turn(bend, forward).map(|turn| Bend { turn, upper: false });
        self
    }
    /// Folds the torso at the waist: its upper half leans and twists over the hips.
    fn waist(mut self, bend: [f32; 3]) -> Self {
        self.bend = bend_turn(bend, 1.).map(|turn| Bend { turn, upper: true });
        self
    }
    fn upper(mut self) -> Self {
        self.upper = true;
        self
    }
    fn scaled(mut self, scale: [f32; 3]) -> Self {
        self.scale = scale.into();
        self
    }
}

/// A limb's hinge: the X axis, turned about the limb's length.
fn hinge(turn: f32) -> Vec3 {
    Vec3::new(turn.cos(), 0., -turn.sin())
}

/// The turn an emote's `[angle, hinge turn, twist]` gives the half of a box it moves: the
/// twist about the box's length, then the fold about its hinge. `None` when it does neither.
fn bend_turn([angle, turn, twist]: [f32; 3], forward: f32) -> Option<Quat> {
    (angle != 0. || twist != 0.)
        .then(|| Quat::from_axis_angle(hinge(turn), angle * forward) * Quat::from_rotation_y(twist))
}

/// Where a bent box's corner goes. One half stays, the other turns about the joint, and the
/// ring between them goes half the way: half the twist, then onto the plane halfway through
/// the fold, widened so both halves keep their section (a mitre, held to 1.6 so a tight fold
/// does not grow a spike).
fn bend_point(p: Vec3, joint: Vec3, bend: Bend) -> Vec3 {
    let d = p - joint;
    let below = if bend.upper { -d.y } else { d.y };
    if below < -1e-3 {
        return p;
    }
    if below > 1e-3 {
        return joint + bend.turn * d;
    }
    // The turn as a twist about the box's length followed by a fold about a level hinge.
    let q = bend.turn;
    let twist = Quat::from_xyzw(0., q.y, 0., q.w);
    let twist = if twist.length_squared() > 1e-12 {
        twist.normalize()
    } else {
        Quat::IDENTITY
    };
    let (axis, angle) = (q * twist.inverse()).to_axis_angle();
    let d = Quat::IDENTITY.slerp(twist, 0.5) * d;
    let along = axis * d.dot(axis);
    let mitre = (1. / (angle * 0.5).cos().abs().max(1e-3)).min(1.6);
    joint + along + Quat::from_axis_angle(axis, angle * 0.5) * (d - along) * mitre
}

#[derive(Clone, Copy)]
enum Material {
    Skin(Skin),
    /// A skin drawn unlit, as opaque as the tint says.
    Glow(Skin),
    /// armor/power.png (64 by 32), its texture scrolled this far along both axes.
    Power(f32),
    SlimeShell,
    Player {
        layer: u32,
        modern: bool,
        slim: bool,
    },
    /// A texture layer beside the players' skins holding a sheet twice as wide as it is high
    /// (64 by 32), stretched to the square layer: a pet's.
    Wide(u32),
    /// A skin drawn from the whole of its layer, which a face's rectangle is `side` pixels
    /// across of: a dragon's sheet has 256, four times what `skin_rectangle` can name. The
    /// shader is given `tile` and `mode` as they are (`end`).
    Sheet { tile: u32, mode: f32, side: f32 },
    /// A sheet smaller than such a layer, as it is, with its corner at `origin` of the
    /// layer's pixels: a pet rabbit's, two furs to a layer one over the other (`pet::rabbit`),
    /// the enderman's over its eyes, which `glow` draws unlit, and a parrot's, four to a
    /// layer.
    Region {
        layer: u32,
        origin: [u8; 2],
        glow: bool,
    },
    /// A pet dragon's sheet, 256 pixels square, kept as layers beside the players' skins
    /// (`pet::dragon::Tiles`). A tile without a layer is not drawn. `unlit` is its eyes' glow.
    Tiles {
        layers: [Option<u32>; crate::pet::dragon::TILES * crate::pet::dragon::TILES],
        unlit: bool,
    },
    Color,
}
struct Builder<'a> {
    classic: bool,
    mesh: &'a mut Mesh,
    base: Vec3,
    rotation: Quat,
    scale: f32,
    stretch: Vec3,
    material: Material,
    tint: [f32; 3],
    angles: ModelAngles,
    /// An emote's move of the whole model, in model pixels with Y up from the feet.
    root: Option<Mat4>,
    /// An emote's waist bend, in the same space: the turn of everything above the waist.
    waist: Option<Mat4>,
    /// For the emote editor: which vertices belong to which bone, when it asks.
    picks: Option<Vec<Pick>>,
    /// Where the emote's emitters have got to, by their place in the clip, about the mesh's
    /// origin, and the way their particles set off (blocks a tick): kept when particles are
    /// to be given off from them.
    emitters: Option<Vec<(usize, Vec3, Vec3)>>,
}
impl Builder<'_> {
    /// Notes that the vertices added since `start` are `target`'s, when picks are kept.
    fn pick(&mut self, target: crate::emote::Target, start: usize) {
        let end = self.mesh.vertices.len();
        if let Some(picks) = &mut self.picks
            && end > start
        {
            picks.push(Pick {
                target,
                vertices: start..end,
            });
        }
    }

    /// Takes the whole-model and waist moves of a pose's emote, for the parts added after.
    fn rig(&mut self, pose: &BipedPose) {
        self.root = pose.emote.root_matrix();
        self.waist = pose.emote.waist_matrix(pose.body_pivot());
    }

    /// Where a point of `part`'s box is drawn: Java box coordinates, about its pivot, to the
    /// mesh's own.
    fn place(&self, part: &Part) -> impl Fn(Vec3) -> Vec3 + use<> {
        let (rotation, stretch, scale, root) = (self.rotation, self.stretch, self.scale, self.root);
        let waist = self.waist.filter(|_| part.upper);
        let (pivot, turn, grow) = (part.pivot, part.rotation, part.scale);
        move |p: Vec3| {
            let p = p * grow;
            let local = pivot + turn * Vec3::new(p.x, -p.y, p.z);
            let local = waist.map_or(local, |waist| waist.transform_point3(local));
            let local = root.map_or(local, |root| root.transform_point3(local));
            let local = crate::model_box::living_basis(Vec3::new(local.x, -local.y, local.z));
            rotation * (local * stretch) * scale
        }
    }

    /// Whether the root turns the model inside out, as ModelDragon's glScalef(-1, 1, 1) does
    /// for its right side: a face's corners then run the other way round.
    fn mirrored(&self) -> bool {
        self.root.is_some_and(|root| root.determinant() < 0.)
    }

    /// A flat sheet in `part`'s space, as a ModelBox with no height has two of: its corners in
    /// Java box coordinates in a TexturedQuad's order, drawn from `rect` of the texture.
    fn sheet(&mut self, part: &Part, corners: [[f32; 3]; 4], uv: [[f32; 2]; 4], rect: [u8; 4]) {
        let place = self.place(part);
        let mut face = crate::model_box::Face {
            corners: corners.map(|corner| place(corner.into())),
            uv,
            rect,
        };
        if self.mirrored() {
            face.corners.reverse();
            face.uv.reverse();
        }
        self.face(face);
    }

    fn add(&mut self, part: Part) {
        let java_min = Vec3::new(part.min.x, -part.min.y - part.size.y, part.min.z);
        let place = self.place(&part);
        let Some(bend) = part.bend else {
            let mirrored = self.mirrored();
            // Transform the eight shared corners before duplicating them for face UVs and
            // lighting.
            for mut face in crate::model_box::cuboid_transformed(
                java_min,
                part.size,
                part.uv,
                part.inflation,
                part.mirror,
                place,
            ) {
                if mirrored {
                    face.corners.reverse();
                    face.uv.reverse();
                }
                self.face(face);
            }
            return;
        };
        // A bent box: its four sides are cut at the joint, so each half keeps flat faces.
        // The fold works on the scaled box, so `place` must not scale it again.
        let joint = (java_min + part.size / 2.) * part.scale;
        let place = |p: Vec3| place(bend_point(p * part.scale, joint, bend) / part.scale);
        let faces =
            crate::model_box::cuboid(java_min, part.size, part.uv, part.inflation, part.mirror);
        for (index, face) in faces.into_iter().enumerate() {
            // Face order is +X, -X, -Y, +Y, -Z, +Z: the two ends stay whole.
            if matches!(index, 2 | 3) {
                self.face(crate::model_box::Face {
                    corners: face.corners.map(place),
                    ..face
                });
                continue;
            }
            // Corners 0 and 3, and 1 and 2, are above one another.
            let (c, uv) = (face.corners, face.uv);
            let middle = [(c[0] + c[3]) / 2., (c[1] + c[2]) / 2.];
            let middle_uv = [0, 1].map(|i: usize| {
                let other = uv[3 - i];
                [(uv[i][0] + other[0]) / 2., (uv[i][1] + other[1]) / 2.]
            });
            self.face(crate::model_box::Face {
                corners: [c[0], c[1], middle[1], middle[0]].map(place),
                uv: [uv[0], uv[1], middle_uv[1], middle_uv[0]],
                rect: face.rect,
            });
            self.face(crate::model_box::Face {
                corners: [middle[0], middle[1], c[2], c[3]].map(place),
                uv: [middle_uv[0], middle_uv[1], uv[2], uv[3]],
                rect: face.rect,
            });
        }
    }

    /// The frame equipment hangs in: Java model coordinates (Y down, 24 at the feet) to the
    /// world, as RenderLiving's basis and ModelRenderer.postRender have it.
    fn java_frame(&self) -> Mat4 {
        let frame = Mat4::from_translation(self.base)
            * Mat4::from_quat(self.rotation)
            * Mat4::from_scale(Vec3::new(-self.scale, -self.scale, self.scale))
            * Mat4::from_translation(Vec3::new(0., -24., 0.));
        match self.root {
            Some(root) => frame * java_mirror() * root * java_mirror(),
            None => frame,
        }
    }

    /// `java_frame` for what rides above the waist: the head's and the hand's items.
    fn java_upper_frame(&self) -> Mat4 {
        match self.waist {
            Some(waist) => self.java_frame() * java_mirror() * waist * java_mirror(),
            None => self.java_frame(),
        }
    }

    fn face(&mut self, face: crate::model_box::Face) {
        let (tile, mode) = match self.material {
            Material::Skin(skin) => (skin_rectangle(skin, face.rect), 3.),
            Material::Glow(skin) => (skin_rectangle(skin, face.rect), 48.),
            Material::Power(_) => (Skin::Power as u32, 45.),
            Material::SlimeShell => (skin_rectangle(Skin::Slime, face.rect), 35.),
            Material::Color => (0, 2.),
            Material::Sheet { tile, mode, .. } => (tile, mode),
            Material::Player { layer, .. } | Material::Wide(layer) => (layer, 15.),
            // Mode 15 is a model's texture lit, 44 the same unlit.
            Material::Region { layer, glow, .. } => (layer, if glow { 44. } else { 15. }),
            Material::Tiles { layers, unlit } => return self.tiles(face, layers, unlit),
        };
        let material = self.material;
        let uv = face.uv.map(|mut uv| {
            if matches!(material, Material::Player { .. }) {
                let [u, v, w, h] = face.rect.map(f32::from);
                uv = [(u + uv[0] * w) / 64., (v + uv[1] * h) / 64.];
            }
            if let Material::Wide(_) = material {
                let [u, v, w, h] = face.rect.map(f32::from);
                uv = [(u + uv[0] * w) / 64., (v + uv[1] * h) / 32.];
            }
            if let Material::Region { origin, .. } = material {
                let [u, v, w, h] = face.rect.map(f32::from);
                let [left, top] = origin.map(f32::from);
                uv = [(left + u + uv[0] * w) / 64., (top + v + uv[1] * h) / 64.];
            }
            if let Material::Sheet { side, .. } = material {
                let [u, v, w, h] = face.rect.map(f32::from);
                uv = [(u + uv[0] * w) / side, (v + uv[1] * h) / side];
            }
            if let Material::Power(scroll) = material {
                let [u, v, w, h] = face.rect.map(f32::from);
                uv = [
                    (u + uv[0] * w) / 64. + scroll,
                    (v + uv[1] * h) / 32. + scroll,
                ];
            }
            uv
        });
        self.quad(face.corners, uv, tile, mode);
    }

    /// A face of a sheet kept as tiles, each in a layer of its own: the face is cut along the
    /// tiles' edges and every piece is drawn from its tile's layer. Mode 15 is a model's
    /// texture lit, 44 the same unlit.
    fn tiles(
        &mut self,
        face: crate::model_box::Face,
        layers: [Option<u32>; crate::pet::dragon::TILES * crate::pet::dragon::TILES],
        unlit: bool,
    ) {
        use crate::pet::dragon::{SHEET, TILES};
        let [u, v, w, h] = face.rect.map(f32::from);
        if w == 0. || h == 0. {
            return;
        }
        // Where each corner is on the sheet. A box's face lies square on it, so of the first
        // corner's two neighbors one is along the sheet's width and the other along its height.
        let at = face.uv.map(|uv| [u + uv[0] * w, v + uv[1] * h]);
        let (across, down) = if at[1][0] != at[0][0] { (1, 3) } else { (3, 1) };
        let origin = face.corners[0];
        let step_u = (face.corners[across] - origin) / (at[across][0] - at[0][0]);
        let step_v = (face.corners[down] - origin) / (at[down][1] - at[0][1]);
        let point = |p: [f32; 2]| origin + step_u * (p[0] - at[0][0]) + step_v * (p[1] - at[0][1]);
        let side = SHEET as f32 / TILES as f32;
        let mode = if unlit { 44. } else { 15. };
        for (index, layer) in layers.into_iter().enumerate() {
            let Some(layer) = layer else {
                continue;
            };
            let left = (index % TILES) as f32 * side;
            let top = (index / TILES) as f32 * side;
            let (u0, u1) = (u.max(left), (u + w).min(left + side));
            let (v0, v1) = (v.max(top), (v + h).min(top + side));
            if u0 >= u1 || v0 >= v1 {
                continue;
            }
            let piece = at.map(|p| [p[0].clamp(u0, u1), p[1].clamp(v0, v1)]);
            self.quad(
                piece.map(point),
                piece.map(|p| [(p[0] - left) / side, (p[1] - top) / side]),
                layer,
                mode,
            );
        }
    }

    /// Four corners, in the mesh's own space about its base, drawn from `tile` in `mode`.
    fn quad(&mut self, local_positions: [Vec3; 4], uvs: [[f32; 2]; 4], tile: u32, mode: f32) {
        let normal = (local_positions[1] - local_positions[0])
            .cross(local_positions[2] - local_positions[0])
            .normalize();
        let shade = crate::lighting::model_light(normal);
        let base = self.mesh.vertices.len() as u32;
        for (local_position, uv) in local_positions.into_iter().zip(uvs) {
            let position = self.base + local_position;
            self.mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: position.to_array(),
                uv,
                tint: self.tint,
                shade,
                mode,
                tile,
            });
        }
        self.mesh
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// A run of a mesh's vertices that draws one bone, for picking it with the mouse.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub target: crate::emote::Target,
    pub vertices: std::ops::Range<usize>,
}

struct BipedPose {
    body: [f32; 3],
    arms: [[f32; 3]; 2],
    arm_pivots: [[f32; 3]; 2],
    legs: [[f32; 3]; 2],
    leg_pivots: [[f32; 3]; 2],
    head_y: f32,
    head: [f32; 2],
    body_y: f32,
    /// What an emote adds to the vanilla pose; all zero without one.
    emote: EmotePose,
}
impl BipedPose {
    fn head_pivot(&self) -> [f32; 3] {
        let [x, z] = self.emote.head_shift;
        [x, self.head_y, z]
    }

    fn body_pivot(&self) -> [f32; 3] {
        let [x, z] = self.emote.body_shift;
        [x, self.body_y, z]
    }

    /// A head box turned as the head is: its look, an emote's roll and scale, on the torso.
    fn head(&self, part: Part) -> Part {
        part.java_rotate(self.head[0], self.head[1], self.emote.head_roll)
            .scaled(self.emote.head_scale)
            .upper()
    }
}

/// Java model coordinates (Y down, 24 at the feet) and the builder's (Y up from the feet) are
/// each other's mirror about Y = 12: this maps either to the other.
fn java_mirror() -> Mat4 {
    Mat4::from_translation(Vec3::new(0., 24., 0.)) * Mat4::from_scale(Vec3::new(1., -1., 1.))
}

/// The parts of a pose only an emote sets, in Java's axes: bends (`[angle, hinge turn, twist]`;
/// limbs are right then left), the head's roll and sideways shift, scales, and the whole
/// model's offset, turn about the hips and scale from the feet.
#[derive(Clone)]
struct EmotePose {
    arm_bends: [[f32; 3]; 2],
    leg_bends: [[f32; 3]; 2],
    waist: [f32; 3],
    /// Whether the waist's bend takes the head and the arms with it.
    waist_carries: bool,
    /// The torso's offset along X and Z; `BipedPose::body_y` has its height.
    body_shift: [f32; 2],
    head_roll: f32,
    /// The head's offset along X and Z; `BipedPose::head_y` has its height.
    head_shift: [f32; 2],
    head_scale: [f32; 3],
    arm_scales: [[f32; 3]; 2],
    leg_scales: [[f32; 3]; 2],
    root: Option<([f32; 3], [f32; 3], [f32; 3])>,
    /// The models the emote brings, as they stand at this moment.
    models: Vec<crate::emote::PosedModel>,
    /// The points of them that give particles off.
    emitters: Vec<(crate::emote::Target, [f32; 3], [f32; 3])>,
}
impl Default for EmotePose {
    fn default() -> Self {
        Self {
            arm_bends: [[0.; 3]; 2],
            leg_bends: [[0.; 3]; 2],
            waist: [0.; 3],
            waist_carries: true,
            body_shift: [0.; 2],
            head_roll: 0.,
            head_shift: [0.; 2],
            head_scale: [1.; 3],
            arm_scales: [[1.; 3]; 2],
            leg_scales: [[1.; 3]; 2],
            root: None,
            models: Vec::new(),
            emitters: Vec::new(),
        }
    }
}
impl EmotePose {
    /// The root's move in model pixels with Y up from the feet, as `Builder::root` takes it.
    fn root_matrix(&self) -> Option<Mat4> {
        let ([x, y, z], [pitch, yaw, roll], scale) = self.root?;
        let hips = Vec3::new(0., 12., 0.);
        Some(
            Mat4::from_translation(Vec3::new(x, -y, z) + hips)
                * Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, -roll, yaw, -pitch))
                * Mat4::from_translation(-hips)
                * Mat4::from_scale(scale.into()),
        )
    }

    /// The waist bend's turn of everything above it, as `Builder::waist` takes it. The waist is
    /// halfway down the torso, whose top is at `body` (Java model coordinates).
    fn waist_matrix(&self, body: [f32; 3]) -> Option<Mat4> {
        let turn = bend_turn(self.waist, 1.).filter(|_| self.waist_carries)?;
        // The same turn seen with Y up.
        let turn = Quat::from_xyzw(-turn.x, turn.y, -turn.z, turn.w);
        let waist = Vec3::new(body[0], 24. - (body[1] + WAIST), body[2]);
        Some(Mat4::from_translation(waist) * Mat4::from_quat(turn) * Mat4::from_translation(-waist))
    }
}

/// How far down the torso's box the waist is.
const WAIST: f32 = 6.;

/// The right arm's elbow in Java box coordinates, where a held item turns with the forearm.
const ARM_JOINT: Vec3 = Vec3::new(-1., 4., 0.);

/// Blends a playing emote over the vanilla pose by its weight. Limbs and the torso turn to the
/// clip's angles; the head's are added to where the player looks, or take its place; offsets,
/// bends and scales are added.
fn apply_emote(pose: &mut BipedPose, emote: crate::emote::Pose) {
    use crate::emote::Bone;
    let w = emote.weight;
    if w <= 0. && emote.ground <= 0. {
        return;
    }
    let turn = |angles: &mut [f32; 3], bone: Bone| {
        if let Some(target) = emote.bone(bone).rot {
            for (angle, target) in angles.iter_mut().zip(target) {
                *angle += (target - *angle) * w;
            }
        }
    };
    let shift = |pivot: &mut [f32; 3], bone: Bone| {
        if let Some(offset) = emote.bone(bone).pos {
            for (value, offset) in pivot.iter_mut().zip(offset) {
                *value += offset * w;
            }
        }
    };
    let bend = |bone: Bone| {
        emote
            .bone(bone)
            .bend
            .map_or([0.; 3], |[angle, turn, twist]| [angle * w, turn, twist * w])
    };
    let scale = |bone: Bone| {
        emote
            .bone(bone)
            .scale
            .map_or([1.; 3], |scale| scale.map(|v| 1. + (v - 1.) * w))
    };
    for (i, bone) in [Bone::RightArm, Bone::LeftArm].into_iter().enumerate() {
        turn(&mut pose.arms[i], bone);
        // An arm the clip turns is the clip's: the other arm's swing, at a block hit or
        // placed, twists the shoulders and would carry it along. It stays at its own.
        if emote.bone(bone).rot.is_some() {
            let rest = [[-5., 0.], [5., 0.]][i];
            let pivot = &mut pose.arm_pivots[i];
            pivot[0] += (rest[0] - pivot[0]) * w;
            pivot[2] += (rest[1] - pivot[2]) * w;
        }
        shift(&mut pose.arm_pivots[i], bone);
        pose.emote.arm_bends[i] = bend(bone);
        pose.emote.arm_scales[i] = scale(bone);
    }
    for (i, bone) in [Bone::RightLeg, Bone::LeftLeg].into_iter().enumerate() {
        turn(&mut pose.legs[i], bone);
        shift(&mut pose.leg_pivots[i], bone);
        pose.emote.leg_bends[i] = bend(bone);
        pose.emote.leg_scales[i] = scale(bone);
        // Walking back from where the clip left the player, the legs step.
        pose.legs[i][0] += emote.stride * [1., -1.][i];
    }
    turn(&mut pose.body, Bone::Torso);
    if let Some([x, y, z]) = emote.bone(Bone::Torso).pos {
        pose.body_y += y * w;
        pose.emote.body_shift = [x * w, z * w];
    }
    pose.emote.waist = bend(Bone::Torso);
    pose.emote.waist_carries = emote.waist_carries;
    let head = emote.bone(Bone::Head);
    if let Some([pitch, yaw, roll]) = head.rot {
        if emote.head_follows_look {
            pose.head[0] += pitch * w;
            pose.head[1] += yaw * w;
        } else {
            pose.head[0] += (pitch - pose.head[0]) * w;
            pose.head[1] += (yaw - pose.head[1]) * w;
        }
        pose.emote.head_roll = roll * w;
    }
    if let Some([x, y, z]) = head.pos {
        pose.head_y += y * w;
        pose.emote.head_shift = [x * w, z * w];
    }
    pose.emote.head_scale = scale(Bone::Head);
    let root = emote.bone(Bone::Root);
    if root.rot.is_some() || root.pos.is_some() || root.scale.is_some() {
        // Over the ground the offset goes at the pace of the walk back, when there is one.
        let [x, y, z] = root.pos.unwrap_or_default();
        pose.emote.root = Some((
            [x * emote.ground, y * w, z * emote.ground],
            root.rot.unwrap_or_default().map(|v| v * w),
            scale(Bone::Root),
        ));
    }
    // A model has no vanilla pose to blend from: it is there for as long as the emote is.
    pose.emote.models = emote.models;
    pose.emote.emitters = emote.emitters;
}

#[cfg(test)]
pub fn build(entities: &Entities, now: Instant, time: f32) -> Mesh {
    build_world(entities, now, time, None, glam::DVec3::ZERO)
}

/// Subtract the view origin in double precision before adding small model parts.
/// RenderManager does the same subtraction before calling the Java entity renderer.
#[cfg(test)]
pub fn build_world(
    entities: &Entities,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
) -> Mesh {
    build_world_view(entities, now, time, terrain, origin, Vec3::NEG_Z)
}

#[cfg(test)]
pub fn build_world_view(
    entities: &Entities,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
    view: Vec3,
) -> Mesh {
    build_world_appearance(entities, now, time, terrain, origin, view, None)
}

pub fn build_world_appearance(
    entities: &Entities,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
    view: Vec3,
    appearances: Option<&crate::player_appearance::Appearances>,
) -> Mesh {
    let mut mesh = build_filtered(
        entities.tracked.values(),
        now,
        time,
        terrain,
        origin,
        view,
        appearances,
    );
    append_pickups(&mut mesh, entities, now, terrain, origin, view);
    mesh
}

/// Cull before building cuboids, sampling light or allocating vertices. Bounds
/// are deliberately generous for animated limbs, capes, giants and oversized slimes.
fn visibility_bounds(
    entity: &Entity,
    now: Instant,
    origin: glam::DVec3,
) -> crate::render_scene::Bounds {
    let radius = match entity.kind {
        Kind::Mob(56) => 8.,
        Kind::Mob(53) => 16.,
        // EntityDragon.ignoreFrustumCheck: the beam that heals it may be in view when it is not.
        Kind::Mob(63) => 1000.,
        Kind::Mob(55 | 62) => f32::from(entity.byte(16).max(1)) * 0.6 + 3.,
        _ => 6.,
    };
    let center = (entity.sleeping.map_or_else(
        || entity.transform(now).0,
        |bed| bed.as_dvec3() + glam::DVec3::splat(0.5),
    ) - origin)
        .as_vec3();
    crate::render_scene::Bounds {
        min: center - Vec3::splat(radius),
        max: center + Vec3::splat(radius),
    }
}

// Entity.isInRangeToRenderDist: Beta draws an entity within 64 average box edges,
// 10x for other players and 4x for thrown objects and fishing hooks. `times` is how many
// times that far the player has them drawn (Entity Distance).
fn in_render_range(
    entity: &Entity,
    position: glam::DVec3,
    origin: glam::DVec3,
    times: f64,
) -> bool {
    let size = match crate::targeting::entity_bounds(&entity.kind, entity.byte(16), position) {
        Some(bounds) => bounds.size(),
        None => match entity.kind {
            Kind::Item { .. } | Kind::Potion(_) | Kind::Object { kind: 61 | 62 | 90 } => {
                glam::DVec3::splat(0.25)
            }
            Kind::Object { kind: 2 | 60 } => glam::DVec3::splat(0.5),
            Kind::Object { kind: 63 } => glam::DVec3::ONE,
            Kind::Object { kind: 64 } => glam::DVec3::splat(0.3125),
            _ => return true,
        },
    };
    let weight = match entity.kind {
        Kind::Player(_) => 10.,
        Kind::Object {
            kind: 61 | 62 | 63 | 64 | 90,
        }
        | Kind::Potion(_) => 4.,
        _ => 1.,
    };
    let range = (size.x + size.y + size.z) / 3. * 64. * weight * times;
    position.distance_squared(origin) < range * range
}

#[allow(clippy::too_many_arguments)]
pub fn build_visible_world(
    entities: &Entities,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    camera: &crate::camera::Camera,
    size: (u32, u32),
    distance_times: f64,
    appearances: Option<&crate::player_appearance::Appearances>,
) -> (Mesh, usize) {
    let origin = camera.precise_position();
    let frustum = crate::render_scene::Frustum::new(
        camera.relative_matrix(size.0 as f32 / size.1.max(1) as f32),
    );
    let in_view: Vec<&Entity> = (entities.tracked.values())
        .filter(|entity| {
            entity.byte(0) & 0x20 == 0
                && entity.item_group != crate::entities::ItemGroup::Joined
                && in_render_range(entity, entity.transform(now).0, origin, distance_times)
                && frustum.contains(visibility_bounds(entity, now, origin))
        })
        .collect();
    let visible = in_view.len();
    let view = camera.forward();
    let build = |mesh, part: &[&Entity]| {
        let part = part.iter().copied();
        build_filtered_into(mesh, part, now, time, terrain, origin, view, appearances)
    };
    // A plain mob reads no player's look.
    let plain_build = |mesh, part: &[&Entity]| {
        let part = part.iter().copied();
        build_filtered_into(mesh, part, now, time, terrain, origin, view, None)
    };
    let mut mesh = match crew::crew().filter(|_| visible >= CROWD) {
        Some(crew) => build_crowd(crew, &in_view, &build, &plain_build),
        None => build(spare(), &in_view),
    };
    append_pickups(&mut mesh, entities, now, terrain, origin, camera.forward());
    if let Some(terrain) = terrain {
        crate::spawners::append(&mut mesh, terrain, now, origin);
        crate::enchanting_table::append(&mut mesh, terrain, now, origin);
    }
    if let Some(terrain) = terrain {
        crate::pistons::append(&mut mesh, terrain, now, origin);
    }
    (mesh, visible)
}

/// So many entities in view or more are built by a crew of threads (`crew`).
const CROWD: usize = 32;

/// A game's own mob, built from what it is alone: no global state of the game's is read or
/// changed for it, so it can be built on any thread. A player's look, a pet's texture layer, an
/// emote's models and an arrow's kept shape are all looked up or kept, and are not.
fn plain(entity: &Entity) -> bool {
    matches!(entity.kind, Kind::Mob(50..=57 | 61 | 62 | 90..=95)) && entity.emote.is_none()
}

/// The entities a thread of the crew is given, which are `plain`.
struct Plain<'a>(&'a [&'a Entity]);
// SAFETY: what is not `Sync` of an `Entity` is its arrow's kept shape, which is never touched
// for a plain one.
unsafe impl Sync for Plain<'_> {}
unsafe impl Send for Plain<'_> {}

/// `build` of the entities in view, a stretch of them to each thread of the crew where it is
/// all plain, the rest on this one in order; joined in order.
fn build_crowd(
    crew: &crew::Crew,
    in_view: &[&Entity],
    build: &dyn Fn(Mesh, &[&Entity]) -> Mesh,
    plain_build: &(dyn Fn(Mesh, &[&Entity]) -> Mesh + Sync),
) -> Mesh {
    thread_local! {
        /// The stretches' meshes, emptied, kept for their room: grown from nothing each frame
        /// they cost more than the vertices in them (`recycle`).
        static PARTS: std::cell::RefCell<Vec<Mesh>> = std::cell::RefCell::default();
    }
    let parts = crew.size() + 1;
    let length = in_view.len().div_ceil(parts);
    let stretches: Vec<&[&Entity]> = in_view.chunks(length).collect();
    // The crew takes those of the first stretches it can; the last is this thread's.
    let given = (stretches.len() - 1).min(crew.size());
    let mine: Vec<bool> = (stretches.iter().enumerate())
        .map(|(at, part)| at >= given || !part.iter().all(|e| plain(e)))
        .collect();
    let shared: Vec<Plain<'_>> = stretches.iter().map(|part| Plain(part)).collect();
    let mut kept = PARTS.with(|parts| std::mem::take(&mut *parts.borrow_mut()));
    kept.resize_with(stretches.len(), Mesh::default);
    let room: Vec<std::sync::Mutex<Option<Mesh>>> = (kept.drain(..))
        .map(|mesh| std::sync::Mutex::new(Some(mesh)))
        .collect();
    let take = |at: usize| {
        let mut held = room[at].lock().unwrap_or_else(|e| e.into_inner());
        held.take().unwrap_or_default()
    };
    let (shared, mine, take) = (&shared, &mine, &take);
    let mut built: Vec<Option<Mesh>> = (0..stretches.len()).map(|_| None).collect();
    let mut own = Vec::new();
    let theirs = crew.run(
        given,
        &|at| (!mine[at]).then(|| plain_build(take(at), shared[at].0)),
        || {
            for (at, part) in stretches.iter().enumerate() {
                if mine[at] {
                    own.push((at, build(take(at), part)));
                }
            }
        },
    );
    for (at, mesh) in theirs.into_iter().enumerate() {
        built[at] = mesh;
    }
    for (at, mesh) in own {
        built[at] = Some(mesh);
    }
    let mut mesh = spare();
    let (vertices, indices) = built.iter().flatten().fold((0, 0), |(v, i), part| {
        (v + part.vertices.len(), i + part.indices.len())
    });
    mesh.vertices.reserve(vertices);
    mesh.indices.reserve(indices);
    for part in built.iter_mut().flatten() {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend_from_slice(&part.vertices);
        mesh.indices.extend(part.indices.iter().map(|i| i + base));
        part.vertices.clear();
        part.indices.clear();
    }
    PARTS.with(|parts| *parts.borrow_mut() = built.into_iter().flatten().collect());
    mesh
}

mod crew;
mod nether;

thread_local! {
    /// The buffers of the last world's worth of entities drawn, emptied (`recycle`).
    static SPARE: std::cell::RefCell<Mesh> = std::cell::RefCell::default();
}

/// An empty mesh with the room the last frame's entities needed, when that was given back.
fn spare() -> Mesh {
    SPARE.with(|spare| std::mem::take(&mut *spare.borrow_mut()))
}

/// Gives back the mesh `build_visible_world` made, once it is uploaded, for the next frame to
/// fill. A crowd's mesh is megabytes: built in a new buffer every frame, it is grown from
/// nothing through fresh memory each time, which costs more than working out its vertices.
/// A buffer many times larger than this frame needed is let go instead.
pub fn recycle(mut mesh: Mesh) {
    const SMALL: usize = 4096;
    let roomy = |used: usize, capacity: usize| capacity > SMALL && capacity / 8 > used;
    if roomy(mesh.vertices.len(), mesh.vertices.capacity())
        || roomy(mesh.indices.len(), mesh.indices.capacity())
    {
        return;
    }
    mesh.vertices.clear();
    mesh.indices.clear();
    SPARE.with(|spare| *spare.borrow_mut() = mesh);
}

fn build_filtered<'a>(
    entities: impl Iterator<Item = &'a Entity>,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
    view: Vec3,
    appearances: Option<&crate::player_appearance::Appearances>,
) -> Mesh {
    let mesh = Mesh::default();
    build_filtered_into(
        mesh,
        entities,
        now,
        time,
        terrain,
        origin,
        view,
        appearances,
    )
}

/// `build_filtered` after what `mesh` holds.
#[allow(clippy::too_many_arguments)]
fn build_filtered_into<'a>(
    mut mesh: Mesh,
    entities: impl Iterator<Item = &'a Entity>,
    now: Instant,
    time: f32,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
    view: Vec3,
    appearances: Option<&crate::player_appearance::Appearances>,
) -> Mesh {
    for entity in entities {
        if entity.byte(0) & 0x20 != 0
            || entity.projectile.hidden
            || entity.item_group == crate::entities::ItemGroup::Joined
        {
            continue;
        }
        if crate::object_mesh::append_entity(&mut mesh, entity, now, terrain, origin, view) {
            append_fire(&mut mesh, entity, now, origin, view);
            continue;
        }
        let (base, rotation) = crate::entity_pose::frame(entity, terrain, now, origin);
        let angles = entity.model_angles(now);
        let skin = match &entity.kind {
            Kind::Player(_) => Skin::Player,
            Kind::Mob(id) => match id {
                48 | 49 => Skin::Player,
                50 => Skin::Creeper,
                51 => Skin::Skeleton,
                52 => Skin::Spider,
                53 | 54 => Skin::Zombie,
                55 => Skin::Slime,
                56 => {
                    if entity.byte(16) != 0 {
                        Skin::GhastFire
                    } else {
                        Skin::Ghast
                    }
                }
                // A pet's mini ghast (`pet::MINI_GHAST`), whose 16 is not a fireball's
                // charge: a patted one is a happy ghast, and never an angry one.
                156 => Skin::Ghast,
                57 => Skin::PigZombie,
                61 => Skin::Blaze,
                62 => Skin::MagmaCube,
                90 => Skin::Pig,
                91 => Skin::Sheep,
                92 => Skin::Cow,
                93 => Skin::Chicken,
                94 => Skin::Squid,
                95 => {
                    if entity.byte(16) & 2 != 0 {
                        Skin::WolfAngry
                    } else if entity.byte(16) & 4 != 0 {
                        Skin::WolfTame
                    } else {
                        Skin::Wolf
                    }
                }
                58..=60 | 96 | 97 | 120 => late::skin(*id, entity.byte(16)),
                _ => Skin::Player,
            },
            _ => Skin::Player,
        };
        let mut tint = [1.; 3];
        let brightness = terrain.map_or(1., |terrain| {
            crate::lighting::entity_brightness(terrain, entity)
        });
        tint = tint.map(|c| c * brightness);
        let start = mesh.vertices.len();
        let look = match &entity.kind {
            Kind::Player(name) => appearances.and_then(|a| a.look(name)),
            _ => None,
        };
        let mut b = Builder {
            classic: entity.classic_walk && matches!(entity.kind, Kind::Player(_)),
            mesh: &mut mesh,
            base,
            rotation,
            scale: 1. / 16.,
            stretch: Vec3::ONE,
            material: look.map_or(Material::Skin(skin), |look| Material::Player {
                layer: look.layer,
                modern: look.modern,
                slim: look.slim,
            }),
            tint,
            angles,
            root: None,
            waist: None,
            picks: None,
            emitters: None,
        };
        let swing = entity.swing_pair(now);
        match &entity.kind {
            Kind::Player(name) => {
                if name.is_empty() {
                    continue;
                }
                biped(&mut b, entity, swing, false, false, now);
                if let Some(look) = look
                    && look.cape
                {
                    b.material = Material::Player {
                        layer: look.layer + 1,
                        modern: false,
                        slim: false,
                    };
                    let amount = entity.limb_pose(now).1;
                    let tilt = (6. + amount * 30. + if entity.byte(0) & 2 != 0 { 25. } else { 0. })
                        .to_radians();
                    let waist = b.waist;
                    let pivot = if entity.emote.is_some() {
                        // It hangs from the chest, wherever the emote has that.
                        let pose = biped_pose(b.angles, entity, swing, false, now, b.classic);
                        let chest = props::sockets(&pose, false)
                            [crate::emote::model::Socket::Chest as usize];
                        b.waist = Some(java_mirror() * chest * java_mirror());
                        if b.classic {
                            [0., 1., 2.1]
                        } else {
                            [0., 0., 2.]
                        }
                    } else if b.classic {
                        let pose = biped_pose(b.angles, entity, swing, false, now, true);
                        [0., pose.body_y + 1., 2.1]
                    } else {
                        [0., 0., 2.]
                    };
                    let mut cape =
                        Part::java(pivot, [-5., 0., -1.], [10., 16., 1.], [0, 0]).upper();
                    // RenderPlayer applies the outer X rotation before the final
                    // Y flip (unlike ModelRenderer's own Euler order).
                    cape.rotation =
                        Quat::from_rotation_x(-tilt) * Quat::from_rotation_y(std::f32::consts::PI);
                    b.add(cape);
                    b.waist = waist;
                }
            }
            // RenderManager: Mob/Monster inherit the default living biped and char texture.
            Kind::Mob(48 | 49) => biped(&mut b, entity, swing, false, false, now),
            Kind::Mob(51) => biped(&mut b, entity, swing, true, true, now),
            Kind::Mob(53 | 54 | 57) => {
                if matches!(entity.kind, Kind::Mob(53)) {
                    b.scale *= 6.;
                }
                biped(&mut b, entity, swing, true, false, now);
            }
            Kind::Mob(id @ 90..=92) => quadruped(
                &mut b,
                entity,
                swing,
                *id,
                Material::Skin(Skin::SheepFur),
                false,
            ),
            // The Aether's animals (`pet::PHYG` to `pet::AERBUNNY`); one whose texture has no
            // layer this frame waits for one.
            Kind::Mob(id @ 157..=160) => {
                if aether(&mut b, entity, swing, *id, now).is_none() {
                    continue;
                }
            }
            // The pet dragons; one whose texture has no layer this frame waits for one too.
            Kind::Mob(id @ (crate::pet::ENDER_DRAGON | crate::pet::RED_DRAGON)) => {
                let red = *id == crate::pet::RED_DRAGON;
                if dragon::dragon(&mut b, entity, red, now).is_none() {
                    continue;
                }
            }
            Kind::Mob(50) => {
                // RenderCreeper.updateCreeperScale: it bulges as the fuse burns, with a tremble.
                let flash = entity.mob_animation.flash(entity.partial_tick(now));
                let tremble = 1. + crate::entities::animation_sin(flash * 100.) * flash * 0.01;
                let mut swell = flash.clamp(0., 1.);
                swell *= swell;
                swell *= swell;
                let across = (1. + swell * 0.4) * tremble;
                b.stretch = Vec3::new(across, (1. + swell * 0.1) / tremble, across);
                creeper(&mut b, swing, 0.);
                // RenderCreeper.func_27006_a: a powered creeper's second pass, grown by 2 in
                // armor/power.png scrolling 0.01 a tick, added at half brightness, unlit. The
                // renderer draws mode 45 with the lightning's additive blend.
                if entity.byte(17) == 1 {
                    let ticks = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
                    b.material = Material::Power(ticks * 0.01);
                    b.tint = [0.5; 3];
                    creeper(&mut b, swing, 2.);
                }
            }
            Kind::Mob(52) => spider(&mut b, entity, now),
            Kind::Mob(93) => chicken(&mut b, entity, swing, time),
            Kind::Mob(95) => wolf(&mut b, entity, swing, now),
            Kind::Mob(61) => nether::blaze(&mut b, entity, now),
            Kind::Mob(62) => nether::magma_cube(&mut b, entity, now),
            Kind::Mob(crate::pet::CAT) => {
                // Every texture layer is taken this frame: the cat waits for one.
                let coat = crate::pet::Coat::from_index(entity.byte(18));
                let Some(layer) = crate::emote::model::layers::layer(&crate::pet::texture(coat))
                else {
                    continue;
                };
                b.material = Material::Wide(layer);
                cat(&mut b, entity, now);
            }
            // A dog is its pack's: without the pack, or a layer for each page of its skin,
            // there is none to draw.
            Kind::Mob(crate::pet::DOG) => {
                if dog::dog(&mut b, entity, now).is_none() {
                    continue;
                }
            }
            Kind::Mob(crate::pet::RABBIT) => {
                // A rabbit waits for a layer as the cat does.
                let fur = crate::pet::rabbit::Fur::from_index(entity.byte(18));
                let (texture, lower) = crate::pet::rabbit::texture(fur);
                let Some(layer) = crate::emote::model::layers::layer(&texture) else {
                    continue;
                };
                b.material = Material::Region {
                    layer,
                    origin: [0, if lower { 32 } else { 0 }],
                    glow: false,
                };
                rabbit(&mut b, entity, now);
            }
            Kind::Mob(crate::pet::PARROT) => {
                // A parrot waits for a layer too.
                let plumage = crate::pet::parrot::Plumage::from_index(entity.byte(18));
                let (texture, origin) = crate::pet::parrot::texture(plumage);
                let Some(layer) = crate::emote::model::layers::layer(&texture) else {
                    continue;
                };
                b.material = Material::Region {
                    layer,
                    origin,
                    glow: false,
                };
                parrot::parrot(&mut b, entity, swing, now);
            }
            // The mini player is drawn from its owner's own layer.
            Kind::Mob(crate::pet::MINI_PLAYER) => upright::mini_player(&mut b, entity, swing, now),
            // The mini Herobrine and the mini enderman wait for a layer too.
            Kind::Mob(crate::pet::HEROBRINE) => {
                if upright::herobrine(&mut b, entity, swing, now).is_none() {
                    continue;
                }
            }
            Kind::Mob(crate::pet::ENDERMAN) => {
                let texture = crate::pet::upright::enderman();
                let Some(layer) = crate::emote::model::layers::layer(&texture) else {
                    continue;
                };
                upright::enderman(&mut b, entity, swing, layer, now);
            }
            Kind::Mob(55) => {
                let size = f32::from(entity.byte(16).max(1));
                let squish =
                    entity.mob_animation.squish(entity.partial_tick(now)) / (size * 0.5 + 1.);
                let inverse = 1. / (squish + 1.);
                b.scale *= size;
                b.stretch = Vec3::new(inverse, 1. / inverse, inverse);
                b.add(Part::java([0.; 3], [-3., 17., -3.], [6.; 3], [0, 16]));
                b.add(Part::java([0.; 3], [-3.25, 18., -3.5], [2.; 3], [32, 0]));
                b.add(Part::java([0.; 3], [1.25, 18., -3.5], [2.; 3], [32, 4]));
                b.add(Part::java([0.; 3], [0., 21., -3.5], [1.; 3], [32, 8]));
                b.material = Material::SlimeShell;
                b.add(Part::java([0.; 3], [-4., 16., -4.], [8.; 3], [0, 0]));
            }
            Kind::Mob(id @ (56 | crate::pet::MINI_GHAST)) => {
                // RenderGhast with the multiplayer attack counter at zero; a pet's mini ghast
                // (`pet`) is the same model small, and smaller still when young.
                b.scale *= match (*id, entity.byte(12)) {
                    (56, _) => 4.5,
                    (_, 0) => crate::pet::GHAST_SCALE.0,
                    _ => crate::pet::GHAST_SCALE.1,
                };
                // A pet's 16 says it has been patted into a happy ghast: it is drawn as
                // one where the happy ghast's texture is to be had.
                let happy = *id == crate::pet::MINI_GHAST
                    && entity.byte(16) != 0
                    && ghast::happy(&mut b, entity, now).is_some();
                if !happy {
                    b.add(Part::java(
                        [0., 8., 0.],
                        [-8., -8., -8.],
                        [16., 16., 16.],
                        [0, 0],
                    ));
                }
                let mut random = crate::biome::JavaRandom::new(1660);
                let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
                for i in 0..if happy { 0 } else { 9 } {
                    let length = (8 + random.int(7)) as f32;
                    b.add(
                        Part::java(
                            [
                                ((i % 3) as f32 - (i / 3 % 2) as f32 * 0.5 - 0.75) * 5.,
                                15.,
                                (i / 3) as f32 * 5. - 5.,
                            ],
                            [-1., 0., -1.],
                            [2., length, 2.],
                            [0, 0],
                        )
                        .java_rotate(
                            0.4 + animation_sin(age * 0.3 + i as f32) * 0.2,
                            0.,
                            0.,
                        ),
                    );
                }
            }
            Kind::Mob(94) => {
                let [tentacle, pitch, roll] = entity.mob_animation.squid(entity.partial_tick(now));
                // RenderSquid rotates around a point half a block above the entity,
                // then translates the living-model origin down by 1.2 blocks.
                b.rotation *= Quat::from_rotation_x(pitch) * Quat::from_rotation_y(roll);
                b.base += Vec3::Y * 0.5 + b.rotation * Vec3::new(0., -1.2, 0.);
                b.add(Part::java(
                    [0., 8., 0.],
                    [-6., -8., -6.],
                    [12., 16., 12.],
                    [0, 0],
                ));
                for i in 0..8 {
                    let angle = i as f32 * std::f32::consts::TAU / 8.;
                    b.add(
                        Part::java(
                            [angle.cos() * 5., 15., angle.sin() * 5.],
                            [-1., 0., -1.],
                            [2., 18., 2.],
                            [48, 0],
                        )
                        .java_rotate(
                            tentacle,
                            -angle + std::f32::consts::FRAC_PI_2,
                            0.,
                        ),
                    );
                }
            }
            Kind::Mob(63) => end::dragon(&mut b, entity, now),
            Kind::Object { kind: 200 } => end::crystal(&mut b, entity, now),
            Kind::Mob(id @ (58..=60 | 96 | 97 | 120)) => late::mob(&mut b, entity, *id, swing, now),
            Kind::Item { .. }
            | Kind::Painting { .. }
            | Kind::Object { .. }
            | Kind::Potion(_) => {}
            Kind::Mob(_) => {
                b.material = Material::Color;
                b.tint = [0.8, 0.3, 0.8];
                b.add(Part::new(
                    [0., 8., 0.],
                    [-4., -8., -4.],
                    [8., 16., 8.],
                    [0, 0],
                ));
            }
        }
        if matches!(entity.kind, Kind::Player(_) | Kind::Mob(51 | 53 | 54 | 57)) {
            held_equipment(&mut b, entity, now);
            let stacks = [
                entity.equipment[4],
                entity.equipment[3],
                entity.equipment[2],
                entity.equipment[1],
            ];
            armor(&mut b, &stacks, entity, now);
        }
        // RenderCreeper.updateCreeperColorMultiplier: white every other tenth of the fuse, up to
        // a fifth opaque, carried in the mode's thousands for the shader.
        let white = match entity.kind {
            Kind::Mob(50) => {
                let flash = entity.mob_animation.flash(entity.partial_tick(now));
                if (flash * 10.) as i32 % 2 == 0 {
                    0
                } else {
                    ((flash * 0.2 * 255.) as i32).clamp(0, 255)
                }
            }
            _ => 0,
        };
        let hurt = entity.hurt(now);
        if hurt || white > 0 {
            for vertex in &mut mesh.vertices[start..] {
                if vertex.mode % crate::enchanting_table::GLINT == 3.
                    || vertex.mode == end::SHEET
                    || (vertex.mode == 15. && skin_layer(vertex.tile))
                {
                    if hurt {
                        vertex.mode += 64.;
                    }
                    vertex.mode += 1024. * white as f32;
                }
            }
        }
        #[cfg(debug_assertions)]
        let light = terrain
            .and_then(|terrain| {
                let sample = (entity.current_position() + glam::DVec3::Y * 0.5)
                    .floor()
                    .as_ivec3();
                terrain.prism_light(sample)
            })
            .map(|light| light.map(|level| level * 17));
        #[cfg(debug_assertions)]
        if let Some(light) = light {
            for vertex in &mut mesh.vertices[start..] {
                // Power brightness and spider-eye opacity already use tint
                // as a material parameter. Only unbake diffuse model colors.
                let tint = if matches!(vertex.mode, 45. | 48.) {
                    vertex.tint
                } else {
                    vertex.tint.map(|c| c / brightness.max(0.05))
                };
                let [r, g, b] = tint.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
                vertex.prism.color = [r, g, b, 255];
                vertex.prism.light = light;
            }
        }
        #[cfg(debug_assertions)]
        let flames = mesh.vertices.len();
        append_fire(&mut mesh, entity, now, origin, view);
        // Render.renderEntityOnFire sets no light of its own: under a shader
        // pack the flames keep the light of the entity they burn on.
        #[cfg(debug_assertions)]
        if let Some(light) = light {
            for vertex in &mut mesh.vertices[flames..] {
                vertex.prism.color = [255; 4];
                vertex.prism.light = light;
            }
        }
    }
    mesh
}

fn append_fire(mesh: &mut Mesh, entity: &Entity, now: Instant, origin: glam::DVec3, view: Vec3) {
    if entity.byte(0) & 1 == 0 {
        return;
    }
    let feet = entity.transform(now).0;
    // A blaze's fireball can't be hit, so it has no box to be asked for.
    if matches!(entity.kind, Kind::Object { kind: 64 }) {
        let at = (feet - origin).as_vec3();
        crate::visual_effects::entity_fire(mesh, at, 0.3125, 0.3125, view);
        return;
    }
    if let Some(bounds) = crate::targeting::entity_bounds(&entity.kind, entity.byte(16), feet) {
        crate::visual_effects::entity_fire(
            mesh,
            (feet - origin).as_vec3(),
            bounds.size().x as f32,
            bounds.size().y as f32,
            view,
        );
    }
}

fn append_pickups(
    mesh: &mut Mesh,
    entities: &Entities,
    now: Instant,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
    view: Vec3,
) {
    for pickup in &entities.pickups {
        let age = now.saturating_duration_since(pickup.started).as_secs_f32() * 20.;
        if age >= 3. {
            continue;
        }
        let target = entities.pickup_target(pickup, now);
        let position =
            crate::visual_effects::pickup_position(pickup.entity.current_position(), target, age);
        let start = mesh.vertices.len();
        // The collected entity stops ticking; only the global partial tick is passed to its renderer.
        let render_time = pickup.started + std::time::Duration::from_secs_f32(age.fract() / 20.);
        crate::object_mesh::append_entity(mesh, &pickup.entity, render_time, terrain, origin, view);
        let delta = (position - pickup.entity.transform(render_time).0).as_vec3();
        for vertex in &mut mesh.vertices[start..] {
            vertex.position = (Vec3::from_array(vertex.position) + delta).to_array();
        }
    }
}

fn held_equipment(b: &mut Builder<'_>, entity: &Entity, now: Instant) {
    let zombie = matches!(entity.kind, Kind::Mob(51 | 53 | 54 | 57));
    let pose = biped_pose(
        b.angles,
        entity,
        entity.swing_pair(now),
        zombie,
        now,
        b.classic,
    );
    b.rig(&pose);
    let root = b.java_upper_frame();
    if let Some(stack) = entity.equipment[0] {
        let [x, y, z] = pose.arms[0];
        // An emote's elbow carries the hand, and what it holds, with the forearm, and its
        // scale of the arm moves and sizes them with it.
        let scale = Vec3::from(pose.emote.arm_scales[0]);
        let joint = ARM_JOINT * scale;
        let elbow = bend_turn(pose.emote.arm_bends[0], -1.).map_or(Mat4::IDENTITY, |turn| {
            Mat4::from_translation(joint) * Mat4::from_quat(turn) * Mat4::from_translation(-joint)
        });
        let arm = root
            * Mat4::from_translation(pose.arm_pivots[0].into())
            * Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, z, y, x))
            * elbow
            * Mat4::from_scale(scale)
            * Mat4::from_scale(Vec3::splat(16.));
        let player = matches!(entity.kind, Kind::Player(_));
        let held = entity.item_use;
        crate::equipment::append_drawn(
            b.mesh,
            stack,
            held.picture(stack),
            arm * crate::equipment::hand_transform_using(stack, player, held),
            b.tint[0],
        );
    }
}

fn head_equipment(
    b: &mut Builder<'_>,
    stack: Option<crate::inventory::ItemStack>,
    entity: &Entity,
    now: Instant,
) {
    if let Some(stack) = stack
        && (1..256).contains(&stack.id)
    {
        let pose = biped_pose(
            b.angles,
            entity,
            entity.swing_pair(now),
            false,
            now,
            b.classic,
        );
        b.rig(&pose);
        let root = b.java_upper_frame();
        let head = root
            * Mat4::from_translation(pose.head_pivot().into())
            * Mat4::from_quat(Quat::from_euler(
                glam::EulerRot::ZYX,
                pose.emote.head_roll,
                pose.head[1],
                pose.head[0],
            ))
            * Mat4::from_scale(pose.emote.head_scale.into())
            * Mat4::from_scale(Vec3::splat(16.));
        let head = if crate::equipment::in_3d(stack) {
            head * Mat4::from_translation(Vec3::new(0., -0.25, 0.))
                * Mat4::from_rotation_y(std::f32::consts::PI)
                * Mat4::from_scale(Vec3::new(0.625, -0.625, 0.625))
        } else {
            head
        };
        crate::equipment::append(b.mesh, stack, head, b.tint[0]);
    }
}

/// GuiInventory's cursor offsets are measured in scaled GUI pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortraitPose {
    pub body_yaw: f32,
    pub head_turn: f32,
    pub pitch: f32,
}
impl PortraitPose {
    pub fn from_cursor(dx: f32, dy: f32) -> Self {
        let body_yaw = ((dx / 40.).atan() * 20.).to_radians();
        Self {
            body_yaw,
            head_turn: body_yaw,
            pitch: (-(dy / 40.).atan() * 20.).to_radians(),
        }
    }
}

fn player_material(look: Option<crate::player_appearance::Look>) -> Material {
    look.map_or(Material::Skin(Skin::Player), |look| Material::Player {
        layer: look.layer,
        modern: look.modern,
        slim: look.slim,
    })
}

fn armor(
    b: &mut Builder<'_>,
    stacks: &[Option<crate::inventory::ItemStack>],
    entity: &Entity,
    now: Instant,
) {
    head_equipment(b, stacks.first().copied().flatten(), entity, now);
    let pose = biped_pose(
        b.angles,
        entity,
        entity.swing_pair(now),
        matches!(entity.kind, Kind::Mob(51 | 53 | 54 | 57)),
        now,
        b.classic,
    );
    b.rig(&pose);
    for (slot, stack) in stacks.iter().enumerate() {
        let Some(stack) = stack else {
            continue;
        };
        if !(298..=317).contains(&stack.id) {
            continue;
        }
        let start = b.mesh.vertices.len();
        b.material = Material::Skin(Skin::armor(stack.id, slot == 2));
        let inflation = if slot == 2 { 0.5 } else { 1. };
        if slot == 0 {
            b.add(
                pose.head(Part::java(
                    pose.head_pivot(),
                    [-4., -8., -4.],
                    [8.; 3],
                    [0, 0],
                ))
                .inflate(inflation),
            );
        }
        if slot == 1 || slot == 2 {
            let [x, y, z] = pose.body;
            b.add(
                Part::java(pose.body_pivot(), [-4., 0., -2.], [8., 12., 4.], [16, 16])
                    .java_rotate(x, y, z)
                    .waist(pose.emote.waist)
                    .inflate(inflation),
            );
        }
        if slot == 1 {
            for i in 0..2 {
                let [x, y, z] = pose.arms[i];
                let mut part = Part::java(
                    pose.arm_pivots[i],
                    [if i == 0 { -3. } else { -1. }, -2., -2.],
                    [4., 12., 4.],
                    [40, 16],
                )
                .java_rotate(x, y, z)
                .bend(pose.emote.arm_bends[i], -1.)
                .scaled(pose.emote.arm_scales[i])
                .upper()
                .inflate(inflation);
                if i == 1 {
                    part = part.mirror();
                }
                b.add(part);
            }
        }
        if slot == 2 || slot == 3 {
            for i in 0..2 {
                let [x, y, z] = pose.legs[i];
                let mut part =
                    Part::java(pose.leg_pivots[i], [-2., 0., -2.], [4., 12., 4.], [0, 16])
                        .java_rotate(x, y, z)
                        .bend(pose.emote.leg_bends[i], 1.)
                        .scaled(pose.emote.leg_scales[i])
                        .inflate(inflation);
                if i == 1 {
                    part = part.mirror();
                }
                b.add(part);
            }
        }
        crate::enchanting_table::glint(b.mesh, start, *stack);
    }
}

/// Inventory paper doll uses the world player's legacy/modern/slim skin geometry.
#[cfg(test)]
pub fn portrait(
    inventory: &crate::inventory::Inventory,
    look: Option<crate::player_appearance::Look>,
    pose: PortraitPose,
) -> Mesh {
    portrait_with_fire(inventory, look, pose, false, None)
}

/// The player alone, playing `emote`, for the emote wheel: standing at the origin a block to
/// 16 model pixels, turned a little to one side, lit as GuiInventory's player is.
pub fn emote_portrait(
    look: Option<crate::player_appearance::Look>,
    emote: crate::emote::Playing,
    now: Instant,
) -> Mesh {
    let mut entities = Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get_mut(&0).expect("the local player");
    entity.emote = Some(emote);
    let mut mesh = Mesh::default();
    let mut b = Builder {
        classic: false,
        mesh: &mut mesh,
        base: Vec3::ZERO,
        rotation: Quat::from_rotation_x(0.12) * Quat::from_rotation_y(std::f32::consts::PI - 0.45),
        scale: 1. / 16.,
        stretch: Vec3::ONE,
        material: player_material(look),
        tint: [1.; 3],
        angles: ModelAngles::default(),
        root: None,
        waist: None,
        picks: None,
        emitters: None,
    };
    biped(&mut b, entity, [0.; 2], false, false, now);
    gui_relight(&mut mesh);
    mesh
}

/// The turn, about the eyes, that takes what a player's body holds in front of it to where
/// the player looks along `view`: round to the way the head is turned, then up or down with
/// it. What is seen of an emote in first person is turned so, to stay in view as the other
/// hand does.
pub fn first_person_turn(entity: &Entity, now: Instant, view: Vec3) -> Quat {
    let (_, rotation) = crate::entity_pose::frame(entity, None, now, glam::DVec3::ZERO);
    // The model's face looks along -Z.
    let flat = |v: Vec3| Vec3::new(v.x, 0., v.z).normalize_or_zero();
    let (body, level) = (flat(rotation * Vec3::NEG_Z), flat(view));
    if body == Vec3::ZERO || level == Vec3::ZERO {
        return Quat::IDENTITY;
    }
    Quat::from_rotation_arc(level, view.normalize()) * Quat::from_rotation_arc(body, level)
}

/// How far below the middle of the view what a player holds may be in first person
/// (`FirstPerson::Head`), as an angle: lower, it is raised to there.
const HELD_LOWEST: f32 = 0.42;

/// Where what a player holds in an emote is drawn in first person, about the eyes at `origin`:
/// turned with the `view` (`first_person_turn`), and for a clip seen from the head as it tilts
/// (`FirstPerson::Head`), put back before the face by as much as the head has tilted, and raised
/// into view where it is held low. The head's turns to the side are left out: the view has its
/// own.
pub fn first_person_frame(entity: &Entity, now: Instant, origin: glam::DVec3, view: Vec3) -> Mat4 {
    use crate::emote::{Bone, FirstPerson, Target};
    let turn = Mat4::from_quat(first_person_turn(entity, now, view));
    let Some(playing) =
        (entity.emote.as_ref()).filter(|playing| playing.clip.first_person == FirstPerson::Head)
    else {
        return turn;
    };
    let emote = playing.pose(now);
    let (base, rotation) = crate::entity_pose::frame(entity, None, now, origin);
    // The player's model, from Java's coordinates with the neck at nought.
    let model = Mat4::from_translation(base)
        * Mat4::from_quat(rotation)
        * Mat4::from_scale(Vec3::new(-1., -1., 1.) * 0.9375 / 16.)
        * Mat4::from_translation(Vec3::new(0., -24., 0.));
    let head = emote.bone(Bone::Head);
    let pitch = head.rot.map_or(0., |[pitch, ..]| pitch * emote.weight);
    let shift = Vec3::from(head.pos.unwrap_or_default()) * emote.weight;
    let tilted = Mat4::from_translation(shift) * Mat4::from_rotation_x(pitch);
    let before_face = model * tilted.inverse() * model.inverse();
    // How much of what is held is out: all of it is raised, and nothing is for nothing.
    let out = emote
        .models
        .iter()
        .flat_map(|posed| &posed.pose.bones)
        .map(|bone| {
            let scale = bone.scale.unwrap_or([1.; 3]);
            scale.into_iter().fold(1., f32::min).max(0.)
        })
        .fold(0., f32::max);
    let (mesh, picks) = player_picks(entity, now, origin, None);
    let held: Vec<Vec3> = picks
        .iter()
        .filter(|pick| matches!(pick.target, Target::Model(_) | Target::ModelBone(..)))
        .flat_map(|pick| &mesh.vertices[pick.vertices.clone()])
        .map(|vertex| Vec3::from(vertex.position))
        .collect();
    if held.is_empty() {
        return turn * before_face;
    }
    let middle = held.iter().sum::<Vec3>() / held.len() as f32;
    let middle = before_face.transform_point3(middle);
    let ahead = rotation * Vec3::NEG_Z;
    let below = (-middle.y).atan2(middle.dot(ahead).max(0.05));
    let raise = (below - HELD_LOWEST).max(0.) * out;
    turn * Mat4::from_axis_angle(ahead.cross(Vec3::Y).normalize_or(Vec3::X), raise) * before_face
}

/// What a player sees of their own emote in first person, when its clip is one to see so
/// (`Clip::first_person`), about the eyes at `origin` and lit as the player is: the left
/// arm, or the right where the clip moves that alone, and the models it brings, where `first_person_frame` has them, or the body below
/// the head, where it is. Empty for any other clip, or none.
pub fn first_person_emote(
    entity: &Entity,
    terrain: Option<&crate::terrain::Terrain>,
    now: Instant,
    origin: glam::DVec3,
    view: Vec3,
    look: Option<crate::player_appearance::Look>,
) -> Mesh {
    use crate::emote::{Bone, FirstPerson, Target};
    let Some(clip) = entity
        .emote
        .as_ref()
        .map(|playing| &playing.clip)
        .filter(|clip| clip.first_person != FirstPerson::No)
    else {
        return Mesh::default();
    };
    let body = clip.first_person == FirstPerson::Body;
    let moved = |bone: Bone| {
        clip.tracks()
            .iter()
            .any(|track| track.target == Target::Bone(bone))
    };
    let (whole, picks) = player_picks(entity, now, origin, look);
    // The body stays where it is: only what is held in view turns with it.
    let turn = if body {
        Mat4::IDENTITY
    } else {
        first_person_frame(entity, now, origin, view)
    };
    let brightness = terrain.map_or(1., |terrain| {
        crate::lighting::entity_brightness(terrain, entity)
    });
    let mut mesh = Mesh::default();
    for pick in picks {
        let shown = match pick.target {
            // The eyes are in the head: all but it.
            Target::Bone(bone) if body => bone != Bone::Head,
            // The right hand is on the screen already, the game's own: an emote's right arm is
            // seen only where it is all the emote moves.
            Target::Bone(Bone::LeftArm) => moved(Bone::LeftArm),
            Target::Bone(Bone::RightArm) => moved(Bone::RightArm) && !moved(Bone::LeftArm),
            Target::Bone(_) => false,
            Target::Model(_) | Target::ModelBone(..) => true,
        };
        if !shown {
            continue;
        }
        // The vertices of one bone, with the faces drawn among them.
        let base = mesh.vertices.len() as u32;
        let (start, end) = (pick.vertices.start as u32, pick.vertices.end as u32);
        mesh.vertices
            .extend(whole.vertices[pick.vertices.clone()].iter().map(|vertex| {
                let mut vertex = *vertex;
                vertex.tint = vertex.tint.map(|c| c * brightness);
                vertex.position = turn
                    .transform_point3(Vec3::from(vertex.position))
                    .to_array();
                vertex
            }));
        mesh.indices.extend(
            whole
                .indices
                .chunks_exact(3)
                .filter(|face| face.iter().all(|index| (start..end).contains(index)))
                .flatten()
                .map(|index| index - start + base),
        );
    }
    mesh
}

/// Where in the world each emitter of the player's emote is just now, by its place in the
/// clip's `particles`, and the way its particles set off, in blocks a tick. The player is posed as it is drawn, into a mesh that is thrown away.
pub fn emote_emitters(
    entity: &Entity,
    terrain: Option<&crate::terrain::Terrain>,
    now: Instant,
) -> Vec<(usize, glam::DVec3, glam::DVec3)> {
    let origin = entity.transform(now).0;
    let (base, rotation) = crate::entity_pose::frame(entity, terrain, now, origin);
    let mut mesh = Mesh::default();
    let mut b = Builder {
        classic: entity.classic_walk,
        mesh: &mut mesh,
        base,
        rotation,
        scale: 1. / 16.,
        stretch: Vec3::ONE,
        material: player_material(None),
        tint: [1.; 3],
        angles: entity.model_angles(now),
        root: None,
        waist: None,
        picks: None,
        emitters: Some(Vec::new()),
    };
    biped(&mut b, entity, entity.swing_pair(now), false, false, now);
    b.emitters
        .take()
        .unwrap_or_default()
        .into_iter()
        .map(|(index, point, velocity)| (index, origin + point.as_dvec3(), velocity.as_dvec3()))
        .collect()
}

/// A player's body and its emote's models as the world draws them about `origin`, with which
/// vertices draw which bone: what the emote editor's mouse picks from.
pub fn player_picks(
    entity: &Entity,
    now: Instant,
    origin: glam::DVec3,
    look: Option<crate::player_appearance::Look>,
) -> (Mesh, Vec<Pick>) {
    let (base, rotation) = crate::entity_pose::frame(entity, None, now, origin);
    let mut mesh = Mesh::default();
    let mut b = Builder {
        classic: entity.classic_walk,
        mesh: &mut mesh,
        base,
        rotation,
        scale: 1. / 16.,
        stretch: Vec3::ONE,
        material: player_material(look),
        tint: [1.; 3],
        angles: entity.model_angles(now),
        root: None,
        waist: None,
        picks: Some(Vec::new()),
        emitters: None,
    };
    biped(&mut b, entity, entity.swing_pair(now), false, false, now);
    let picks = b.picks.take().unwrap_or_default();
    (mesh, picks)
}

/// GuiInventory's player: the player itself (`player`, walking, swinging, sneaking, riding,
/// hurt and holding its item as it is) turned toward the cursor, or a still stand-in.
pub fn portrait_with_fire(
    inventory: &crate::inventory::Inventory,
    look: Option<crate::player_appearance::Look>,
    pose: PortraitPose,
    burning: bool,
    player: Option<&Entity>,
) -> Mesh {
    let now = Instant::now();
    let mut entities = Entities::default();
    entities.update_local(
        "Local",
        crate::protocol::Pose {
            feet: glam::DVec3::ZERO,
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = player.unwrap_or(&entities.tracked[&0]);
    let mut mesh = Mesh::default();
    let mut b = Builder {
        classic: entity.classic_walk,
        mesh: &mut mesh,
        base: Vec3::ZERO,
        rotation: Quat::from_rotation_x(pose.pitch)
            * Quat::from_rotation_y(std::f32::consts::PI - pose.body_yaw),
        scale: 1. / 16.,
        stretch: Vec3::ONE,
        material: player_material(look),
        tint: [1.; 3],
        angles: ModelAngles {
            body_yaw: pose.body_yaw,
            head_turn: pose.head_turn,
            pitch: pose.pitch,
        },
        root: None,
        waist: None,
        picks: None,
        emitters: None,
    };
    biped(&mut b, entity, entity.swing_pair(now), false, false, now);
    held_equipment(&mut b, entity, now);
    armor(&mut b, &inventory.slots[5..9], entity, now);
    gui_relight(&mut mesh);
    // RenderLiving's hurt overlay.
    if entity.hurt(now) {
        for vertex in &mut mesh.vertices {
            if vertex.mode % crate::enchanting_table::GLINT == 3. || (vertex.mode == 15. && skin_layer(vertex.tile)) {
                vertex.mode += 64.;
            }
        }
    }
    if burning {
        let start = mesh.vertices.len();
        crate::visual_effects::entity_fire(&mut mesh, Vec3::ZERO, 0.6, 1.8, Vec3::NEG_Z);
        for vertex in &mut mesh.vertices[start..] {
            vertex.position = (Mat4::from_rotation_x(pose.pitch)
                .transform_point3(Vec3::from_array(vertex.position)))
            .to_array();
        }
    }
    mesh
}

/// One entity's model by itself, for a menu to show: about its own feet, turned by `view` and
/// lit as GuiInventory lights its player. It faces the viewer, who looks along -Z, when its
/// yaw and `view` are nothing. Empty when its texture has no layer to be drawn from this frame.
pub fn showcase(entity: &Entity, now: Instant, view: Quat) -> Mesh {
    let origin = entity.transform(now).0;
    let mut mesh = build_filtered(
        std::iter::once(entity),
        now,
        0.,
        None,
        origin,
        Vec3::NEG_Z,
        None,
    );
    for vertex in &mut mesh.vertices {
        vertex.position = (view * Vec3::from_array(vertex.position)).to_array();
    }
    gui_relight(&mut mesh);
    mesh
}

/// GuiInventory sets RenderHelper's lights turned 135° about Y, then turns back to draw, so
/// the player there is lit from another side than in the world. Each quad's normal comes
/// from its first triangle, as the builders found it.
fn gui_relight(mesh: &mut Mesh) {
    let turn = Quat::from_rotation_y((-135_f32).to_radians());
    for i in 0..mesh.indices.len() / 6 {
        let q = &mesh.indices[i * 6..i * 6 + 6];
        let p = |k: usize| Vec3::from_array(mesh.vertices[q[k] as usize].position);
        let normal = (p(1) - p(0)).cross(p(2) - p(0)).normalize_or_zero();
        let shade = crate::lighting::model_light(turn * normal);
        for k in 0..6 {
            let v = mesh.indices[i * 6 + k] as usize;
            mesh.vertices[v].shade = shade;
        }
    }
}

/// Draw local armor with the same world origin and animated pose as the body.
pub fn local_armor(
    entities: &Entities,
    inventory: &crate::inventory::Inventory,
    now: Instant,
    terrain: Option<&crate::terrain::Terrain>,
    origin: glam::DVec3,
) -> Mesh {
    let mut mesh = Mesh::default();
    if let Some(entity) = entities.tracked.get(&0)
        && matches!(entity.kind, Kind::Player(_))
    {
        let angles = entity.model_angles(now);
        let brightness = terrain.map_or(1., |t| crate::lighting::entity_brightness(t, entity));
        let (base, rotation) = crate::entity_pose::frame(entity, terrain, now, origin);
        let mut b = Builder {
            classic: entity.classic_walk,
            mesh: &mut mesh,
            base,
            rotation,
            scale: 0.9375 / 16.,
            stretch: Vec3::ONE,
            material: Material::Skin(Skin::Player),
            tint: [brightness; 3],
            angles,
            root: None,
            waist: None,
            picks: None,
            emitters: None,
        };
        armor(&mut b, &inventory.slots[5..9], entity, now);
    }
    mesh
}

#[cfg(test)]
pub(crate) fn cuboid_reference_mesh(case: &serde_json::Value) -> Mesh {
    let values = |key: &str| std::array::from_fn(|i| case[key][i].as_f64().unwrap() as f32);
    let mut part = Part::java(
        values("pivot"),
        values("min"),
        values("size"),
        std::array::from_fn(|i| case["texture"][i].as_u64().unwrap() as u8),
    );
    let [x, y, z] = values("angles");
    part = part
        .java_rotate(x, y, z)
        .inflate(case["inflation"].as_f64().unwrap() as f32);
    if case["mirror"].as_bool().unwrap() {
        part = part.mirror();
    }
    let mut mesh = Mesh::default();
    Builder {
        classic: false,
        mesh: &mut mesh,
        base: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: 1.,
        stretch: Vec3::ONE,
        material: Material::Skin(Skin::Player),
        tint: [1.; 3],
        angles: ModelAngles::default(),
        root: None,
        waist: None,
        picks: None,
        emitters: None,
    }
    .add(part);
    mesh
}

pub fn preview() -> (crate::terrain::Terrain, Entities) {
    use crate::entities::{Metadata, Update};
    use std::sync::Arc;
    let mut terrain = crate::terrain::Terrain::empty();
    let mut chunk = crate::chunk::Chunk::new();
    for x in 0..16 {
        for z in 0..16 {
            Arc::make_mut(&mut chunk).set_block(glam::IVec3::new(x, 0, z), crate::block::GRASS, 0);
        }
    }
    terrain.chunks.insert((0, 0), chunk);
    terrain.target = Vec3::new(8., 1., 8.);
    terrain.width = 16.;
    let mut entities = Entities::default();
    let now = Instant::now();
    for (index, id) in [90, 92, 91, 93, 95, 50, 54, 51, 52, 55, 94, 0]
        .into_iter()
        .enumerate()
    {
        let mut metadata = Metadata::new();
        metadata.insert(
            16,
            if id == 55 {
                2
            } else if id == 91 {
                14
            } else {
                0
            },
        );
        let position = glam::DVec3::new(
            2. + (index % 4) as f64 * 3.5,
            if id == 94 { 2.5 } else { 1. },
            2. + (index / 4) as f64 * 5.,
        );
        let kind = if id == 0 {
            Kind::Player("Preview".into())
        } else {
            Kind::Mob(id)
        };
        entities
            .apply(
                Update::Spawn {
                    id: index as i32,
                    kind,
                    position,
                    yaw: 0.,
                    pitch: 0.,
                    metadata,
                },
                now,
            )
            .unwrap();
    }
    // The pets (`pet`): a cat of each coat, one of them sitting and one young.
    for (index, coat) in crate::pet::Coat::MOJANG.into_iter().enumerate() {
        let metadata = Metadata::from([
            (12, u8::from(index == 2)),
            (16, 4 | u8::from(index == 1)),
            (18, coat as u8),
        ]);
        entities
            .apply(
                Update::Spawn {
                    id: 12 + index as i32,
                    kind: Kind::Mob(crate::pet::CAT),
                    position: glam::DVec3::new(3.75 + index as f64 * 3.5, 1., 14.5),
                    yaw: 0.,
                    pitch: 0.,
                    metadata,
                },
                now,
            )
            .unwrap();
    }
    // And the young of the farm animals a pet can be.
    for (index, id) in [90, 91, 92, 93].into_iter().enumerate() {
        entities
            .apply(
                Update::Spawn {
                    id: 16 + index as i32,
                    kind: Kind::Mob(id),
                    position: glam::DVec3::new(3.75 + index as f64 * 3.5, 1., 9.5),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(12, 1)]),
                },
                now,
            )
            .unwrap();
    }
    // The Aether's animals, the two that fly in the air.
    for (index, (id, height)) in [(157, 2.5), (158, 2.5), (159, 1.), (160, 1.)]
        .into_iter()
        .enumerate()
    {
        entities
            .apply(
                Update::Spawn {
                    id: 22 + index as i32,
                    kind: Kind::Mob(id),
                    position: glam::DVec3::new(5.5 + index as f64 * 3., height, 4.5),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::new(),
                },
                now,
            )
            .unwrap();
    }
    // And the mini ghast, grown and young, in the air as it keeps.
    for (index, young) in [0, 1].into_iter().enumerate() {
        entities
            .apply(
                Update::Spawn {
                    id: 20 + index as i32,
                    kind: Kind::Mob(crate::pet::MINI_GHAST),
                    position: glam::DVec3::new(0.75, 2.5, 12. - index as f64 * 2.5),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(12, young)]),
                },
                now,
            )
            .unwrap();
    }
    // The parrots, one of each plumage in the air, and one of them dancing on the ground.
    for index in 0..6_u8 {
        let dancing = index == 5;
        entities
            .apply(
                Update::Spawn {
                    id: 60 + i32::from(index),
                    kind: Kind::Mob(crate::pet::PARROT),
                    position: glam::DVec3::new(
                        2.5 + f64::from(index) * 1.4,
                        if dancing { 1. } else { 2.2 },
                        3.,
                    ),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(16, u8::from(dancing)), (18, index % 5)]),
                },
                now,
            )
            .unwrap();
    }
    // The mini player, Herobrine and the enderman, each grown and young.
    for (index, (kind, young)) in [
        (crate::pet::MINI_PLAYER, 0),
        (crate::pet::MINI_PLAYER, 1),
        (crate::pet::HEROBRINE, 0),
        (crate::pet::HEROBRINE, 1),
        (crate::pet::ENDERMAN, 0),
        (crate::pet::ENDERMAN, 1),
    ]
    .into_iter()
    .enumerate()
    {
        entities
            .apply(
                Update::Spawn {
                    id: 50 + index as i32,
                    kind: Kind::Mob(kind),
                    position: glam::DVec3::new(3.5 + index as f64 * 1.5, 1., 6.5),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(12, young)]),
                },
                now,
            )
            .unwrap();
    }
    // The rabbits, one of each fur, and a young one.
    for index in 0..9_u8 {
        entities
            .apply(
                Update::Spawn {
                    id: 40 + i32::from(index),
                    kind: Kind::Mob(crate::pet::RABBIT),
                    position: glam::DVec3::new(2.5 + f64::from(index) * 1.4, 1., 12.),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(12, u8::from(index == 8)), (18, index % 8)]),
                },
                now,
            )
            .unwrap();
    }
    // And the dragons, the ender dragon and the red one, each grown and young.
    for (index, (kind, young)) in [
        (crate::pet::ENDER_DRAGON, 0),
        (crate::pet::RED_DRAGON, 0),
        (crate::pet::ENDER_DRAGON, 1),
        (crate::pet::RED_DRAGON, 1),
    ]
    .into_iter()
    .enumerate()
    {
        entities
            .apply(
                Update::Spawn {
                    id: 30 + index as i32,
                    kind: Kind::Mob(kind),
                    position: glam::DVec3::new(4.5 + index as f64 * 3., 3.6, 12.),
                    yaw: 0.,
                    pitch: 0.,
                    metadata: Metadata::from([(12, young)]),
                },
                now,
            )
            .unwrap();
    }
    (terrain, entities)
}

mod dog;
mod dragon;
mod end;
pub(crate) use end::{BARE, CLEAR};
mod ghast;
mod late;
mod models;
mod parrot;
mod props;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use props::rest_faces;
mod upright;
use models::{aether, biped, biped_pose, cat, chicken, creeper, quadruped, rabbit, spider, wolf};
#[cfg(test)]
use models::{classic_idle, classic_pose};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod late_use_tests;
