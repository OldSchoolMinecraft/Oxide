//! Beta randomDisplayUpdates and torch/fire/portal particles, on fixed 50 ms ticks.
use crate::{biome::JavaRandom, geometry::BoundingBox, mesh::Mesh, terrain::Terrain};
use glam::{DVec3, IVec3, Vec3};

const MAX_PARTICLES: usize = 4000;
/// Particles the mods may have in the air at once, all of them together.
const MAX_MOD_PARTICLES: usize = 1000;
/// Blocks the mods are told of in one frame's display ticks.
const MAX_DISPLAY_HITS: usize = 512;

/// A particle a mod asked for (`oxide.particles.spawn`): a tile of the terrain atlas that
/// moves as Beta's EntityFX does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ModParticle {
    pub position: DVec3,
    /// Blocks a tick.
    pub velocity: DVec3,
    pub tile: u16,
    /// EntityFX.particleScale: 1 is a fifth of a block across.
    pub size: f32,
    /// Ticks.
    pub lifetime: u32,
    /// Taken from the upward speed every tick.
    pub gravity: f64,
    /// What is left of the speed after a tick.
    pub drag: f64,
    /// The last ticks of its life, over which it shrinks to nothing.
    pub fade: u32,
    pub tint: [f32; 3],
    /// Drawn mirrored.
    pub flip: bool,
    /// Blocks stop it.
    pub collide: bool,
}

/// A particle drawn from an image of a mod's own rather than a tile of the atlas.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PictureParticle {
    pub motion: ModParticle,
    pub image: crate::modding::mod_ui::Image,
    /// The part of the image shown: left, top, right and bottom, from 0 to 1.
    pub part: [f32; 4],
    /// It shines: the dark does not dim it.
    pub bright: bool,
}

struct LiveModParticle {
    spec: ModParticle,
    previous: DVec3,
    age: u32,
}

impl LiveModParticle {
    /// What is left of its size in its last ticks.
    fn scale(&self, partial: f32) -> f32 {
        let spec = &self.spec;
        let age = self.age as f32 + partial;
        let fading = spec.lifetime.saturating_sub(spec.fade) as f32;
        if spec.fade > 0 && age > fading {
            (1. - (age - fading) / spec.fade as f32).max(0.)
        } else {
            1.
        }
    }

    /// EntityFX.onUpdate.
    fn tick(&mut self, terrain: &Terrain) {
        let spec = &mut self.spec;
        self.previous = spec.position;
        self.age += 1;
        spec.velocity.y -= spec.gravity;
        let mut moved = spec.velocity;
        if spec.collide {
            // EntityFX is 0.2 across and as high.
            let min = spec.position - DVec3::splat(0.1);
            let bounds = BoundingBox {
                min,
                max: min + DVec3::splat(0.2),
            };
            let boxes: Vec<_> = crate::movement_environment::blocks(bounds.expand(moved))
                .flat_map(|p| {
                    let (id, meta) = terrain.block_state(p);
                    crate::shapes::collision(p, id, meta)
                })
                .collect();
            moved = crate::player::clip(bounds, moved, &boxes).1;
        }
        spec.position += moved;
        let grounded = spec.velocity.y < 0. && moved.y != spec.velocity.y;
        for axis in 0..3 {
            if moved[axis] != spec.velocity[axis] {
                spec.velocity[axis] = 0.;
            }
        }
        spec.velocity *= spec.drag;
        if grounded {
            spec.velocity.x *= f64::from(0.7_f32);
            spec.velocity.z *= f64::from(0.7_f32);
        }
    }
}
/// Block.blockParticleGravity by block.
fn particle_gravity() -> &'static [f32] {
    static GRAVITY: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    GRAVITY.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../data/vanilla-block-particle-gravity.json"
        ))
        .expect("each block's particle gravity")
    })
}

/// A particle the world spawned (World.spawnParticle, by RenderGlobal's name).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spawned {
    Bubble,
    Splash,
    Smoke,
    LargeSmoke,
    /// "snowballpoof": a fleck of the snowball's icon.
    SnowballPoof,
    /// "iconcrack_" and an item: a fleck of its icon, thrown at the velocity given.
    ItemCrack(u16),
    /// "note": its velocity's X is the pitch over 24, which colours it.
    Note,
    Flame,
    /// "heart".
    Heart,
    /// "explode": a puff, as a mob leaves or a spawner makes one.
    Explode,
    /// "portal": its place is where it ends and its velocity how far from there it starts,
    /// as a portal's and an enderman's are.
    Portal,
    /// "mobSpell": a speck of a potion effect, its velocity the colour (from 0 to 1).
    MobSpell,
    /// "largeexplode": Release 1.0's burst, the smaller the greater its velocity's X.
    Burst,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Debris,
    /// EntitySlimeFX: a falling fleck of an item's icon.
    Poof,
    Explode,
    Flame,
    Smoke,
    Dust,
    Portal,
    Bubble,
    Splash,
    Rain,
    Heart,
    Note,
    /// EntityEnchantmentTableParticleFX: a letter flying from a bookshelf to the table.
    Letter,
    /// EntityLavaFX: a spark thrown up from lava, trailing smoke as it falls.
    Lava,
    /// EntitySpellParticleFX.
    Spell,
    /// EntityLargeExplodeFX, which stays where it is.
    Burst,
}
struct Particle {
    gravity: f32,
    jitter: [f32; 2],
    radius: f64,
    kind: Kind,
    position: DVec3,
    previous: DVec3,
    start: DVec3,
    velocity: DVec3,
    age: u32,
    lifetime: u32,
    scale: f32,
    tint: [f32; 3],
    sprite: u32,
}
impl Particle {
    #[cfg(test)]
    fn tick(&mut self, terrain: &Terrain) {
        self.tick_random(terrain, &mut JavaRandom::new(i64::from(self.age)));
    }
    fn tick_random(&mut self, terrain: &Terrain, random: &mut JavaRandom) {
        self.previous = self.position;
        if self.kind == Kind::Burst {
            self.age += 1;
            return;
        }
        if self.kind == Kind::Portal {
            let progress = self.age as f32 / self.lifetime as f32;
            let curve = 1. - (-progress + progress * progress * 2.);
            self.position =
                self.start + self.velocity * f64::from(curve) + DVec3::Y * f64::from(1. - progress);
        } else if self.kind == Kind::Letter {
            let past = self.age as f32 / self.lifetime as f32;
            self.position = self.start + self.velocity * f64::from(1. - past)
                - DVec3::Y * f64::from(past.powi(4) * 1.2);
        } else {
            if matches!(self.kind, Kind::Debris | Kind::Poof) {
                self.velocity.y -= 0.04 * f64::from(self.gravity);
            }
            if matches!(self.kind, Kind::Smoke | Kind::Explode | Kind::Spell) {
                self.velocity.y += 0.004;
            }
            if self.kind == Kind::Bubble {
                self.velocity.y += 0.002;
            }
            if matches!(self.kind, Kind::Splash | Kind::Rain) {
                self.velocity.y -= f64::from(if self.kind == Kind::Rain {
                    0.06_f32
                } else {
                    0.04_f32
                });
            }
            if self.kind == Kind::Lava {
                self.velocity.y -= 0.03;
            }
            let mut moved = self.velocity;
            if self.kind != Kind::Flame {
                let offset_y = if matches!(self.kind, Kind::Bubble | Kind::Splash | Kind::Rain) {
                    f64::from(0.1_f32)
                } else {
                    self.radius
                };
                let min = self.position - DVec3::new(self.radius, offset_y, self.radius);
                let bounds = BoundingBox {
                    min,
                    max: min + DVec3::splat(self.radius * 2.),
                };
                let boxes: Vec<_> = crate::movement_environment::blocks(bounds.expand(moved))
                    .flat_map(|p| {
                        let (id, meta) = terrain.block_state(p);
                        crate::shapes::collision(p, id, meta)
                    })
                    .collect();
                let (_, clipped) = crate::player::clip(bounds, moved, &boxes);
                moved = clipped;
            }
            self.position += moved;
            if !matches!(
                self.kind,
                Kind::Flame
                    | Kind::Explode
                    | Kind::Debris
                    | Kind::Poof
                    | Kind::Bubble
                    | Kind::Splash
                    | Kind::Rain
                    | Kind::Lava
            ) && self.position.y == self.previous.y
            {
                self.velocity.x *= 1.1;
                self.velocity.z *= 1.1;
            }
            let grounded = self.velocity.y < 0. && moved.y != self.velocity.y;
            for axis in 0..3 {
                if moved[axis] != self.velocity[axis] {
                    self.velocity[axis] = 0.;
                }
            }
            self.velocity *= f64::from(match self.kind {
                Kind::Explode => 0.9_f32,
                Kind::Debris | Kind::Poof | Kind::Splash | Kind::Rain => 0.98_f32,
                Kind::Bubble => 0.85_f32,
                Kind::Heart => 0.86_f32,
                Kind::Note => 0.66_f32,
                Kind::Lava => 0.999_f32,
                _ => 0.96_f32,
            });
            if grounded {
                self.velocity.x *= f64::from(0.7_f32);
                self.velocity.z *= f64::from(0.7_f32);
                if matches!(self.kind, Kind::Splash | Kind::Rain) && random.double() < 0.5 {
                    self.age = self.lifetime;
                }
            }
            let cell = self.position.floor().as_ivec3();
            let (id, meta) = terrain.block_state(cell);
            if self.kind == Kind::Bubble && !matches!(id, 8 | 9) {
                self.age = self.lifetime;
            }
            if matches!(self.kind, Kind::Splash | Kind::Rain)
                && (matches!(id, 8..=11) || crate::registry::block(id).is_some_and(|b| b.solid))
            {
                let level = if meta >= 8 { 0 } else { meta };
                let surface = f64::from((cell.y + 1) as f32 - (f32::from(level) + 1.) / 9.);
                if self.position.y < surface {
                    self.age = self.lifetime;
                }
            }
        }
        self.age += 1;
    }
}
pub struct Ambient {
    particles: Vec<Particle>,
    random: JavaRandom,
    accumulator: f64,
    dimension: Option<i8>,
    rain_accumulator: f64,
    rain_tick: i64,
    tnt_accumulator: f64,
    /// Where the view entity was last, for RenderGlobal.spawnParticle's reach.
    viewer: Option<DVec3>,
    /// Particles: Reduced. Drops about half of all spawns.
    pub reduced: bool,
    thinning: u32,
    mod_particles: Vec<LiveModParticle>,
    #[cfg(not(target_arch = "wasm32"))]
    pictures: Vec<(LiveModParticle, PictureParticle)>,
    /// The blocks whose display ticks the mods asked to be told of, by id.
    watched: Option<Box<[bool; 256]>>,
    /// The watched blocks the display ticks came to since they were last taken: where,
    /// the block and its metadata.
    display_hits: Vec<(IVec3, u8, u8)>,
}
impl Default for Ambient {
    fn default() -> Self {
        Self {
            reduced: false,
            thinning: 173,
            viewer: None,
            particles: Vec::new(),
            random: JavaRandom::new(173),
            accumulator: 0.,
            dimension: None,
            rain_accumulator: 0.,
            rain_tick: 0,
            tnt_accumulator: 0.,
            mod_particles: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pictures: Vec::new(),
            watched: None,
            display_hits: Vec::new(),
        }
    }
}
impl Ambient {
    /// Whether the next spawn is skipped: at the cap, or by Reduced's coin toss.
    fn dropped(&mut self) -> bool {
        if self.particles.len() >= MAX_PARTICLES {
            return true;
        }
        if !self.reduced {
            return false;
        }
        // xorshift32, kept apart from `random` so Reduced leaves Beta's sequence alone.
        self.thinning ^= self.thinning << 13;
        self.thinning ^= self.thinning >> 17;
        self.thinning ^= self.thinning << 5;
        self.thinning & 0x1_0000 != 0
    }
    pub fn tnt_smoke(&mut self, dt: f64, entities: &crate::entities::Entities) {
        self.tnt_accumulator += dt.clamp(0., 0.25);
        while self.tnt_accumulator >= 0.05 {
            self.tnt_accumulator -= 0.05;
            for entity in entities.tracked.values() {
                if matches!(entity.kind, crate::entities::Kind::Object { kind: 50 }) {
                    self.spawn(
                        Kind::Smoke,
                        entity.current_position() + DVec3::Y * 0.5,
                        DVec3::ZERO,
                        false,
                        None,
                    );
                }
            }
        }
    }
    pub fn explosion(&mut self, center: DVec3, strength: f32, blocks: &[IVec3], dimension: i8) {
        if self.dimension != Some(dimension) {
            self.clear();
            self.dimension = Some(dimension);
        }
        for &cell in blocks {
            let point = DVec3::new(
                f64::from(cell.x as f32 + self.random.float()),
                f64::from(cell.y as f32 + self.random.float()),
                f64::from(cell.z as f32 + self.random.float()),
            );
            let delta = point - center;
            let distance = f64::from(delta.length() as f32);
            if distance == 0. {
                continue;
            }
            let speed = 0.5 / (distance / f64::from(strength) + 0.1)
                * f64::from(self.random.float() * self.random.float() + 0.3);
            let velocity = delta / distance * speed;
            let position = (point + center) / 2.;
            if !self.dropped() {
                let velocity = velocity
                    + DVec3::new(
                        f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                        f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                        f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                    );
                let value = self.random.float() * 0.3 + 0.7;
                let scale = self.random.float() * self.random.float() * 6. + 1.;
                let lifetime = (16. / (f64::from(self.random.float()) * 0.8 + 0.2)) as u32 + 2;
                self.particles.push(Particle {
                    gravity: 0.,
                    jitter: [0.; 2],
                    radius: 0.1,
                    kind: Kind::Explode,
                    position,
                    previous: position,
                    start: position,
                    velocity,
                    age: 0,
                    lifetime,
                    scale,
                    tint: [value; 3],
                    sprite: 0,
                });
            }
            self.spawn(Kind::Smoke, point, velocity, false, None);
        }
    }
    /// EntityWolf.showHeartsOrSmokeFX: seven hearts (tamed) or puffs of smoke (not) about a
    /// wolf standing at `feet`.
    pub fn tame(&mut self, feet: DVec3, hearts: bool) {
        let (width, height) = (0.8_f32, 0.8_f32);
        for _ in 0..7 {
            let velocity = DVec3::new(
                self.random.gaussian() * 0.02,
                self.random.gaussian() * 0.02,
                self.random.gaussian() * 0.02,
            );
            let at = feet
                + DVec3::new(
                    f64::from(self.random.float() * width * 2. - width),
                    0.5 + f64::from(self.random.float() * height),
                    f64::from(self.random.float() * width * 2. - width),
                );
            let kind = if hearts { Kind::Heart } else { Kind::Smoke };
            self.spawn(kind, at, velocity, false, None);
        }
    }

    /// A pat's hearts, as an animal's are in release 1.6.4 and every release since
    /// (EntityAnimal.handleHealthUpdate and onLivingUpdate; later, Animal.handleEntityEvent
    /// and aiStep): each within the width of the animal to either side of its middle, and
    /// from half a block over its feet to half a block over its head. `bounds` is the pet's
    /// box.
    pub fn pat(&mut self, bounds: BoundingBox, hearts: u8) {
        let (center, size) = ((bounds.min + bounds.max) / 2., bounds.size());
        for _ in 0..hearts {
            let velocity = DVec3::new(
                self.random.gaussian() * 0.02,
                self.random.gaussian() * 0.02,
                self.random.gaussian() * 0.02,
            );
            let at = DVec3::new(
                center.x + f64::from(self.random.float() * 2. - 1.) * size.x,
                bounds.min.y + 0.5 + f64::from(self.random.float()) * size.y,
                center.z + f64::from(self.random.float() * 2. - 1.) * size.z,
            );
            self.spawn(Kind::Heart, at, velocity, false, None);
        }
    }

    pub fn count(&self) -> usize {
        self.particles.len()
    }

    pub fn water_entry(&mut self, entry: crate::visual_effects::WaterEntry, dimension: i8) {
        if self.dimension != Some(dimension) {
            self.clear();
            self.dimension = Some(dimension);
        }
        let count = (1. + entry.width * 20.).ceil() as usize;
        for kind in [Kind::Bubble, Kind::Splash] {
            for _ in 0..count.min(256) {
                if self.dropped() {
                    continue;
                }
                let dx = (self.random.float() * 2. - 1.) * entry.width;
                let dz = (self.random.float() * 2. - 1.) * entry.width;
                let position = DVec3::new(
                    entry.position.x + f64::from(dx),
                    f64::from(entry.position.y.floor() as f32 + 1.),
                    entry.position.z + f64::from(dz),
                );
                let given = entry.velocity
                    - if kind == Kind::Bubble {
                        DVec3::Y * f64::from(self.random.float() * 0.2)
                    } else {
                        DVec3::ZERO
                    };
                self.water_particle(kind, position, given);
            }
        }
    }

    /// World.spawnParticle from the world: RenderGlobal's particle by its name.
    pub fn spawned(&mut self, kind: Spawned, position: DVec3, velocity: DVec3, dimension: i8) {
        if self.dimension != Some(dimension) {
            self.clear();
            self.dimension = Some(dimension);
        }
        if self.particles.len() >= MAX_PARTICLES {
            return;
        }
        match kind {
            Spawned::Bubble => self.water_particle(Kind::Bubble, position, velocity),
            Spawned::Splash => self.water_particle(Kind::Splash, position, velocity),
            Spawned::Smoke => self.spawn(Kind::Smoke, position, velocity, false, None),
            Spawned::LargeSmoke => self.spawn(Kind::Smoke, position, velocity, true, None),
            Spawned::SnowballPoof => self.poof(position, 332, None),
            Spawned::ItemCrack(item) => self.poof(position, item, Some(velocity)),
            Spawned::Note => self.spawn(Kind::Note, position, velocity, false, None),
            Spawned::Flame => self.spawn(Kind::Flame, position, velocity, false, None),
            Spawned::Heart => self.spawn(Kind::Heart, position, velocity, false, None),
            Spawned::Explode => self.puff(position, velocity),
            Spawned::Portal => self.spawn(Kind::Portal, position, velocity, false, None),
            Spawned::MobSpell => self.spawn(Kind::Spell, position, velocity, false, None),
            Spawned::Burst => self.burst(position, 1. - velocity.x as f32 * 0.5),
        }
    }

    /// EntityLargeExplodeFX: sixteen pictures in six to nine ticks, four blocks across at its
    /// largest.
    fn burst(&mut self, position: DVec3, scale: f32) {
        if self.dropped() {
            return;
        }
        let lifetime = 6 + self.random.int(4) as u32;
        let value = self.random.float() * 0.6 + 0.4;
        self.particles.push(Particle {
            gravity: 0.,
            jitter: [0.; 2],
            radius: 0.1,
            kind: Kind::Burst,
            position,
            previous: position,
            start: position,
            velocity: DVec3::ZERO,
            age: 0,
            lifetime,
            scale,
            tint: [value; 3],
            sprite: 0,
        });
    }

    /// EntityExplodeFX: a puff at `position`, its speed shaken by up to a twentieth.
    fn puff(&mut self, position: DVec3, velocity: DVec3) {
        if self.dropped() {
            return;
        }
        let velocity = velocity
            + DVec3::new(
                f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
            );
        let value = self.random.float() * 0.3 + 0.7;
        let scale = self.random.float() * self.random.float() * 6. + 1.;
        let lifetime = (16. / (f64::from(self.random.float()) * 0.8 + 0.2)) as u32 + 2;
        self.particles.push(Particle {
            gravity: 0.,
            jitter: [0.; 2],
            radius: f64::from(0.2_f32) / 2.,
            kind: Kind::Explode,
            position,
            previous: position,
            start: position,
            velocity,
            age: 0,
            lifetime,
            scale,
            tint: [value; 3],
            sprite: 0,
        });
    }

    /// EntitySlimeFX: EntityFX's random burst, falling like snow, half size, of `item`'s icon.
    /// `thrown` at a speed, only a tenth of the burst is left beside it.
    fn poof(&mut self, position: DVec3, item: u16, thrown: Option<DVec3>) {
        use std::sync::OnceLock;
        static GRAVITY: OnceLock<Vec<f32>> = OnceLock::new();
        let gravity = GRAVITY.get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../data/vanilla-block-particle-gravity.json"
            ))
            .unwrap()
        })[usize::from(crate::block::SNOW)];
        let (tile, on_terrain) = crate::hud::item_picture(crate::inventory::ItemStack {
            id: item,
            damage: 0,
            count: 1,
            enchants: Default::default(),
        })
        .unwrap_or((0, false));
        let mut velocity = DVec3::new(
            f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
            f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
            f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
        );
        let speed = (self.random.double() + self.random.double() + 1.) as f32 * 0.15;
        velocity =
            velocity / f64::from(velocity.length() as f32) * f64::from(speed) * f64::from(0.4_f32)
                + DVec3::Y * f64::from(0.1_f32);
        if let Some(thrown) = thrown {
            velocity = velocity * f64::from(0.1_f32) + thrown;
        }
        let jitter = [self.random.float() * 3., self.random.float() * 3.];
        let scale = (self.random.float() * 0.5 + 0.5) * 2. / 2.;
        let lifetime = (4. / (self.random.float() * 0.9 + 0.1)) as u32;
        self.particles.push(Particle {
            gravity,
            jitter,
            radius: f64::from(0.2_f32) / 2.,
            // A block's fleck is drawn from the terrain atlas and moves in the same way.
            kind: if on_terrain { Kind::Debris } else { Kind::Poof },
            position,
            previous: position,
            start: position,
            velocity,
            age: 0,
            lifetime,
            scale,
            tint: [1.; 3],
            sprite: tile,
        });
    }

    /// World.playAuxSFX(2002) of Release 1.0, by RenderGlobal: a potion breaks at `cell`, in
    /// eight splinters of a bottle and a hundred swirls of its colour.
    pub fn potion_broken(&mut self, cell: IVec3, damage: u16, dimension: i8) {
        if self.dimension != Some(dimension) {
            self.clear();
            self.dimension = Some(dimension);
        }
        let at = cell.as_dvec3();
        // RenderGlobal.spawnParticle: nothing farther than 16 blocks from the view entity.
        if self
            .viewer
            .is_some_and(|v| v.distance_squared(at) > 16. * 16.)
        {
            return;
        }
        let gravity = particle_gravity()[usize::from(crate::block::SNOW)];
        let tile = crate::assets::late_textures::ITEM_PAGE + crate::potions::BOTTLE_TILE;
        for _ in 0..8 {
            let given = DVec3::new(
                self.random.gaussian() * 0.15,
                self.random.double() * 0.2,
                self.random.gaussian() * 0.15,
            );
            if self.dropped() {
                continue;
            }
            // EntityBreakingFX with a velocity of its own.
            let (velocity, jitter, scale) = self.thrown_up(DVec3::ZERO);
            let lifetime = (4. / (self.random.float() * 0.9 + 0.1)) as u32;
            self.particles.push(Particle {
                gravity,
                jitter,
                radius: f64::from(0.2_f32) / 2.,
                kind: Kind::Debris,
                position: at,
                previous: at,
                start: at,
                velocity: velocity * f64::from(0.1_f32) + given,
                age: 0,
                lifetime,
                scale: scale / 2.,
                tint: [1.; 3],
                sprite: tile.into(),
            });
        }
        let color = crate::potions::color(damage);
        let color = [color >> 16, color >> 8, color].map(|c| (c & 255) as f32 / 255.);
        let instant =
            crate::potions::effect(damage).is_some_and(|on| crate::potions::at_once(on.effect));
        let sprite = if instant { 144 } else { 128 };
        for _ in 0..100 {
            let speed = self.random.double() * 4.;
            let angle = self.random.double() * std::f64::consts::PI * 2.;
            let up = 0.01 + self.random.double() * 0.5;
            let way = DVec3::new(angle.cos() * speed, up, angle.sin() * speed);
            if self.dropped() {
                continue;
            }
            let position = at + DVec3::new(way.x * 0.1, 0.3, way.z * 0.1);
            let (mut velocity, jitter, scale) = self.thrown_up(way);
            velocity.y *= f64::from(0.2_f32);
            let lifetime = (8. / (self.random.double() * 0.8 + 0.2)) as u32;
            let shade = 0.75 + self.random.float() * 0.25;
            // EntityFX.multiplyVelocity.
            let speed = f64::from(speed as f32);
            let still = f64::from(0.1_f32);
            velocity.x *= speed;
            velocity.y = (velocity.y - still) * speed + still;
            velocity.z *= speed;
            self.particles.push(Particle {
                gravity: 0.,
                jitter,
                radius: f64::from(0.2_f32) / 2.,
                kind: Kind::Spell,
                position,
                previous: position,
                start: position,
                velocity,
                age: 0,
                lifetime,
                scale: scale * 0.75,
                tint: color.map(|c| c * shade),
                sprite,
            });
        }
    }

    /// The EntityFX constructor, given a velocity: the speed it has instead, where in its
    /// sprite it is cut from, and its size.
    fn thrown_up(&mut self, given: DVec3) -> (DVec3, [f32; 2], f32) {
        let mut shaken = given;
        for axis in 0..3 {
            shaken[axis] += f64::from((self.random.double() * 2. - 1.) as f32 * 0.4);
        }
        let speed = (self.random.double() + self.random.double() + 1.) as f32 * 0.15;
        let velocity = shaken / f64::from(shaken.length() as f32)
            * f64::from(speed)
            * f64::from(0.4_f32)
            + DVec3::Y * f64::from(0.1_f32);
        let jitter = [self.random.float() * 3., self.random.float() * 3.];
        let scale = (self.random.float() * 0.5 + 0.5) * 2.;
        (velocity, jitter, scale)
    }

    /// EntityBubbleFX or EntitySplashFX at `position`, given `given`.
    fn water_particle(&mut self, kind: Kind, position: DVec3, given: DVec3) {
        let mut velocity = DVec3::new(
            self.random.double() * 2. - 1.,
            self.random.double() * 2. - 1.,
            self.random.double() * 2. - 1.,
        )
        .as_vec3()
        .as_dvec3()
            * f64::from(0.4_f32);
        let speed = (self.random.double() + self.random.double() + 1.) as f32 * 0.15;
        velocity =
            velocity / f64::from(velocity.length() as f32) * f64::from(speed) * f64::from(0.4_f32)
                + DVec3::Y * f64::from(0.1_f32);
        let jitter = [self.random.float() * 3., self.random.float() * 3.];
        let mut scale = (self.random.float() * 0.5 + 0.5) * 2.;
        let sprite;
        if kind == Kind::Bubble {
            scale *= self.random.float() * 0.6 + 0.2;
            velocity = given * f64::from(0.2_f32)
                + DVec3::new(
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.02),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.02),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.02),
                );
            sprite = 32;
        } else {
            velocity.x *= f64::from(0.3_f32);
            velocity.y = f64::from(self.random.double() as f32 * 0.2 + 0.1);
            velocity.z *= f64::from(0.3_f32);
            if given.y == 0. && (given.x != 0. || given.z != 0.) {
                velocity = DVec3::new(given.x, 0.1, given.z);
            }
            sprite = 20 + self.random.int(4) as u32;
        }
        let lifetime = (8. / (self.random.double() * 0.8 + 0.2)) as u32;
        self.particles.push(Particle {
            gravity: 0.,
            jitter,
            radius: if kind == Kind::Bubble {
                f64::from(0.02_f32) / 2.
            } else {
                f64::from(0.01_f32) / 2.
            },
            kind,
            position,
            previous: position,
            start: position,
            velocity,
            age: 0,
            lifetime,
            scale,
            tint: [1.; 3],
            sprite,
        });
    }

    pub fn block_debris(
        &mut self,
        hit: crate::targeting::BlockHit,
        broken: bool,
        terrain: &Terrain,
    ) {
        use std::sync::OnceLock;
        static GRAVITY: OnceLock<Vec<f32>> = OnceLock::new();
        let Some(block) = crate::registry::block(hit.state.0).filter(|_| hit.state.0 != 0) else {
            return;
        };
        if self.dimension != Some(terrain.lighting.dimension) {
            self.clear();
            self.dimension = Some(terrain.lighting.dimension);
        }
        let gravity = GRAVITY.get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../data/vanilla-block-particle-gravity.json"
            ))
            .unwrap()
        })[usize::from(hit.state.0)];
        // Block.blockParticleGravity is 1 for all of the game's own.
        let late = crate::late::one(hit.state.0);
        let gravity = if late { 1. } else { gravity };
        // EntityDiggingFX always selects side 0, independent of the struck face.
        let tile = match hit.state {
            (43 | 44, 4..) if crate::late::known() => {
                u32::from(crate::late_blocks::slab_tile(hit.state.1))
            }
            _ => block.textures[usize::from(hit.state.1 & 15)][0].max(0) as u32,
        };
        let mut tint = if hit.state.0 == 18 {
            terrain.vegetation(hit.pos, true, hit.state.1)
        } else if late && hit.state.0 == crate::late::VINE {
            terrain.vegetation(hit.pos, true, 0)
        } else if late {
            crate::late_blocks::color(hit.state.0, hit.state.1)
        } else {
            [1.; 3]
        };
        if hit.state.0 == 31 && hit.state.1 != 0 {
            let h = i64::from(
                hit.pos
                    .x
                    .wrapping_mul(3129871)
                    .wrapping_add(hit.pos.z.wrapping_mul(6129781))
                    .wrapping_add(hit.pos.y),
            );
            let h = h
                .wrapping_mul(h)
                .wrapping_mul(42317861)
                .wrapping_add(h.wrapping_mul(11));
            tint = terrain.vegetation(
                hit.pos + IVec3::new(((h >> 14) & 31) as i32, 0, ((h >> 24) & 31) as i32),
                false,
                hit.state.1,
            );
        }
        tint = tint.map(|c| c * 0.6);
        for i in 0..if broken { 64 } else { 1 } {
            if self.dropped() {
                continue;
            }
            let local = DVec3::new(
                f64::from(i / 16) + 0.5,
                f64::from((i / 4) % 4) + 0.5,
                f64::from(i % 4) + 0.5,
            ) / 4.;
            let position = if broken {
                hit.pos.as_dvec3() + local
            } else {
                let inset = f64::from(0.1_f32);
                let mut p = hit.bounds.min
                    + DVec3::new(
                        self.random.double(),
                        self.random.double(),
                        self.random.double(),
                    ) * (hit.bounds.size() - DVec3::splat(inset * 2.))
                    + DVec3::splat(inset);
                let axis = match hit.face {
                    0 | 1 => 1,
                    2 | 3 => 2,
                    _ => 0,
                };
                p[axis] = if hit.face.is_multiple_of(2) {
                    hit.bounds.min[axis] - inset
                } else {
                    hit.bounds.max[axis] + inset
                };
                p
            };
            // Consume the original random side selection; texture selection still uses side 0.
            if broken {
                self.random.int(6);
            }
            let given = if broken {
                local - DVec3::splat(0.5)
            } else {
                DVec3::ZERO
            };
            let mut velocity = given
                + DVec3::new(
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.4),
                );
            let speed = (self.random.double() + self.random.double() + 1.) as f32 * 0.15;
            velocity = velocity / f64::from(velocity.length() as f32)
                * f64::from(speed)
                * f64::from(0.4_f32)
                + DVec3::Y * f64::from(0.1_f32);
            let jitter = [self.random.float() * 3., self.random.float() * 3.];
            let mut scale = (self.random.float() * 0.5 + 0.5) * 2. / 2.;
            let lifetime = (4. / (self.random.float() * 0.9 + 0.1)) as u32;
            if !broken {
                velocity.x *= f64::from(0.2_f32);
                velocity.y =
                    (velocity.y - f64::from(0.1_f32)) * f64::from(0.2_f32) + f64::from(0.1_f32);
                velocity.z *= f64::from(0.2_f32);
                scale *= 0.6;
            }
            self.particles.push(Particle {
                gravity,
                jitter,
                radius: if broken {
                    f64::from(0.2_f32) / 2.
                } else {
                    f64::from(0.2_f32 * 0.6_f32) / 2.
                },
                kind: Kind::Debris,
                position,
                previous: position,
                start: position,
                velocity,
                age: 0,
                lifetime,
                scale,
                tint,
                sprite: tile,
            });
        }
    }
    /// EntityLiving's 20 "explode" sprites when deathTime exceeds 20.
    pub fn death_burst(&mut self, burst: crate::entities::DeathBurst, dimension: i8) {
        if self.dimension != Some(dimension) {
            self.clear();
            self.dimension = Some(dimension);
        }
        let gaussian = |random: &mut JavaRandom| loop {
            let x = random.double() * 2. - 1.;
            let y = random.double() * 2. - 1.;
            let r = x * x + y * y;
            if r > 0. && r < 1. {
                break x * (-2. * r.ln() / r).sqrt();
            }
        };
        for _ in 0..20 {
            if self.dropped() {
                continue;
            }
            let velocity = DVec3::new(
                gaussian(&mut self.random),
                gaussian(&mut self.random),
                gaussian(&mut self.random),
            ) * 0.02;
            let position = burst.position
                + DVec3::new(
                    f64::from(self.random.float() * burst.width * 2. - burst.width),
                    f64::from(self.random.float() * burst.height),
                    f64::from(self.random.float() * burst.width * 2. - burst.width),
                );
            let velocity = velocity
                + DVec3::new(
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                    f64::from((self.random.double() * 2. - 1.) as f32 * 0.05),
                );
            let value = self.random.float() * 0.3 + 0.7;
            let scale = self.random.float() * self.random.float() * 6. + 1.;
            let lifetime = (16. / (f64::from(self.random.float()) * 0.8 + 0.2)) as u32 + 2;
            self.particles.push(Particle {
                gravity: 0.,
                jitter: [0.; 2],
                radius: f64::from(0.2_f32) / 2.,
                kind: Kind::Explode,
                position,
                previous: position,
                start: position,
                velocity,
                age: 0,
                lifetime,
                scale,
                tint: [value; 3],
                sprite: 0,
            });
        }
    }
    /// A mod's particle. False if the mods already have as many as they may.
    pub fn spawn_mod(&mut self, spec: ModParticle) -> bool {
        if self.mod_particles_alive() >= MAX_MOD_PARTICLES {
            return false;
        }
        self.mod_particles.push(LiveModParticle {
            previous: spec.position,
            spec,
            age: 0,
        });
        true
    }
    fn mod_particles_alive(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        return self.mod_particles.len() + self.pictures.len();
        #[cfg(target_arch = "wasm32")]
        self.mod_particles.len()
    }
    /// The same of one with a picture of the mod's own.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn spawn_picture(&mut self, spec: PictureParticle) -> bool {
        if self.mod_particles_alive() >= MAX_MOD_PARTICLES {
            return false;
        }
        let live = LiveModParticle {
            previous: spec.motion.position,
            spec: spec.motion,
            age: 0,
        };
        self.pictures.push((live, spec));
        true
    }
    /// Adds the particles with pictures of the mods' own to what they draw in the world.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn draw_pictures(
        &self,
        terrain: &Terrain,
        list: &mut crate::modding::mod_world::WorldList,
    ) {
        let partial = (self.accumulator / 0.05) as f32;
        for (live, picture) in &self.pictures {
            let spec = &live.spec;
            let light = if picture.bright {
                1.
            } else {
                terrain.brightness(spec.position.floor().as_ivec3(), 0)
            };
            let channel = |v: f32| (v * light * 255.).clamp(0., 255.) as u32;
            let [r, g, b] = spec.tint.map(channel);
            let [u0, v0, u1, v1] = picture.part;
            let side = 0.2 * spec.size * live.scale(partial);
            list.billboard(
                picture.image,
                live.previous.lerp(spec.position, f64::from(partial)),
                [side; 2],
                if spec.flip {
                    [u1, v0, u0, v1]
                } else {
                    [u0, v0, u1, v1]
                },
                crate::modding::mod_world::Look {
                    rgb: r << 16 | g << 8 | b,
                    alpha: 1.,
                    through: false,
                },
            );
        }
    }
    /// The blocks whose display ticks are kept for the mods; `None` when no mod asks.
    pub fn watch_blocks(&mut self, ids: Option<Box<[bool; 256]>>) {
        if ids.is_none() {
            self.display_hits.clear();
        }
        self.watched = ids;
    }
    /// The watched blocks Beta's randomDisplayTick came to since this was last asked.
    pub fn take_display_hits(&mut self) -> Vec<(IVec3, u8, u8)> {
        std::mem::take(&mut self.display_hits)
    }
    pub fn clear(&mut self) {
        self.particles.clear();
        self.mod_particles.clear();
        #[cfg(not(target_arch = "wasm32"))]
        self.pictures.clear();
        self.display_hits.clear();
        self.accumulator = 0.;
        self.rain_accumulator = 0.;
        self.rain_tick = 0;
        self.tnt_accumulator = 0.;
    }
    fn spawn(
        &mut self,
        kind: Kind,
        position: DVec3,
        velocity: DVec3,
        large: bool,
        tint: Option<[f32; 3]>,
    ) {
        if self.dropped() {
            return;
        }
        // RenderGlobal.spawnParticle: nothing farther than 16 blocks from the view entity.
        // EntityRenderer.addRainParticles adds its splashes itself.
        if kind != Kind::Rain
            && self
                .viewer
                .is_some_and(|v| v.distance_squared(position) > 256.)
        {
            return;
        }
        let mut motion = DVec3::new(
            self.random.double() * 2. - 1.,
            self.random.double() * 2. - 1.,
            self.random.double() * 2. - 1.,
        ) * f64::from(0.4_f32);
        let speed = ((self.random.double() + self.random.double() + 1.) * 0.15) as f32;
        motion = motion / f64::from(motion.length() as f32) * f64::from(speed) * f64::from(0.4_f32)
            + DVec3::Y * f64::from(0.1_f32);
        let mut scale = (self.random.float() * 0.5 + 0.5) * 2.;
        let mut color = [1.; 3];
        let mut sprite = 48;
        let lifetime = match kind {
            Kind::Debris
            | Kind::Poof
            | Kind::Explode
            | Kind::Bubble
            | Kind::Splash
            | Kind::Burst
            | Kind::Letter => {
                unreachable!("death_burst supplies explode construction")
            }
            Kind::Rain => {
                motion.x *= f64::from(0.3_f32);
                motion.z *= f64::from(0.3_f32);
                motion.y = f64::from(self.random.double() as f32 * 0.2 + 0.1);
                sprite = 19 + self.random.int(4) as u32;
                (8. / (self.random.double() * 0.8 + 0.2)) as u32
            }
            Kind::Flame => {
                motion = motion * f64::from(0.01_f32) + velocity;
                (8. / (self.random.double() * 0.8 + 0.2)) as u32 + 4
            }
            Kind::Smoke | Kind::Dust => {
                motion = motion * f64::from(0.1_f32) + velocity;
                let factor = if large { 2.5 } else { 1. };
                scale *= 0.75 * factor;
                let value = self.random.float() * if kind == Kind::Smoke { 0.3 } else { 0.4 }
                    + if kind == Kind::Dust { 0.6 } else { 0. };
                color = if kind == Kind::Smoke {
                    [value; 3]
                } else {
                    tint.unwrap_or([1., 0., 0.])
                        .map(|c| c * (self.random.float() * 0.2 + 0.8) * value)
                };
                sprite = 7;
                ((8. / (self.random.double() * 0.8 + 0.2)) as u32 as f32 * factor) as u32
            }
            // EntityHeartFX: it ignores the velocity it's given and rises.
            Kind::Heart => {
                motion = motion * f64::from(0.01_f32) + DVec3::Y * 0.1;
                scale *= 0.75 * 2.;
                sprite = 80;
                16
            }
            // EntityNoteFX: as the heart but rising faster, coloured round the hue by pitch.
            Kind::Note => {
                motion = motion * f64::from(0.01_f32) + DVec3::Y * 0.2;
                let hue = velocity.x as f32;
                color = [0., 1. / 3., 2. / 3.].map(|offset| {
                    crate::lighting::java_sin((hue + offset) * std::f32::consts::PI * 2.) * 0.65
                        + 0.35
                });
                scale *= 0.75 * 2.;
                sprite = 64;
                6
            }
            Kind::Lava => {
                motion *= f64::from(0.8_f32);
                motion.y = f64::from(self.random.float() * 0.4 + 0.05);
                scale *= self.random.float() * 2. + 0.2;
                sprite = 49;
                (16. / (self.random.double() * 0.8 + 0.2)) as u32
            }
            // EntitySpellParticleFX with no speed of its own, coloured by RenderGlobal.
            Kind::Spell => {
                motion *= DVec3::new(
                    f64::from(0.1_f32),
                    f64::from(0.2_f32),
                    f64::from(0.1_f32),
                );
                scale *= 0.75;
                color = velocity.to_array().map(|c| c as f32);
                sprite = 128;
                (8. / (self.random.double() * 0.8 + 0.2)) as u32
            }
            Kind::Portal => {
                motion = velocity;
                let value = self.random.float() * 0.6 + 0.4;
                color = [value * 0.9, value * 0.3, value];
                scale = self.random.float() * 0.2 + 0.5;
                sprite = self.random.int(8) as u32;
                self.random.int(10) as u32 + 40
            }
        };
        self.particles.push(Particle {
            gravity: if kind == Kind::Rain { 0.06 } else { 0. },
            jitter: [0.; 2],
            radius: f64::from(if kind == Kind::Rain {
                0.01_f32
            } else {
                0.2_f32
            }) / 2.,
            kind,
            position,
            previous: position,
            start: position,
            velocity: motion,
            age: 0,
            lifetime,
            scale,
            tint: color,
            sprite,
        });
    }
    fn display_tick(&mut self, terrain: &Terrain, pos: IVec3) {
        let (id, meta) = terrain.block_state(pos);
        if self
            .watched
            .as_ref()
            .is_some_and(|watched| watched[usize::from(id)])
            && self.display_hits.len() < MAX_DISPLAY_HITS
        {
            self.display_hits.push((pos, id, meta));
        }
        match id {
            50 | 76 => {
                let mut tip = pos.as_dvec3() + DVec3::new(0.5, 0.7, 0.5);
                match meta {
                    1 => {
                        tip.x -= 0.27;
                        tip.y += 0.22;
                    }
                    2 => {
                        tip.x += 0.27;
                        tip.y += 0.22;
                    }
                    3 => {
                        tip.z -= 0.27;
                        tip.y += 0.22;
                    }
                    4 => {
                        tip.z += 0.27;
                        tip.y += 0.22;
                    }
                    _ => {}
                }
                if id == 50 {
                    self.spawn(Kind::Smoke, tip, DVec3::ZERO, false, None);
                    self.spawn(Kind::Flame, tip, DVec3::ZERO, false, None);
                } else {
                    let jitter = DVec3::new(
                        self.random.double() - 0.5,
                        self.random.double() - 0.5,
                        self.random.double() - 0.5,
                    ) * 0.2;
                    self.spawn(Kind::Dust, tip + jitter, DVec3::ZERO, false, None);
                }
            }
            51 => {
                let mask = crate::special_blocks::variant(terrain, pos, id);
                if mask & 16 != 0 {
                    for _ in 0..3 {
                        let p = pos.as_dvec3()
                            + DVec3::new(
                                self.random.double(),
                                self.random.double() * 0.5 + 0.5,
                                self.random.double(),
                            );
                        self.spawn(Kind::Smoke, p, DVec3::ZERO, true, None);
                    }
                } else {
                    for (i, side) in [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z, IVec3::Y]
                        .into_iter()
                        .enumerate()
                    {
                        let bit = if i == 4 { 32 } else { 1 << i };
                        if mask & bit == 0 {
                            continue;
                        }
                        for _ in 0..2 {
                            let mut local = DVec3::new(
                                self.random.double(),
                                self.random.double(),
                                self.random.double(),
                            );
                            let axis = if side.x != 0 {
                                0
                            } else if side.z != 0 {
                                2
                            } else {
                                1
                            };
                            local[axis] = if side[axis] > 0 {
                                1. - local[axis] * 0.1
                            } else {
                                local[axis] * 0.1
                            };
                            self.spawn(
                                Kind::Smoke,
                                pos.as_dvec3() + local,
                                DVec3::ZERO,
                                true,
                                None,
                            );
                        }
                    }
                }
            }
            90 => {
                for _ in 0..4 {
                    let mut p = pos.as_dvec3()
                        + DVec3::new(
                            self.random.double(),
                            self.random.double(),
                            self.random.double(),
                        );
                    let sign = if self.random.int(2) == 0 { -1. } else { 1. };
                    let mut velocity = DVec3::new(
                        self.random.double() - 0.5,
                        self.random.double() - 0.5,
                        self.random.double() - 0.5,
                    ) * 0.5;
                    let axis = if terrain.block(pos - IVec3::X) != 90
                        && terrain.block(pos + IVec3::X) != 90
                    {
                        0
                    } else {
                        2
                    };
                    p[axis] = f64::from(pos[axis]) + 0.5 + 0.25 * sign;
                    velocity[axis] = self.random.double() * 2. * sign;
                    self.spawn(Kind::Portal, p, velocity, false, None);
                }
            }
            // BlockRedstoneWire.randomDisplayTick: powered wire glows by its strength.
            55 if meta > 0 => {
                let x = f64::from(pos.x) + 0.5 + (f64::from(self.random.float()) - 0.5) * 0.2;
                let z = f64::from(pos.z) + 0.5 + (f64::from(self.random.float()) - 0.5) * 0.2;
                let power = f32::from(meta) / 15.;
                let tint = [
                    power * 0.6 + 0.4,
                    (power * power * 0.7 - 0.5).max(0.),
                    (power * power * 0.6 - 0.7).max(0.),
                ];
                let at = DVec3::new(x, f64::from(pos.y as f32 + 1. / 16.), z);
                self.spawn(Kind::Dust, at, DVec3::ZERO, false, Some(tint));
            }
            // BlockFurnace.randomDisplayTick: smoke and flame at the mouth of a lit one.
            62 => {
                let y = f64::from(pos.y as f32 + self.random.float() * 6. / 16.);
                let along = self.random.float() * 0.6 - 0.3;
                let (x, z) = (pos.x as f32 + 0.5, pos.z as f32 + 0.5);
                let at = match meta {
                    4 => DVec3::new(f64::from(x - 0.52), y, f64::from(z + along)),
                    5 => DVec3::new(f64::from(x + 0.52), y, f64::from(z + along)),
                    2 => DVec3::new(f64::from(x + along), y, f64::from(z - 0.52)),
                    3 => DVec3::new(f64::from(x + along), y, f64::from(z + 0.52)),
                    _ => return,
                };
                self.spawn(Kind::Smoke, at, DVec3::ZERO, false, None);
                self.spawn(Kind::Flame, at, DVec3::ZERO, false, None);
            }
            // BlockRedstoneOre.func_319_i: dust just off each face that isn't covered. Its
            // test of the height against zero keeps the underside's dust from showing.
            74 => {
                for face in 0..6 {
                    let mut at = DVec3::new(
                        f64::from(pos.x as f32 + self.random.float()),
                        f64::from(pos.y as f32 + self.random.float()),
                        f64::from(pos.z as f32 + self.random.float()),
                    );
                    let (normal, axis, far) = [
                        (IVec3::Y, 1, true),
                        (IVec3::NEG_Y, 1, false),
                        (IVec3::Z, 2, true),
                        (IVec3::NEG_Z, 2, false),
                        (IVec3::X, 0, true),
                        (IVec3::NEG_X, 0, false),
                    ][face];
                    if !crate::block::material::is_opaque_cube(terrain.block(pos + normal)) {
                        at[axis] = if far {
                            f64::from(pos[axis] + 1) + 1. / 16.
                        } else {
                            f64::from(pos[axis]) - 1. / 16.
                        };
                    }
                    let (low, high) = (pos.as_dvec3(), (pos + IVec3::ONE).as_dvec3());
                    if at.x < low.x
                        || at.x > high.x
                        || at.y < 0.
                        || at.y > high.y
                        || at.z < low.z
                        || at.z > high.z
                    {
                        self.spawn(Kind::Dust, at, DVec3::ZERO, false, None);
                    }
                }
            }
            // BlockFluid.randomDisplayTick: lava under open air spits a spark now and then.
            10 | 11 => {
                if terrain.block(pos + IVec3::Y) == 0 && self.random.int(100) == 0 {
                    let x = f64::from(pos.x as f32 + self.random.float());
                    let z = f64::from(pos.z as f32 + self.random.float());
                    self.spawn(
                        Kind::Lava,
                        DVec3::new(x, f64::from(pos.y) + 1., z),
                        DVec3::ZERO,
                        false,
                        None,
                    );
                }
            }
            // BlockRedstoneRepeater.randomDisplayTick: at a torch, the back one or the moving one.
            94 => {
                let jitter = |r: &mut Self| f64::from(r.random.float() - 0.5) * 0.2;
                let mut at = pos.as_dvec3() + DVec3::new(0.5, 0.4, 0.5);
                at.x += jitter(self);
                at.y += jitter(self);
                at.z += jitter(self);
                // Toward the fixed torch; the delay torch sits the other way by its setting.
                let back = match meta & 3 {
                    0 => DVec3::NEG_Z,
                    1 => DVec3::X,
                    2 => DVec3::Z,
                    _ => DVec3::NEG_X,
                };
                at += if self.random.int(2) == 0 {
                    back * 0.3125
                } else {
                    back * -[-0.0625, 1. / 16., 0.1875, 0.3125][usize::from(meta >> 2 & 3)]
                };
                self.spawn(Kind::Dust, at, DVec3::ZERO, false, None);
            }
            id if crate::late::is(id, crate::late::ENCHANTMENT_TABLE) => self.letters(terrain, pos),
            // BlockBrewingStand.randomDisplayTick: a wisp over the rod, brewing or not.
            _ if crate::late::is(id, crate::late::BREWING_STAND) => {
                let at = DVec3::new(
                    f64::from(pos.x as f32 + 0.4 + self.random.float() * 0.2),
                    f64::from(pos.y as f32 + 0.7 + self.random.float() * 0.3),
                    f64::from(pos.z as f32 + 0.4 + self.random.float() * 0.2),
                );
                self.spawn(Kind::Smoke, at, DVec3::ZERO, false, None);
            }
            _ => {}
        }
    }
    /// BlockEnchantmentTable.randomDisplayTick: letters from the bookshelves two blocks about a
    /// table that nothing stands before.
    fn letters(&mut self, terrain: &Terrain, table: IVec3) {
        for x in -2..=2_i32 {
            for z in -2..=2_i32 {
                if x.abs() < 2 && z.abs() < 2 || self.random.int(16) != 0 {
                    continue;
                }
                for y in 0..=1 {
                    if terrain.block(table + IVec3::new(x, y, z)) != crate::block::BOOKSHELF {
                        continue;
                    }
                    if terrain.block(table + IVec3::new(x / 2, y, z / 2)) != crate::block::AIR {
                        break;
                    }
                    let from = DVec3::new(
                        f64::from(x as f32 + self.random.float()) - 0.5,
                        f64::from(y as f32 - self.random.float() - 1.),
                        f64::from(z as f32 + self.random.float()) - 0.5,
                    );
                    if self.dropped() {
                        continue;
                    }
                    let shade = self.random.float() * 0.6 + 0.4;
                    let scale = self.random.float() * 0.5 + 0.2;
                    let position = table.as_dvec3() + DVec3::new(0.5, 2., 0.5);
                    self.particles.push(Particle {
                        gravity: 0.,
                        jitter: [0.; 2],
                        radius: 0.1,
                        kind: Kind::Letter,
                        position: position + from,
                        previous: position + from,
                        start: position,
                        velocity: from,
                        age: 0,
                        lifetime: (self.random.double() * 10.) as u32 + 30,
                        scale,
                        tint: [shade * 0.9, shade * 0.9, shade],
                        sprite: (self.random.double() * 26. + 1. + 224.) as u32,
                    });
                }
            }
        }
    }
    pub fn advance_rain(
        &mut self,
        dt: f64,
        terrain: &Terrain,
        viewer: DVec3,
        strength: f32,
        fancy: bool,
    ) {
        self.advance_rain_where(dt, terrain, viewer, strength, fancy, &|_, _| true);
    }

    /// `advance_rain` where rain does not fall everywhere: only the columns `wet` says it
    /// falls on are splashed. A mod's weather has rain under some clouds and not others.
    pub fn advance_rain_where(
        &mut self,
        dt: f64,
        terrain: &Terrain,
        viewer: DVec3,
        strength: f32,
        fancy: bool,
        wet: &dyn Fn(i32, i32) -> bool,
    ) {
        if strength <= 0. || terrain.lighting.dimension != 0 {
            self.rain_accumulator = 0.;
            return;
        }
        self.rain_accumulator += dt.clamp(0., 0.25);
        while self.rain_accumulator + 1e-12 >= 0.05 {
            self.rain_accumulator = (self.rain_accumulator - 0.05).max(0.);
            self.rain_tick = self.rain_tick.wrapping_add(1);
            let mut random = JavaRandom::new(self.rain_tick.wrapping_mul(312987231));
            let strength = if fancy { strength } else { strength / 2. };
            let center = viewer.floor().as_ivec3();
            let mut hits = 0;
            for _ in 0..(100. * strength * strength) as usize {
                let x = center.x + random.int(10) as i32 - random.int(10) as i32;
                let z = center.z + random.int(10) as i32 - random.int(10) as i32;
                let Some(top) = crate::weather::surface(terrain, x, z) else {
                    continue;
                };
                if (top - center.y).abs() > 10
                    || top <= 0
                    || !crate::weather::rainy_column(terrain, x, z)
                    || !wet(x, z)
                {
                    continue;
                }
                let dx = random.float();
                let dz = random.float();
                let pos = IVec3::new(x, top - 1, z);
                let (id, meta) = terrain.block_state(pos);
                let min_y =
                    crate::registry::block(id).map_or(0., |b| b.bounds[usize::from(meta)].min.y);
                let position = DVec3::new(
                    f64::from(x as f32 + dx),
                    f64::from(top as f32 + 0.1) - min_y,
                    f64::from(z as f32 + dz),
                );
                if matches!(id, 10 | 11) {
                    self.spawn(Kind::Smoke, position, DVec3::ZERO, false, None);
                } else if id != 0 {
                    hits += 1;
                    let _ = random.int(hits);
                    self.spawn(Kind::Rain, position, DVec3::ZERO, false, None);
                }
            }
        }
    }

    pub fn advance(&mut self, dt: f64, terrain: &Terrain, viewer: DVec3) {
        if self.dimension != Some(terrain.lighting.dimension) {
            self.clear();
            self.dimension = Some(terrain.lighting.dimension);
        }
        self.viewer = Some(viewer);
        self.accumulator += dt.clamp(0., 0.25);
        while self.accumulator + 1e-12 >= 0.05 {
            let mut trails = Vec::new();
            for particle in &mut self.particles {
                particle.tick_random(terrain, &mut self.random);
                // EntityLavaFX.onUpdate: less and less smoke as the spark ages.
                if particle.kind == Kind::Lava
                    && self.random.float() > particle.age as f32 / particle.lifetime as f32
                {
                    trails.push((particle.previous, particle.velocity));
                }
            }
            for (position, velocity) in trails {
                self.spawn(Kind::Smoke, position, velocity, false, None);
            }
            self.particles.retain(|p| {
                p.age <= p.lifetime
                    && terrain.chunks.contains_key(&(
                        (p.position.x.floor() as i32).div_euclid(16),
                        (p.position.z.floor() as i32).div_euclid(16),
                    ))
            });
            let lives = |p: &LiveModParticle| {
                p.age < p.spec.lifetime
                    && terrain.chunks.contains_key(&(
                        (p.spec.position.x.floor() as i32).div_euclid(16),
                        (p.spec.position.z.floor() as i32).div_euclid(16),
                    ))
            };
            for particle in &mut self.mod_particles {
                particle.tick(terrain);
            }
            self.mod_particles.retain(lives);
            #[cfg(not(target_arch = "wasm32"))]
            {
                for (particle, _) in &mut self.pictures {
                    particle.tick(terrain);
                }
                self.pictures.retain(|(particle, _)| lives(particle));
            }
            let center = viewer.floor().as_ivec3();
            // TileEntityMobSpawner ticks once per simulation tick, not randomly
            // through Block.randomDisplayTick. The multiplayer default is Pig.
            let spawners = crate::spawners::nearby(terrain, viewer);
            for pos in spawners {
                let point = pos.as_dvec3()
                    + DVec3::new(
                        self.random.float() as f64,
                        self.random.float() as f64,
                        self.random.float() as f64,
                    );
                self.spawn(Kind::Smoke, point, DVec3::ZERO, false, None);
                self.spawn(Kind::Flame, point, DVec3::ZERO, false, None);
            }
            for _ in 0..1000 {
                let offset = IVec3::new(
                    self.random.int(16) as i32 - self.random.int(16) as i32,
                    self.random.int(16) as i32 - self.random.int(16) as i32,
                    self.random.int(16) as i32 - self.random.int(16) as i32,
                );
                self.display_tick(terrain, center + offset);
            }
            self.accumulator = (self.accumulator - 0.05).max(0.);
        }
    }
    pub fn build(&self, terrain: &Terrain, origin: DVec3, forward: Vec3) -> Mesh {
        let partial = (self.accumulator / 0.05) as f32;
        let mut mesh = Mesh::default();
        for p in &self.mod_particles {
            let spec = &p.spec;
            let scale = p.scale(partial);
            let position = p.previous.lerp(spec.position, f64::from(partial));
            let light = terrain.brightness(spec.position.floor().as_ivec3(), 0);
            let start = mesh.vertices.len();
            let [u, v] = crate::assets::atlas_uv(u32::from(spec.tile), 0., 0.);
            crate::object_mesh::sprite(
                &mut mesh,
                (position - origin).as_vec3(),
                forward,
                0.2 * spec.size * scale,
                -0.5,
                [u, v, 0.999 / 16., 0.999 / crate::assets::ATLAS_ROWS as f32],
                19.,
                0,
                light,
            );
            for vertex in &mut mesh.vertices[start..] {
                vertex.tint = std::array::from_fn(|i| vertex.tint[i] * spec.tint[i]);
                if spec.flip {
                    vertex.uv[0] = 2. * u + 0.999 / 16. - vertex.uv[0];
                }
            }
        }
        let mut particles: Vec<_> = self.particles.iter().collect();
        particles.sort_unstable_by(|a, b| {
            b.position
                .distance_squared(origin)
                .total_cmp(&a.position.distance_squared(origin))
        });
        for p in particles {
            let age = p.age as f32 + partial;
            let progress = (age / p.lifetime as f32).clamp(0., 1.);
            let scale = p.scale
                * match p.kind {
                    Kind::Flame => 1. - progress * progress * 0.5,
                    Kind::Debris
                    | Kind::Poof
                    | Kind::Explode
                    | Kind::Bubble
                    | Kind::Splash
                    | Kind::Spell
                    | Kind::Letter
                    | Kind::Rain => 1.,
                    Kind::Portal => 1. - (1. - progress) * (1. - progress),
                    Kind::Lava => 1. - progress * progress,
                    _ => (progress * 32.).clamp(0., 1.),
                };
            let position = p.previous.lerp(p.position, f64::from(partial));
            if p.kind == Kind::Burst {
                let picture = (age * 15. / p.lifetime as f32) as u32;
                if picture <= 15 {
                    let start = mesh.vertices.len();
                    crate::object_mesh::sprite(
                        &mut mesh,
                        (position - origin).as_vec3(),
                        forward,
                        4. * p.scale,
                        -0.5,
                        [
                            (picture % 4) as f32 / 4.,
                            (picture / 4) as f32 / 4.,
                            0.24975,
                            0.24975,
                        ],
                        crate::entity_mesh::BARE,
                        crate::assets::Skin::Explosion as u32 | crate::entity_mesh::CLEAR,
                        1.,
                    );
                    for v in &mut mesh.vertices[start..] {
                        v.tint = p.tint;
                    }
                }
                continue;
            }
            if matches!(p.kind, Kind::Debris | Kind::Poof) {
                let light =
                    terrain.brightness((p.position + DVec3::Y * 0.032).floor().as_ivec3(), 0);
                let start = mesh.vertices.len();
                crate::object_mesh::sprite(
                    &mut mesh,
                    (position - origin).as_vec3(),
                    forward,
                    0.2 * p.scale,
                    -0.5,
                    {
                        // A quarter of a tile: of the item icons, or of the terrain atlas,
                        // which has `ATLAS_ROWS` rows.
                        let rows = if p.kind == Kind::Poof {
                            16.
                        } else {
                            crate::assets::ATLAS_ROWS as f32
                        };
                        [
                            (p.sprite % 16) as f32 / 16. + p.jitter[0] / 64.,
                            ((p.sprite / 16) as f32 + p.jitter[1] / 4.) / rows,
                            0.999 / 64.,
                            0.999 / (4. * rows),
                        ]
                    },
                    // EntitySlimeFX draws from the item icons (getFXLayer 2).
                    if p.kind == Kind::Poof { 17. } else { 19. },
                    0,
                    light,
                );
                for v in &mut mesh.vertices[start..] {
                    v.tint = std::array::from_fn(|i| v.tint[i] * p.tint[i]);
                }
                #[cfg(debug_assertions)]
                pack_inputs(
                    &mut mesh.vertices[start..],
                    terrain,
                    p.position + DVec3::Y * 0.032,
                    p.tint,
                    0.,
                );
                continue;
            }
            let light = terrain.brightness((p.position + DVec3::Y * 0.132).floor().as_ivec3(), 0);
            let light = match p.kind {
                Kind::Flame => light * progress + (1. - progress),
                Kind::Portal => light * (1. - progress.powi(4)) + progress.powi(4),
                Kind::Letter => light * (1. - progress.powi(4)) + progress.powi(4),
                Kind::Lava => 1.,
                _ => light,
            };
            let sprite = if matches!(p.kind, Kind::Smoke | Kind::Dust | Kind::Explode)
                && (p.kind != Kind::Explode || p.age > 0)
            {
                7 - p
                    .age
                    .saturating_mul(8)
                    .checked_div(p.lifetime)
                    .unwrap_or(8)
                    .min(7)
            } else if p.kind == Kind::Spell {
                // EntitySpellParticleFX.onUpdate: from the largest speck to the smallest.
                p.sprite + 7 - (p.age * 8).checked_div(p.lifetime).unwrap_or(7).min(7)
            } else {
                p.sprite
            };
            let start = mesh.vertices.len();
            crate::object_mesh::sprite(
                &mut mesh,
                (position - origin).as_vec3(),
                forward,
                0.2 * scale,
                -0.5,
                [
                    (sprite % 16) as f32 / 16.,
                    (sprite / 16) as f32 / 16.,
                    0.999 / 16.,
                    0.999 / 16.,
                ],
                18.,
                crate::assets::Skin::Particles as u32,
                light,
            );
            for v in &mut mesh.vertices[start..] {
                v.tint = std::array::from_fn(|i| v.tint[i] * p.tint[i]);
                v.uv[0] = 2. * (sprite % 16) as f32 / 16. + 0.999 / 16. - v.uv[0];
            }
            // How far each self-lit kind's brightness is its own, as above.
            #[cfg(debug_assertions)]
            pack_inputs(
                &mut mesh.vertices[start..],
                terrain,
                p.position + DVec3::Y * 0.132,
                p.tint,
                match p.kind {
                    Kind::Flame => 1. - progress,
                    Kind::Portal | Kind::Letter => progress.powi(4),
                    Kind::Lava => 1.,
                    _ => 0.,
                },
            );
        }
        mesh
    }
}

/// A shader pack lights particles itself. It gets the particle's own colour
/// and the block and sky light where it is, instead of the brightness baked
/// into `tint`. `glow` raises block light for the kinds that shine on their
/// own. Unloaded terrain leaves the baked colour for the renderer to pass on.
#[cfg(debug_assertions)]
fn pack_inputs(
    vertices: &mut [crate::mesh::Vertex],
    terrain: &Terrain,
    position: DVec3,
    tint: [f32; 3],
    glow: f32,
) {
    let Some([block, sky]) = terrain.prism_light(position.floor().as_ivec3()) else {
        return;
    };
    let block = block.max((glow.clamp(0., 1.) * 15.).round() as u8);
    let [r, g, b] = tint.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    for vertex in vertices {
        vertex.prism.color = [r, g, b, 255];
        vertex.prism.light = [block, sky].map(|level| 8 + 16 * level);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rain_tests;
