use glam::{DVec2, Mat4, Vec3};
use std::time::Duration;

use crate::protocol::Pose;
use crate::terrain::Terrain;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Perspective {
    #[default]
    FirstPerson,
    Rear,
    Front,
}

#[cfg(test)]
mod tests;

impl Perspective {
    pub fn next(self) -> Self {
        match self {
            Self::FirstPerson => Self::Rear,
            Self::Rear => Self::Front,
            Self::Front => Self::FirstPerson,
        }
    }
}

/// Where the 360 camera looks: all the way round the player, over the top of them and under,
/// whichever way they face. Angles are the camera's own, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    yaw: f32,
    pitch: f32,
}

impl Orbit {
    /// Turns by the mouse's counts, as `Camera::look` does, but without its stop at straight
    /// up and down.
    pub fn look(&mut self, dx: f64, dy: f64) {
        use std::f32::consts::{PI, TAU};
        // Past the top the view is upside down: the mouse still turns what is seen its way.
        let side = if self.pitch.cos() < 0. { -1. } else { 1. };
        self.yaw = (self.yaw + dx as f32 * LOOK_STEP * side).rem_euclid(TAU);
        self.pitch = (self.pitch - dy as f32 * LOOK_STEP + PI).rem_euclid(TAU) - PI;
    }
}

// Default GameSettings sensitivity 0.5: (0.5*0.6+0.2)^3*8 = 1.
// Entity.func_346_d applies 0.15 degrees per scaled mouse count.
const LOOK_STEP: f32 = 0.15 * (std::f32::consts::PI / 180.);

pub(crate) const WORLD_NEAR: f32 = 0.05;
pub(crate) const WORLD_FAR: f32 = 1200.;
const MIN_ZOOM: u8 = 2;
const MAX_ZOOM: u8 = 10;

#[derive(Clone, Copy, Default)]
pub struct MouseSmoothing {
    remaining: DVec2,
}

impl MouseSmoothing {
    pub fn push(&mut self, motion: DVec2) {
        self.remaining += motion;
    }

    pub fn step(&mut self, elapsed: Duration) -> DVec2 {
        // Apply pending motion at the same rate at any frame cap.
        let fraction = -(-elapsed.as_secs_f64() / 0.045).exp_m1();
        let motion = self.remaining * fraction;
        self.remaining -= motion;
        motion
    }
}

/// What mods make of the view (`oxide.camera.set` and `shake`), all of them together.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewChange {
    /// How wide the view is beside the player's own field of view.
    pub fov: f32,
    /// Degrees added to where the camera looks, as the server counts them.
    pub yaw: f32,
    pub pitch: f32,
    /// Degrees the view is tilted by, clockwise.
    pub roll: f32,
    /// Blocks to the right, up and forward of where the camera would be.
    pub offset: [f32; 3],
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for ViewChange {
    fn default() -> Self {
        Self {
            fov: 1.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
            offset: [0.; 3],
        }
    }
}

#[derive(Clone)]
pub struct Camera {
    pub position: Vec3,
    // Low component retained when the world position is rounded for GPU use.
    position_low: Vec3,
    yaw: f32,
    pitch: f32,
    view_effect: Mat4,
    damage_effect: Mat4,
    portal_effect: Mat4,
    fov: f32,
    base_fov: f32,
    hand_fov: f32,
    base_hand_fov: f32,
    zoom: u8,
    zoom_level: u8,
    sneak_offset: f32,
    /// The far plane: `WORLD_FAR`, or further while a mod has far land drawn.
    far: f32,
    /// The tilt mods give the view, in radians.
    roll: f32,
}

impl Camera {
    pub fn new(terrain: &Terrain) -> Self {
        let distance = terrain.width.max(32.);
        let position = terrain.target + Vec3::new(distance * 0.75, distance * 0.5, distance * 0.95);
        let direction = (terrain.target - position).normalize();
        let yaw = direction.z.atan2(direction.x);
        let pitch = direction.y.asin();
        Self {
            position,
            position_low: Vec3::ZERO,
            yaw,
            pitch,
            view_effect: Mat4::IDENTITY,
            damage_effect: Mat4::IDENTITY,
            portal_effect: Mat4::IDENTITY,
            fov: 70.,
            base_fov: 70.,
            hand_fov: 70.,
            base_hand_fov: 70.,
            zoom: 1,
            zoom_level: MAX_ZOOM,
            sneak_offset: 0.,
            far: WORLD_FAR,
            roll: 0.,
        }
    }

    /// Has this frame's view as the mods would have it. It is the view alone: where the
    /// player looks and what they reach stay as they are. The camera is not moved into a
    /// block, so it sees no more than from where it was.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn change(&mut self, change: &ViewChange, terrain: Option<&Terrain>) {
        if *change == ViewChange::default() {
            return;
        }
        if change.fov != 1. {
            self.fov = (self.fov * change.fov).clamp(5., 160.);
        }
        self.yaw += change.yaw.to_radians();
        // The 360 camera may be past straight up or down already.
        let limit = self.pitch.abs().max(std::f32::consts::FRAC_PI_2);
        self.pitch = (self.pitch - change.pitch.to_radians()).clamp(-limit, limit);
        self.roll = change.roll.to_radians();
        let [right, up, ahead] = change.offset;
        if change.offset == [0.; 3] {
            return;
        }
        let forward = self.forward().as_dvec3();
        let side = glam::DVec3::new(-f64::from(self.yaw.sin()), 0., f64::from(self.yaw.cos()));
        let moved =
            side * f64::from(right) + glam::DVec3::Y * f64::from(up) + forward * f64::from(ahead);
        let length = moved.length();
        if length < 1e-6 {
            return;
        }
        let eye = self.precise_position();
        // A little short of a block it meets, as the near plane is wide.
        let reach = terrain
            .and_then(|terrain| {
                crate::targeting::trace(terrain, eye, eye + moved * (1. + 0.2 / length), false)
            })
            .map_or(length, |hit| (hit.distance - 0.2).clamp(0., length));
        self.set_position(eye + moved / length * reach);
    }

    pub fn precise_position(&self) -> glam::DVec3 {
        self.position.as_dvec3() + self.position_low.as_dvec3()
    }

    pub fn set_position(&mut self, position: glam::DVec3) {
        self.position = position.as_vec3();
        self.position_low = (position - self.position.as_dvec3()).as_vec3();
    }

    /// How far the camera sees, in blocks: no nearer than `WORLD_FAR`.
    pub fn set_far(&mut self, far: f32) {
        self.far = far.max(WORLD_FAR);
    }

    pub fn position_low(&self) -> Vec3 {
        self.position_low
    }

    // Entity.ySize: posY, so the eye (view and pick ray), sits this much lower, 0.08 while
    // sneaking and more just after a step up.
    pub fn set_eye_dip(&mut self, dip: f32) {
        self.sneak_offset = dip;
    }

    /// The pick ray origin: the eye, lowered while sneaking like the view.
    pub fn eye(&self) -> glam::DVec3 {
        self.precise_position() - glam::DVec3::Y * f64::from(self.sneak_offset)
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        )
    }

    /// A render-only camera: movement and outgoing poses keep using the player's
    /// eye and look direction, and picking uses `eye()`, including in the front view.
    pub fn view(&self, perspective: Perspective, terrain: Option<&Terrain>) -> Self {
        let mut view = self.clone();
        view.set_position(self.eye());
        if perspective == Perspective::FirstPerson {
            // EntityRenderer.orientCamera: glTranslatef(0, 0, -0.1) pushes the world away, so
            // the camera sits 0.1 behind the eye (third person uses the same sign for its 4).
            view.set_position(view.precise_position() - self.forward().as_dvec3() * 0.1);
            return view;
        }
        let direction = self.forward()
            * if perspective == Perspective::Front {
                1.
            } else {
                -1.
            };
        let mut distance = 4_f64;
        let eye = self.precise_position();
        // EntityRenderer.orientCamera: eight 0.1-block corner probes. Preserve
        // its extra X endpoint offset (var21 + var23) from the Beta source.
        if let Some(terrain) = terrain {
            for corner in 0..8 {
                let (start, end) = self.obstruction_ray(perspective, corner);
                let ray = end - start;
                let length = ray.length();
                let min = start.min(end).floor().as_ivec3();
                let max = start.max(end).floor().as_ivec3();
                let mut nearest = length;
                for x in min.x..=max.x {
                    for y in min.y.max(0)..=max.y.min(127) {
                        for z in min.z..=max.z {
                            let pos = glam::IVec3::new(x, y, z);
                            let (id, meta) = terrain.block_state(pos);
                            if let Some(bounds) = crate::targeting::selection(pos, id, meta)
                                && let Some((hit, _)) =
                                    crate::targeting::ray_box(start, ray / length, bounds, length)
                                && hit < nearest
                            {
                                nearest = hit;
                            }
                        }
                    }
                }
                if nearest < length {
                    distance = distance.min((start + ray / length * nearest - eye).length());
                }
            }
        }
        view.set_position(view.precise_position() + direction.as_dvec3() * distance);
        if perspective == Perspective::Front {
            view.yaw += std::f32::consts::PI;
            view.pitch = -view.pitch;
        }
        view
    }

    /// The 360 camera as it is turned on: looking the way the player's own view did.
    pub fn orbit(&self, perspective: Perspective) -> Orbit {
        let mut orbit = Orbit {
            yaw: self.yaw,
            pitch: self.pitch,
        };
        if perspective == Perspective::Front {
            orbit.yaw += std::f32::consts::PI;
            orbit.pitch = -orbit.pitch;
        }
        orbit
    }

    /// The 360 camera's view, as render-only as `view`: as far from the eye as the rear view
    /// and stopped by the same blocks, but behind where `orbit` looks.
    pub fn orbit_view(&self, orbit: Orbit, terrain: Option<&Terrain>) -> Self {
        let mut turned = self.clone();
        turned.yaw = orbit.yaw;
        turned.pitch = orbit.pitch;
        turned.view(Perspective::Rear, terrain)
    }

    pub fn sleeping_view(&self, terrain: &Terrain, bed: glam::IVec3) -> Self {
        let mut view = self.clone();
        // yOffset=.2: T(.3) R_y(direction*90) T(-.42) around sleep pos.
        view.set_position(crate::entity_pose::bed_position(terrain, bed) + glam::DVec3::Y * 0.12);
        view.yaw = f32::from(terrain.block_state(bed).1 & 3) * std::f32::consts::FRAC_PI_2
            - std::f32::consts::FRAC_PI_2;
        view.pitch = 0.;
        view.view_effect = Mat4::IDENTITY;
        view
    }

    fn obstruction_ray(&self, perspective: Perspective, corner: i32) -> (glam::DVec3, glam::DVec3) {
        let yaw = self.yaw - std::f32::consts::FRAC_PI_2;
        let pitch = -self.pitch;
        let forward = glam::DVec3::new(
            f64::from(-crate::entities::animation_sin(yaw) * crate::entities::animation_cos(pitch)),
            f64::from(-crate::entities::animation_sin(pitch)),
            f64::from(crate::entities::animation_cos(yaw) * crate::entities::animation_cos(pitch)),
        );
        let offset = glam::DVec3::new(
            f64::from(((corner & 1) * 2 - 1) as f32 * 0.1),
            f64::from((((corner >> 1) & 1) * 2 - 1) as f32 * 0.1),
            f64::from((((corner >> 2) & 1) * 2 - 1) as f32 * 0.1),
        );
        let eye = self.precise_position();
        let sign = if perspective == Perspective::Front {
            1.
        } else {
            -1.
        };
        (
            eye + offset,
            eye + forward * (4. * sign) + offset + glam::DVec3::X * offset.z,
        )
    }

    pub fn look(&mut self, dx: f64, dy: f64) {
        self.yaw += dx as f32 * LOOK_STEP;
        self.pitch = (self.pitch - dy as f32 * LOOK_STEP)
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    }

    pub fn disable_bobbing(&mut self) {
        self.view_effect = Mat4::IDENTITY;
    }

    /// Turns the view by Java yaw and pitch degrees.
    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw.to_radians();
        self.pitch = (self.pitch - pitch.to_radians())
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    }
    pub fn stereo_eye(&self, offset: f32) -> Self {
        let mut eye = self.clone();
        // The view's right by its yaw alone, so that it holds upside down (`Orbit`) too.
        let right = Vec3::new(-self.yaw.sin(), 0., self.yaw.cos());
        eye.set_position(self.precise_position() + right.as_dvec3() * f64::from(offset));
        eye
    }

    pub fn look_at(&mut self, position: Vec3, target: Vec3) {
        self.set_position(position.as_dvec3());
        let direction = (target - position).normalize();
        self.yaw = direction.z.atan2(direction.x);
        self.pitch = direction.y.asin();
    }

    pub fn set_remote(&mut self, pose: Pose) {
        self.set_position(pose.feet + glam::DVec3::Y * 1.62);
        self.yaw = pose.yaw.to_radians() + std::f32::consts::FRAC_PI_2;
        self.pitch = (-pose.pitch.to_radians())
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    }

    pub fn network_pose(&self) -> Pose {
        Pose {
            feet: self.precise_position() - glam::DVec3::Y * 1.62,
            yaw: (self.yaw - std::f32::consts::FRAC_PI_2)
                .to_degrees()
                .rem_euclid(360.),
            pitch: -self.pitch.to_degrees(),
        }
    }

    pub fn set_player_effects(&mut self, player: &crate::player::Player, active: bool) {
        self.fov = self.base_fov - if active && player.submerged { 10. } else { 0. };
        self.hand_fov = self.base_hand_fov - if active && player.submerged { 10. } else { 0. };
        self.view_effect = if active {
            player.view_bobbing()
        } else {
            Mat4::IDENTITY
        };
    }

    pub fn hand_view_effect(&self) -> Mat4 {
        self.damage_effect * self.view_effect
    }

    /// EntityRenderer.setupCameraTransform's portal wobble: the view squeezed sideways along an
    /// axis turning 20 degrees a tick, after the bobbing and before the camera turns.
    pub fn set_portal(&mut self, amount: f32, ticks: f32) {
        self.portal_effect = if amount > 0. {
            let mut squeeze = 5. / (amount * amount + 5.) - amount * 0.04;
            squeeze *= squeeze;
            let axis = Vec3::new(0., 1., 1.).normalize();
            let angle = (ticks * 20.).to_radians();
            Mat4::from_axis_angle(axis, angle)
                * Mat4::from_scale(Vec3::new(1. / squeeze, 1., 1.))
                * Mat4::from_axis_angle(axis, -angle)
        } else {
            Mat4::IDENTITY
        };
    }
    #[cfg(test)]
    pub fn fov_degrees(&self) -> f32 {
        self.fov
    }
    pub fn hand_fov_degrees(&self) -> f32 {
        self.hand_fov
    }
    pub fn set_hand_fov(&mut self, degrees: f32) {
        self.base_hand_fov = degrees.clamp(30., 110.);
        self.hand_fov = self.base_hand_fov;
    }
    pub fn set_fov(&mut self, degrees: f32) {
        self.base_fov = degrees.clamp(30., 110.);
        self.fov = self.base_fov;
    }
    pub fn advance_zoom(&mut self, held: bool) {
        // ZoomHandler: add one magnification step per frame.
        self.zoom = if held {
            (self.zoom + 1).min(self.zoom_level)
        } else {
            1
        };
    }
    pub fn scroll_zoom(&mut self, steps: i32) {
        self.zoom_level = i32::from(self.zoom_level)
            .saturating_add(steps)
            .clamp(i32::from(MIN_ZOOM), i32::from(MAX_ZOOM)) as u8;
        self.zoom = self.zoom_level;
    }
    /// How many times the view is magnified once the zoom key has been held for a moment:
    /// 1 when it is not.
    pub fn zoom_times(&self) -> u8 {
        if self.zoom > 1 { self.zoom_level } else { 1 }
    }
    /// What the zoom leaves of the mouse's speed, by the magnification chosen. Beta's smooth
    /// camera has a quarter, which suits the most there is, ten times; less magnification is
    /// slowed less, along the power of it that comes to a quarter there and to 1 at none.
    pub fn zoom_mouse_factor(&self) -> f64 {
        f64::from(self.zoom_level).powf(0.25_f64.ln() / f64::from(MAX_ZOOM).ln())
    }
    /// How much of half the window's height something as high as it is far off takes.
    pub fn magnification(&self) -> f32 {
        f32::from(self.zoom) / (self.fov.to_radians() / 2.).tan()
    }
    /// The view's height in radians, not zoomed in, apart from what speed or water do to it.
    pub fn field_of_view(&self) -> f32 {
        self.base_fov.to_radians()
    }
    pub fn zoomed(&self) -> bool {
        self.zoom > 1
    }
    pub fn set_damage_feedback(
        &mut self,
        feedback: Option<&crate::damage_feedback::DamageFeedback>,
        now: web_time::Instant,
    ) {
        self.damage_effect = feedback.map_or(Mat4::IDENTITY, |f| f.matrix(now));
        if let Some(age) = feedback.and_then(|f| f.death_age(now)) {
            self.fov /= (1. - 500. / (age + 500.)) * 2. + 1.;
            self.hand_fov /= (1. - 500. / (age + 500.)) * 2. + 1.;
        }
    }

    fn rotation(&self) -> Mat4 {
        // Explicit rotations remain stable at Beta's +/-90-degree pitch limit.
        let look = Mat4::from_rotation_x(-self.pitch)
            * Mat4::from_rotation_y(self.yaw + std::f32::consts::FRAC_PI_2);
        if self.roll == 0. {
            look
        } else {
            Mat4::from_rotation_z(self.roll) * look
        }
    }

    pub fn matrix(&self, aspect: f32) -> Mat4 {
        self.relative_matrix(aspect) * Mat4::from_translation(-self.position)
    }

    pub fn relative_matrix(&self, aspect: f32) -> Mat4 {
        // Beta uses a 70-degree normal FOV and a 0.05-block near plane.
        self.zoom_projection(Mat4::perspective_rh(
            self.fov.to_radians(),
            aspect,
            self.far,
            WORLD_NEAR,
        )) * self.damage_effect
            * self.view_effect
            * self.portal_effect
            * self.rotation()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn prism_matrices(&self, aspect: f32, near: f32, far: f32) -> (Mat4, Mat4) {
        let view = self.damage_effect * self.view_effect * self.portal_effect * self.rotation();
        let projection = self.zoom_projection(Mat4::perspective_rh_gl(
            self.fov.to_radians(),
            aspect,
            near,
            far,
        ));
        (view, projection)
    }

    pub fn sky_matrix(&self, aspect: f32) -> Mat4 {
        // Sky rays have no world-space origin. Removing walking translation
        // prevents the near-plane unprojection from producing sky parallax.
        let mut effect = self.view_effect;
        effect.w_axis = glam::Vec4::W;
        self.zoom_projection(Mat4::perspective_rh(
            self.fov.to_radians(),
            aspect,
            self.far,
            WORLD_NEAR,
        )) * self.damage_effect
            * effect
            * self.portal_effect
            * self.rotation()
    }

    fn zoom_projection(&self, mut projection: Mat4) -> Mat4 {
        // EntityRenderer.setupCameraTransform: scale clip-space x/y about the screen center.
        projection.x_axis.x *= f32::from(self.zoom);
        projection.y_axis.y *= f32::from(self.zoom);
        projection
    }
}
