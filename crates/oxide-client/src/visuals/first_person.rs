//! Camera-local hand rendering. Empty-hand transforms follow local ra.class.
use crate::{
    assets::Skin,
    entity_mesh::skin_rectangle,
    hud::item_tile,
    inventory::ItemStack,
    mesh::{self, Mesh, Vertex},
};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;

pub struct FirstPerson {
    swing: crate::swing::Swing,
    clicks: crate::swing::Clicks,
    attacking: bool,
    missed_target: bool,
    tick_accumulator: f64,
    equipped: Option<ItemStack>,
    /// Hotbar slot the shown stack came from: stands in for Java's object identity.
    render_slot: Option<u8>,
    equipped_slot: u8,
    slot: u8,
    equip: f32,
    previous_equip: f32,
    /// EntityPlayer.getItemIcon: a rod with its hook out shows the cast icon.
    pub cast: bool,
    /// EntityPlayer.itemInUse: a sword held up, food at the mouth or a bow being drawn.
    pub using: Option<crate::item_use::Shown>,
}
impl Default for FirstPerson {
    fn default() -> Self {
        Self {
            swing: Default::default(),
            clicks: Default::default(),
            attacking: false,
            missed_target: false,
            tick_accumulator: 0.,
            equipped: None,
            render_slot: None,
            equipped_slot: 0,
            slot: 0,
            equip: 0.,
            previous_equip: 0.,
            cast: false,
            using: None,
        }
    }
}

impl FirstPerson {
    pub fn attack(&mut self) -> bool {
        self.clicks.note_click();
        self.swing.start();
        true
    }
    pub fn left_click(&mut self, miss: bool) -> bool {
        self.clicks.left_click(miss)
    }
    /// Ticks more or fewer a swing of the arm takes (`Effects::swing`).
    pub fn set_drag(&mut self, ticks: i16) {
        self.swing.drag = ticks;
    }
    pub fn note_use(&mut self) {
        self.clicks.note_click();
    }
    pub fn can_mine(&self) -> bool {
        self.clicks.can_mine()
    }
    pub fn select_slot(&mut self, slot: u8) {
        self.slot = slot;
    }
    pub fn set_attack_input(&mut self, held: bool, miss: bool) {
        self.attacking = held;
        self.missed_target = miss;
    }
    pub fn placement_consumed(&mut self) {
        // Minecraft resets equippedProgress before this tick's equipped-item update.
        self.equip = 0.;
        self.previous_equip = 0.;
    }

    pub fn advance(
        &mut self,
        seconds: f32,
        _position: Vec3,
        _walking: bool,
        held: Option<ItemStack>,
    ) -> u8 {
        let dt = seconds.clamp(0., 0.25);
        let mut repeated = 0;
        self.tick_accumulator += f64::from(dt);
        while self.tick_accumulator + 1e-9 >= 0.05 {
            self.tick_accumulator = (self.tick_accumulator - 0.05).max(0.);
            if self.clicks.tick(self.attacking, self.missed_target) {
                self.swing.start();
                repeated += 1;
            }
            self.swing.tick();
            self.previous_equip = self.equip;
            // ItemRenderer.updateEquippedItem. A same-id stack in another slot is
            // adopted for one tick, then the unchanged equippedItemSlot lowers it.
            let same_object = self.render_slot == Some(self.slot)
                && matches!((self.equipped, held), (Some(a), Some(b)) if a.id == b.id);
            if same_object {
                self.equipped = held;
            }
            let mut same = self.equipped_slot == self.slot && same_object
                || self.equipped.is_none() && held.is_none();
            if !same_object
                && let (Some(a), Some(b)) = (self.equipped, held)
                && a.id == b.id
                && a.damage == b.damage
            {
                self.equipped = held;
                self.render_slot = Some(self.slot);
                same = true;
            }
            let target = if same { 1. } else { 0. };
            self.equip += (target - self.equip).clamp(-0.4, 0.4);
            if self.equip < 0.1 {
                self.equipped = held;
                self.render_slot = Some(self.slot);
                self.equipped_slot = self.slot;
            }
        }
        repeated
    }

    #[cfg(test)]
    pub fn build(&self) -> Mesh {
        self.build_with_model(false, false, [[16; 2]; 2])
    }

    /// The hand's mesh: what it holds, or the bare arm. `slim` is a three pixel arm; `modern`
    /// a skin with a second layer, whose sleeve is drawn over the arm.
    pub fn build_with_model(&self, slim: bool, modern: bool, sprite_sizes: [[u32; 2]; 2]) -> Mesh {
        let mut mesh = Mesh::default();
        let progress = self.swing_progress();
        let equip = self.previous_equip
            + (self.equip - self.previous_equip) * (self.tick_accumulator / 0.05) as f32;
        if let Some(stack) = self.equipped {
            let transform = held_using(self.using, stack.id, progress, equip)
                * if crate::equipment::rotates_in_first_person(stack.id) {
                    Mat4::from_rotation_y(std::f32::consts::PI)
                } else {
                    Mat4::IDENTITY
                };
            if stack.id != 0 && crate::special_blocks::stack_in_3d(stack.id, stack.damage) {
                let id = stack.id as u8;
                if let Some(shape) = crate::special_blocks::stack_shape(stack.id, stack.damage) {
                    let mut shape = shape.clone();
                    for v in &mut shape.vertices {
                        v.position = transform
                            .transform_point3(Vec3::from_array(v.position) - Vec3::splat(0.5))
                            .to_array();
                    }
                    mesh.append(shape);
                } else {
                    crate::object_mesh::block_cube(
                        &mut mesh,
                        id,
                        stack.damage as u8,
                        transform,
                        1.,
                    );
                }
            } else {
                let drawn = self.using.and_then(|using| using.picture(stack));
                let (tile, mode, tint) = if let Some(tile) = drawn {
                    (tile, 0., [1.; 3])
                } else if let Some(tile) = item_tile(stack) {
                    let cast = self.cast && stack.id == 346;
                    (tile + if cast { 16 } else { 0 }, 6., [1.; 3])
                } else if let Some(tile) = crate::hud::terrain_item_tile(stack) {
                    (tile, 0., [1.; 3])
                } else if let Some((tile, tint)) = mesh::plant(stack.id as u8, stack.damage as u8) {
                    (tile, 0., tint)
                } else {
                    let (tile, tint, mode) =
                        mesh::material(stack.id as u8, stack.damage as u8, &mesh::FACES[5]);
                    (u32::from(tile), mode, tint)
                };
                let transform = transform
                    * Mat4::from_translation(Vec3::new(0., -0.3, 0.))
                    * Mat4::from_scale(Vec3::splat(1.5))
                    * Mat4::from_rotation_y(50_f32.to_radians())
                    * Mat4::from_rotation_z(-25_f32.to_radians())
                    * Mat4::from_translation(Vec3::new(-15. / 16., -1. / 16., 0.));
                let tex = |x: f32, y: f32| {
                    if mode == 6. {
                        [
                            (tile % 16) as f32 / 16. + x / 16.,
                            (tile / 16) as f32 / 16. + y / 16.,
                        ]
                    } else {
                        [x, y]
                    }
                };
                for face in [
                    (
                        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
                        [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
                    ),
                    (
                        [
                            [0., 1., -1. / 16.],
                            [1., 1., -1. / 16.],
                            [1., 0., -1. / 16.],
                            [0., 0., -1. / 16.],
                        ],
                        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
                    ),
                ] {
                    add_face(
                        &mut mesh,
                        transform,
                        face.0.map(Vec3::from_array),
                        face.1.map(|[x, y]| tex(x, y)),
                        tile,
                        mode,
                        tint,
                        1.,
                    );
                }
                // One strip per native sprite pixel keeps HD silhouettes closed.
                // Array upscaling for unrelated UI layers must not add strips.
                let size = sprite_sizes[usize::from(mode != 6.)];
                for (axis, &pixels) in size.iter().enumerate() {
                    for i in 0..pixels {
                        let p = i as f32 / pixels as f32;
                        let q = (i + 1) as f32 / pixels as f32;
                        let t = 1. - (i as f32 + 0.5) / pixels as f32;
                        let faces = [
                            (
                                [
                                    [p, 0., -1. / 16.],
                                    [p, 0., 0.],
                                    [p, 1., 0.],
                                    [p, 1., -1. / 16.],
                                ],
                                [[t, 1.], [t, 1.], [t, 0.], [t, 0.]],
                            ),
                            (
                                [
                                    [q, 1., -1. / 16.],
                                    [q, 1., 0.],
                                    [q, 0., 0.],
                                    [q, 0., -1. / 16.],
                                ],
                                [[t, 0.], [t, 0.], [t, 1.], [t, 1.]],
                            ),
                            (
                                [
                                    [0., q, 0.],
                                    [1., q, 0.],
                                    [1., q, -1. / 16.],
                                    [0., q, -1. / 16.],
                                ],
                                [[1., t], [0., t], [0., t], [1., t]],
                            ),
                            (
                                [
                                    [1., p, 0.],
                                    [0., p, 0.],
                                    [0., p, -1. / 16.],
                                    [1., p, -1. / 16.],
                                ],
                                [[0., t], [1., t], [1., t], [0., t]],
                            ),
                        ];
                        for &(corners, uv) in &faces[axis * 2..axis * 2 + 2] {
                            add_face(
                                &mut mesh,
                                transform,
                                corners.map(Vec3::from_array),
                                uv.map(|[x, y]| tex(x, y)),
                                tile,
                                mode,
                                tint,
                                0.8,
                            );
                        }
                    }
                }
                crate::enchanting_table::glint(&mut mesh, 0, stack);
            }
            return mesh;
        }
        let transform = arm_transform(progress, equip);
        let arm_pose = Mat4::from_translation(Vec3::new(-5., 2., 0.)) * Mat4::from_rotation_z(0.1);
        // The arm, and over it the sleeve of a skin that has one: the same box from the skin's
        // second layer, a quarter of a pixel out, as the world's player wears it.
        let sleeve = modern.then_some(([40, 32], 0.25));
        for (texture, inflation) in std::iter::once(([40, 16], 0.)).chain(sleeve) {
            for face in crate::model_box::cuboid(
                Vec3::new(if slim { -2. } else { -3. }, -2., -2.),
                Vec3::new(if slim { 3. } else { 4. }, 12., 4.),
                texture,
                inflation,
                false,
            ) {
                let corners = face.corners.map(|p| arm_pose.transform_point3(p) / 16.);
                let normal = (corners[1] - corners[0])
                    .cross(corners[2] - corners[0])
                    .normalize();
                let shade = normal.y.max(0.)
                    + (-normal.y).max(0.) * 0.5
                    + normal.x.abs() * 0.6
                    + normal.z.abs() * 0.8;
                add_face(
                    &mut mesh,
                    transform,
                    corners,
                    face.uv,
                    skin_rectangle(Skin::Player, face.rect),
                    3.,
                    [1.; 3],
                    shade.min(1.),
                );
            }
        }
        mesh
    }
    pub fn swing_progress(&self) -> f32 {
        self.swing.sample((self.tick_accumulator / 0.05) as f32)
    }
}

#[cfg(test)]
fn held_transform(progress: f32, equip: f32) -> Mat4 {
    swing_away(progress) * held_rest(progress, equip)
}
/// Where the hand has item `id`, with what is in use, if anything is. That is what the hand
/// shows but for the ticks it takes to lower another.
pub(crate) fn held_using(
    using: Option<crate::item_use::Shown>,
    id: u16,
    progress: f32,
    equip: f32,
) -> Mat4 {
    let Some(using) = using else {
        return swing_away(progress) * held_rest(progress, equip);
    };
    if using.item.id != id {
        return held_rest(progress, equip);
    }
    using.at_mouth() * held_rest(progress, equip) * using.in_hand()
}
/// How far a swing carries what is held, which it does not while an item is in use.
fn swing_away(progress: f32) -> Mat4 {
    let sin = crate::entities::animation_sin;
    let root = sin(progress.sqrt() * PI);
    Mat4::from_translation(Vec3::new(
        -root * 0.4,
        sin(progress.sqrt() * PI * 2.) * 0.2,
        -sin(progress * PI) * 0.2,
    ))
}
/// Where the hand holds an item, and how a swing turns it there.
fn held_rest(progress: f32, equip: f32) -> Mat4 {
    let sin = crate::entities::animation_sin;
    let root = sin(progress.sqrt() * PI);
    Mat4::from_translation(Vec3::new(
        0.7 * 0.8,
        -0.65 * 0.8 - (1. - equip) * 0.6,
        -0.9 * 0.8,
    )) * Mat4::from_rotation_y(45_f32.to_radians())
        * Mat4::from_rotation_y((-sin(progress * progress * PI) * 20.).to_radians())
        * Mat4::from_rotation_z((-root * 20.).to_radians())
        * Mat4::from_rotation_x((-root * 80.).to_radians())
        * Mat4::from_scale(Vec3::splat(0.4))
}
fn arm_transform(progress: f32, equip: f32) -> Mat4 {
    let sin = crate::entities::animation_sin;
    let root = sin(progress.sqrt() * PI);
    Mat4::from_translation(Vec3::new(
        -root * 0.3,
        sin(progress.sqrt() * PI * 2.) * 0.4,
        -sin(progress * PI) * 0.4,
    )) * Mat4::from_translation(Vec3::new(
        0.8 * 0.8,
        -0.75 * 0.8 - (1. - equip) * 0.6,
        -0.9 * 0.8,
    )) * Mat4::from_rotation_y(45_f32.to_radians())
        * Mat4::from_rotation_y((root * 70.).to_radians())
        * Mat4::from_rotation_z((-sin(progress * progress * PI) * 20.).to_radians())
        * Mat4::from_translation(Vec3::new(-1., 3.6, 3.5))
        * Mat4::from_rotation_z(120_f32.to_radians())
        * Mat4::from_rotation_x(200_f32.to_radians())
        * Mat4::from_rotation_y(-135_f32.to_radians())
        * Mat4::from_translation(Vec3::new(5.6, 0., 0.))
}

#[allow(clippy::too_many_arguments)]
fn add_face(
    mesh: &mut Mesh,
    transform: Mat4,
    corners: [Vec3; 4],
    uv: [[f32; 2]; 4],
    tile: u32,
    mode: f32,
    tint: [f32; 3],
    shade: f32,
) {
    let base = mesh.vertices.len() as u32;
    for (corner, uv) in corners.into_iter().zip(uv) {
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: transform.transform_point3(corner).to_array(),
            uv,
            tint,
            shade,
            mode,
            tile,
        });
    }
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[cfg(test)]
mod tests;
