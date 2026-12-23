//! Entities in native singleplayer: EntityItem, EntityFallingSand, EntityTNTPrimed,
//! EntityArrow, EntitySnowball, EntityEgg and the mobs (`world_mobs`), with their chunk NBT.
//! What they do to the world (pickup, landing) lives in `local_world`.
use crate::{
    biome::JavaRandom,
    block,
    drop_physics::{self, Motion},
    entities,
    geometry::BoundingBox,
    inventory::ItemStack,
    lighting::{java_cos, java_sin},
    movement_environment::{blocks, lava, water_current_box},
    nbt::Tag,
    terrain::Terrain,
};
use glam::{DVec3, IVec3};

/// EntityMinecart's own state.
pub(crate) struct Minecart {
    /// Entity.rand.
    pub(crate) rand: JavaRandom,
    /// minecartType: 0 to ride, 1 a chest, 2 a furnace.
    pub(crate) cart: u8,
    /// minecartCurrentDamage, minecartTimeSinceHit and minecartRockDirection.
    pub(crate) damage: i32,
    pub(crate) since_hit: i32,
    pub(crate) rock: i32,
    /// field_856_i: turned round to face back the way it goes.
    pub(crate) flipped: bool,
    /// A furnace cart's fuel and pushX and pushZ.
    pub(crate) fuel: i32,
    pub(crate) push: [f64; 2],
    /// A chest cart's 27 slots (cargoItems).
    pub(crate) cargo: Vec<Option<ItemStack>>,
}

impl Minecart {
    fn new(cart: u8, seed: u64) -> Box<Self> {
        Box::new(Self {
            rand: JavaRandom::new(seed as i64),
            cart,
            damage: 0,
            since_hit: 0,
            rock: 1,
            flipped: false,
            fuel: 0,
            push: [0.; 2],
            cargo: vec![None; 27],
        })
    }
}

/// EntityBoat's own state.
pub(crate) struct Boat {
    /// Entity.rand.
    pub(crate) rand: JavaRandom,
    /// boatCurrentDamage, boatTimeSinceHit and boatRockDirection.
    pub(crate) damage: i32,
    pub(crate) since_hit: i32,
    pub(crate) rock: i32,
    /// Entity.inWater and isFirstUpdate, for the splash going in.
    pub(crate) in_water: bool,
    pub(crate) fresh: bool,
}

/// EntityArrow's own state, which EntitySnowball and EntityEgg share (they never stick, so
/// their ground fields stay as they start).
pub(crate) struct Arrow {
    /// Entity.rand.
    pub(crate) rand: JavaRandom,
    /// xTile, yTile and zTile, and the block and metadata it stuck in.
    pub(crate) tile: IVec3,
    pub(crate) in_tile: u8,
    pub(crate) in_data: u8,
    pub(crate) in_ground: bool,
    pub(crate) shake: i32,
    /// doesArrowBelongToPlayer: only these can be picked up.
    pub(crate) player: bool,
    /// The shooter, to blame and be knocked back from, where it was last seen, and whether
    /// it's an EntityMob; not saved. Java keeps blaming a shooter that's gone.
    pub(crate) owner: Option<crate::world_mobs::Target>,
    pub(crate) owner_at: DVec3,
    pub(crate) owner_monster: bool,
    pub(crate) ground_ticks: i32,
    pub(crate) air_ticks: i32,
    pub(crate) in_water: bool,
    pub(crate) first_update: bool,
    pub(crate) previous_yaw: f32,
    pub(crate) previous_pitch: f32,
    /// arrowCritical of Beta 1.8: loosed from a bow fully drawn. Not saved.
    pub(crate) critical: bool,
}

pub(crate) enum Kind {
    /// EntityItem.
    Item {
        stack: ItemStack,
        age: i32,
        /// delayBeforeCanPickup.
        delay: i32,
        health: i32,
    },
    /// EntityFallingSand.
    Falling {
        block: u8,
        time: i32,
    },
    /// EntityTNTPrimed: ticks left before it explodes.
    Tnt {
        fuse: i32,
    },
    /// An EntityLiving.
    Mob(Box<crate::world_mobs::Living>),
    Arrow(Box<Arrow>),
    /// EntitySnowball, or EntityEgg when `egg`.
    Thrown {
        egg: bool,
        flight: Box<Arrow>,
    },
    /// EntityPotion of Release 1.0, by the damage value of the bottle thrown.
    Potion {
        damage: u16,
        flight: Box<Arrow>,
    },
    /// EntityFireball, pushed on by `accel` (field_9405_b, c and d) every tick; a blaze's
    /// EntitySmallFireball when `small`.
    Fireball {
        flight: Box<Arrow>,
        accel: DVec3,
        small: bool,
    },
    /// EntityPainting: which EnumArt, which way it faces (0 north to 3 east, clockwise from
    /// south's opposite), the block it hangs on, and the ticks to its next check
    /// (field_695_c).
    Painting {
        art: u8,
        direction: u8,
        tile: IVec3,
        check: i32,
    },
    Boat(Box<Boat>),
    Minecart(Box<Minecart>),
    /// EntityXPOrb of Release 1.0: xpValue, xpOrbAge, xpOrbHealth, xpColor, and how big it is
    /// (setSize: 0.5, and 0.25 once it has been saved).
    Orb {
        value: i32,
        age: i32,
        health: i32,
        color: i32,
        size: f32,
    },
    /// EntityFish: its flight, ticksCatchable, and the entity it caught (bobber).
    Fish {
        flight: Box<Arrow>,
        catchable: i32,
        bobber: Option<crate::world_mobs::Target>,
    },
    /// What Release 1.0's End has, and the way there.
    End(crate::world_end::Thing),
}

pub(crate) struct Entity {
    pub(crate) kind: Kind,
    pub(crate) position: DVec3,
    /// prevPosX/Y/Z, where the renderer starts between ticks.
    pub(crate) previous: DVec3,
    pub(crate) motion: Motion,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) fall_distance: f32,
    pub(crate) air: i16,
    pub(crate) fire: i32,
    pub(crate) dead: bool,
    /// Entity.ridingEntity, by ID.
    pub(crate) riding: Option<i32>,
    /// Entity.riddenByEntity.
    pub(crate) rider: Option<crate::world_mobs::Target>,
}

impl Entity {
    /// `seed` starts Entity.rand, a new Random() of its own.
    fn new(kind: Kind, at: DVec3, velocity: DVec3, yaw: f32, seed: u64) -> Self {
        let mut motion = Motion::seeded(seed);
        motion.velocity = velocity;
        Self {
            kind,
            position: at,
            previous: at,
            motion,
            yaw,
            pitch: 0.,
            fall_distance: 0.,
            air: 300,
            fire: 0,
            dead: false,
            riding: None,
            rider: None,
        }
    }

    /// The EntityItem constructor: Math.random picks the yaw and, unless given, the motion.
    pub(crate) fn item(
        at: DVec3,
        stack: ItemStack,
        motion: Option<DVec3>,
        delay: i32,
        math: &mut JavaRandom,
        seed: u64,
    ) -> Self {
        // The bob phase (field_432_ae), drawn first; Oxide's renderer keeps its own.
        math.double();
        let yaw = (math.double() * 360.) as f32;
        let mut spread =
            || f64::from((math.double() * f64::from(0.2_f32) - f64::from(0.1_f32)) as f32);
        let x = spread();
        let z = spread();
        let kind = Kind::Item {
            stack,
            age: 0,
            delay,
            health: 5,
        };
        let velocity = motion.unwrap_or(DVec3::new(x, f64::from(0.2_f32), z));
        Self::new(kind, at, velocity, yaw, seed)
    }

    /// EntityXPOrb(World, x, y, z, value) with the motion its constructor drew.
    pub(crate) fn orb(at: DVec3, value: i32, velocity: DVec3, yaw: f32, seed: u64) -> Self {
        let kind = Kind::Orb {
            value,
            age: 0,
            health: 5,
            color: 0,
            size: 0.5,
        };
        Self::new(kind, at, velocity, yaw, seed)
    }

    /// A mob standing at `feet`.
    pub(crate) fn mob(
        living: Box<crate::world_mobs::Living>,
        feet: DVec3,
        yaw: f32,
        seed: u64,
    ) -> Self {
        Self::new(Kind::Mob(living), feet, DVec3::ZERO, yaw, seed)
    }

    /// EntityArrow(World, EntityLiving): from the shooter's eyes, a little to the side and below,
    /// flying where it looks at 1.5 with a spread of 1.
    pub(crate) fn arrow(
        eyes: DVec3,
        yaw: f32,
        pitch: f32,
        owner: Option<crate::world_mobs::Target>,
        player: bool,
        seed: u64,
    ) -> Self {
        let pi = std::f32::consts::PI;
        let (y, p) = (yaw / 180. * pi, pitch / 180. * pi);
        let at = DVec3::new(
            eyes.x - f64::from(java_cos(y) * 0.16),
            eyes.y - f64::from(0.1_f32),
            eyes.z - f64::from(java_sin(y) * 0.16),
        );
        let mut entity = Self::bare_arrow(at, owner, player, eyes, seed);
        let heading = DVec3::new(
            f64::from(-java_sin(y) * java_cos(p)),
            f64::from(-java_sin(p)),
            f64::from(java_cos(y) * java_cos(p)),
        );
        entity.aim(heading, 1.5, 1.);
        entity
    }

    /// EntityArrow(World, x, y, z), as a dispenser fires it: no owner, and the player can pick
    /// it up.
    pub(crate) fn loose_arrow(at: DVec3, seed: u64) -> Self {
        Self::bare_arrow(at, None, true, at, seed)
    }

    /// EntitySnowball or EntityEgg (World, EntityLiving): from the thrower's eyes, as an arrow
    /// leaves a bow.
    pub(crate) fn thrown(
        eyes: DVec3,
        yaw: f32,
        pitch: f32,
        thrower: Option<crate::world_mobs::Target>,
        egg: bool,
        seed: u64,
    ) -> Self {
        let pi = std::f32::consts::PI;
        let (y, p) = (yaw / 180. * pi, pitch / 180. * pi);
        let at = DVec3::new(
            eyes.x - f64::from(java_cos(y) * 0.16),
            eyes.y - f64::from(0.1_f32),
            eyes.z - f64::from(java_sin(y) * 0.16),
        );
        let mut entity = Self::loose_thrown(at, egg, seed);
        if let Kind::Thrown { flight, .. } = &mut entity.kind {
            (flight.owner, flight.owner_at) = (thrower, eyes);
        }
        let heading = DVec3::new(
            f64::from(-java_sin(y) * java_cos(p) * 0.4),
            f64::from(-java_sin(p) * 0.4),
            f64::from(java_cos(y) * java_cos(p) * 0.4),
        );
        entity.aim(heading, 1.5, 1.);
        entity
    }

    /// EntityPotion(World, EntityLiving, int) of Release 1.0: from the thrower's eyes as a
    /// snowball, but at half a block a tick and aimed 20 degrees higher than they look.
    pub(crate) fn potion(
        eyes: DVec3,
        yaw: f32,
        pitch: f32,
        thrower: Option<crate::world_mobs::Target>,
        damage: u16,
        seed: u64,
    ) -> Self {
        let turn = |degrees: f32| degrees / 180. * std::f32::consts::PI;
        let (y, p) = (turn(yaw), turn(pitch));
        let at = DVec3::new(
            eyes.x - f64::from(java_cos(y) * 0.16),
            eyes.y - f64::from(0.1_f32),
            eyes.z - f64::from(java_sin(y) * 0.16),
        );
        let mut entity = Self::loose_potion(at, damage, seed);
        if let Kind::Potion { flight, .. } = &mut entity.kind {
            (flight.owner, flight.owner_at) = (thrower, eyes);
        }
        let heading = DVec3::new(
            f64::from(-java_sin(y) * java_cos(p) * 0.4),
            f64::from(-java_sin(turn(pitch - 20.)) * 0.4),
            f64::from(java_cos(y) * java_cos(p) * 0.4),
        );
        entity.aim(heading, 0.5, 1.);
        entity
    }

    /// EntityPotion(World, x, y, z, int), as a dispenser fires it.
    pub(crate) fn loose_potion(at: DVec3, damage: u16, seed: u64) -> Self {
        let mut entity = Self::bare_arrow(at, None, false, at, seed);
        if let Kind::Arrow(flight) = entity.kind {
            entity.kind = Kind::Potion { damage, flight };
        }
        entity
    }

    /// EntityFish(World, EntityPlayer): from the angler's eyes, as a snowball is thrown.
    pub(crate) fn hook(eyes: DVec3, yaw: f32, pitch: f32, seed: u64) -> Self {
        let player = Some(crate::world_mobs::Target::Player);
        let mut entity = Self::thrown(eyes, yaw, pitch, player, false, seed);
        let kind = std::mem::replace(&mut entity.kind, Kind::Tnt { fuse: 0 });
        if let Kind::Thrown { flight, .. } = kind {
            entity.kind = Kind::Fish {
                flight,
                catchable: 0,
                bobber: None,
            };
        }
        entity
    }

    /// EntityFireball(World, EntityLiving, dx, dy, dz): at its shooter, heading along the
    /// direction, shaken by its own random, at a tenth of a block a tick per tick.
    pub(crate) fn fireball(
        at: DVec3,
        yaw: f32,
        pitch: f32,
        shooter: crate::world_mobs::Target,
        towards: DVec3,
        seed: u64,
    ) -> Self {
        let mut entity = Self::bare_arrow(at, Some(shooter), false, at, seed);
        (entity.yaw, entity.pitch) = (yaw, pitch);
        if let Kind::Arrow(mut flight) = entity.kind {
            let mut d = towards;
            for i in 0..3 {
                d[i] += flight.rand.gaussian() * 0.4;
            }
            let length = f64::from(d.length() as f32);
            flight.previous_yaw = yaw;
            flight.previous_pitch = pitch;
            entity.kind = Kind::Fireball {
                flight,
                accel: d / length * 0.1,
                small: false,
            };
        }
        entity
    }

    /// EntitySmallFireball(World, EntityLiving, dx, dy, dz).
    pub(crate) fn small_fireball(
        at: DVec3,
        yaw: f32,
        pitch: f32,
        shooter: crate::world_mobs::Target,
        towards: DVec3,
        seed: u64,
    ) -> Self {
        let mut entity = Self::fireball(at, yaw, pitch, shooter, towards, seed);
        if let Kind::Fireball { small, flight, .. } = &mut entity.kind {
            *small = true;
            flight.owner_monster = true;
        }
        entity
    }

    /// EntityFireball.attackEntityFrom by something looking along `look`: it flies that way.
    pub(crate) fn deflect(&mut self, look: DVec3) {
        if let Kind::Fireball { accel, .. } = &mut self.kind {
            self.motion.velocity = look;
            *accel = look * 0.1;
        }
    }

    /// EntitySnowball or EntityEgg (World, x, y, z), as a dispenser fires it.
    pub(crate) fn loose_thrown(at: DVec3, egg: bool, seed: u64) -> Self {
        let mut entity = Self::bare_arrow(at, None, false, at, seed);
        if let Kind::Arrow(flight) = entity.kind {
            entity.kind = Kind::Thrown { egg, flight };
        }
        entity
    }

    fn bare_arrow(
        at: DVec3,
        owner: Option<crate::world_mobs::Target>,
        player: bool,
        owner_at: DVec3,
        seed: u64,
    ) -> Self {
        let arrow = Arrow {
            rand: JavaRandom::new(seed as i64),
            tile: IVec3::splat(-1),
            in_tile: 0,
            in_data: 0,
            in_ground: false,
            shake: 0,
            player,
            owner,
            owner_at,
            owner_monster: false,
            ground_ticks: 0,
            air_ticks: 0,
            in_water: false,
            first_update: true,
            previous_yaw: 0.,
            previous_pitch: 0.,
            critical: false,
        };
        Self::new(Kind::Arrow(Box::new(arrow)), at, DVec3::ZERO, 0., seed)
    }

    /// EntityArrow.setArrowHeading (and the snowball's and egg's): along `heading` at
    /// `speed`, spread by `spread`.
    pub(crate) fn aim(&mut self, heading: DVec3, speed: f32, spread: f32) {
        let (Kind::Arrow(arrow)
        | Kind::Thrown { flight: arrow, .. }
        | Kind::Potion { flight: arrow, .. }) = &mut self.kind
        else {
            return;
        };
        let length = f64::from(heading.length() as f32);
        let mut v = heading / length;
        for i in 0..3 {
            v[i] += arrow.rand.gaussian() * f64::from(0.0075_f32) * f64::from(spread);
        }
        v *= f64::from(speed);
        self.motion.velocity = v;
        let across = f64::from((v.x * v.x + v.z * v.z).sqrt() as f32);
        self.yaw = (v.x.atan2(v.z) * 180. / f64::from(std::f32::consts::PI)) as f32;
        self.pitch = (v.y.atan2(across) * 180. / f64::from(std::f32::consts::PI)) as f32;
        arrow.previous_yaw = self.yaw;
        arrow.previous_pitch = self.pitch;
        arrow.ground_ticks = 0;
    }

    pub(crate) fn arrow_mut(&mut self) -> Option<&mut Arrow> {
        match &mut self.kind {
            Kind::Arrow(arrow) => Some(arrow),
            _ => None,
        }
    }

    /// The flight of an arrow, snowball, egg or fireball.
    pub(crate) fn flight_mut(&mut self) -> Option<&mut Arrow> {
        match &mut self.kind {
            Kind::Arrow(arrow)
            | Kind::Thrown { flight: arrow, .. }
            | Kind::Potion { flight: arrow, .. }
            | Kind::Fireball { flight: arrow, .. }
            | Kind::Fish { flight: arrow, .. } => Some(arrow),
            _ => None,
        }
    }

    /// EntityPainting(World, x, y, z, direction) with `art` already chosen: hung on `tile`.
    pub(crate) fn painting(tile: IVec3, direction: u8, art: u8, seed: u64) -> Self {
        let (centre, _) = painting_place(tile, direction, art);
        let kind = Kind::Painting {
            art,
            direction,
            tile,
            check: 0,
        };
        Self::new(kind, centre, DVec3::ZERO, f32::from(direction) * 90., seed)
    }

    /// EntityBoat(World, x, y, z): standing on y, at rest.
    pub(crate) fn boat(at: DVec3, seed: u64) -> Self {
        let boat = Box::new(Boat {
            rand: JavaRandom::new(seed as i64),
            damage: 0,
            since_hit: 0,
            rock: 1,
            in_water: false,
            fresh: true,
        });
        let centre = at + DVec3::Y * f64::from(0.3_f32);
        Self::new(Kind::Boat(boat), centre, DVec3::ZERO, 0., seed)
    }

    /// EntityMinecart(World, x, y, z, type) from ItemMinecart: in the middle of the rail.
    pub(crate) fn minecart(rail: IVec3, cart: u8, seed: u64) -> Self {
        let at = rail.as_vec3() + glam::Vec3::splat(0.5);
        let at = at.as_dvec3();
        let mut entity = Self::new(
            Kind::Minecart(Minecart::new(cart, seed)),
            at + DVec3::Y * f64::from(0.35_f32),
            DVec3::ZERO,
            0.,
            seed,
        );
        entity.previous = at;
        entity
    }

    /// Entity.yOffset for a boat or minecart: half its height.
    pub(crate) fn y_offset(&self) -> f64 {
        match self.kind {
            Kind::Minecart(_) => f64::from(0.7_f32 / 2.),
            _ => f64::from(0.3_f32),
        }
    }

    /// EntityList has no name for EntityEgg, EntityPotion or EntityFireball, so they aren't
    /// saved.
    pub(crate) fn saved(&self) -> bool {
        !matches!(
            self.kind,
            Kind::Thrown { egg: true, .. }
                | Kind::Potion { .. }
                | Kind::Fireball { .. }
                | Kind::Fish { .. }
        )
    }

    /// The EntityFallingSand constructor: at rest in the block's centre.
    pub(crate) fn falling(at: DVec3, block: u8, seed: u64) -> Self {
        Self::new(Kind::Falling { block, time: 0 }, at, DVec3::ZERO, 0., seed)
    }

    /// The EntityTNTPrimed constructor: Math.random picks a nudge sideways, which Java turns
    /// by the angle in radians read as degrees, then it hops up. 80 ticks of fuse.
    pub(crate) fn tnt(at: DVec3, math: &mut JavaRandom, seed: u64) -> Self {
        let angle = (math.double() * f64::from(std::f32::consts::PI) * 2.) as f32;
        let turn = angle * std::f32::consts::PI / 180.;
        let velocity = DVec3::new(
            f64::from(-java_sin(turn) * 0.02),
            f64::from(0.2_f32),
            f64::from(-java_cos(turn) * 0.02),
        );
        Self::new(Kind::Tnt { fuse: 80 }, at, velocity, 0., seed)
    }

    /// EntityTNTPrimed.onUpdate: it falls and bounces as a falling block does, and explodes
    /// once the fuse has run out. Returns whether it exploded.
    pub(crate) fn tick_tnt(&mut self, terrain: &Terrain, boats: &[BoundingBox]) -> bool {
        // It keeps bouncing where a falling block would land.
        self.motion.landed = false;
        self.motion
            .tick_among(&mut self.position, terrain, true, boats);
        let Kind::Tnt { fuse } = &mut self.kind else {
            return false;
        };
        *fuse -= 1;
        if *fuse < 0 {
            self.dead = true;
        }
        self.dead
    }

    /// The entity's box (boundingBox).
    pub(crate) fn bounds(&self) -> BoundingBox {
        match self.kind {
            Kind::End(ref thing) => match self.as_dragon() {
                // As far as any of its parts reaches, for whoever looks for what is near.
                Some(dragon) if dragon.ticks > 0 => (0..crate::world_end::PARTS)
                    .map(|part| dragon.part_box(part))
                    .fold(thing.bounds(self.position), |all, part| BoundingBox {
                        min: all.min.min(part.min),
                        max: all.max.max(part.max),
                    }),
                _ => thing.bounds(self.position),
            },
            Kind::Mob(_) => self.mob_bounds(),
            Kind::Arrow(_) => {
                let half = DVec3::new(0.25, 0., 0.25);
                BoundingBox {
                    min: self.position - half,
                    max: self.position + half + DVec3::Y * 0.5,
                }
            }
            Kind::Thrown { .. } | Kind::Potion { .. } | Kind::Fish { .. } => {
                let half = DVec3::new(0.125, 0., 0.125);
                BoundingBox {
                    min: self.position - half,
                    max: self.position + half + DVec3::Y * 0.25,
                }
            }
            Kind::Fireball { small: true, .. } => {
                let half = DVec3::new(0.15625, 0., 0.15625);
                BoundingBox {
                    min: self.position - half,
                    max: self.position + half + DVec3::Y * 0.3125,
                }
            }
            Kind::Fireball { .. } => {
                let half = DVec3::new(0.5, 0., 0.5);
                BoundingBox {
                    min: self.position - half,
                    max: self.position + half + DVec3::Y,
                }
            }
            Kind::Painting {
                art,
                direction,
                tile,
                ..
            } => painting_place(tile, direction, art).1,
            // setSize(1.5, 0.6) and (0.98, 0.7), with yOffset half the height.
            Kind::Boat(_) | Kind::Minecart(_) => {
                let (width, height) = match self.kind {
                    Kind::Boat(_) => (1.5_f32, 0.6_f32),
                    _ => (0.98, 0.7),
                };
                let half = f64::from(width / 2.);
                let min = self.position - DVec3::new(half, self.y_offset(), half);
                BoundingBox {
                    min,
                    max: DVec3::new(
                        min.x + half * 2.,
                        min.y + f64::from(height),
                        min.z + half * 2.,
                    ),
                }
            }
            // yOffset is half its height, so it is about its position.
            Kind::Orb { size, .. } => {
                let half = DVec3::splat(f64::from(size / 2.));
                BoundingBox {
                    min: self.position - half,
                    max: self.position + half,
                }
            }
            _ => drop_physics::bounds(self.position, !matches!(self.kind, Kind::Item { .. })),
        }
    }

    /// How the session's entity store shows it.
    pub(crate) fn shown(&self) -> entities::Kind {
        match self.kind {
            Kind::Item { stack, .. } => entities::Kind::Item {
                id: stack.id as i16,
                damage: stack.damage as i16,
                count: stack.count,
            },
            Kind::Falling { block, .. } => entities::Kind::Object {
                kind: if block == block::GRAVEL { 71 } else { 70 },
            },
            Kind::Tnt { .. } => entities::Kind::Object { kind: 50 },
            Kind::End(ref thing) => thing.shown(),
            Kind::Mob(ref living) => entities::Kind::Mob(living.species.protocol()),
            Kind::Arrow(_) => entities::Kind::Object { kind: 60 },
            Kind::Fireball { small, .. } => entities::Kind::Object {
                kind: if small { 64 } else { 63 },
            },
            Kind::Potion { damage, .. } => entities::Kind::Potion(damage),
            Kind::Thrown { egg, .. } => entities::Kind::Object {
                kind: if egg { 62 } else { 61 },
            },
            // EntityList's number for an orb, which no object of Beta's has.
            Kind::Orb { .. } => entities::Kind::Object { kind: 2 },
            Kind::Boat(_) => entities::Kind::Object { kind: 1 },
            Kind::Fish { .. } => entities::Kind::Object { kind: 90 },
            Kind::Minecart(ref m) => entities::Kind::Object { kind: 10 + m.cart },
            Kind::Painting { art, direction, .. } => {
                let (title, width, height, ..) = &crate::object_mesh::arts()[usize::from(art)];
                entities::Kind::Painting {
                    title: title.clone(),
                    direction,
                    width: *width,
                    height: *height,
                }
            }
        }
    }

    /// EntityItem.attackEntityFrom. Falling blocks and TNT take no damage.
    pub(crate) fn hurt(&mut self, amount: i32) {
        if let Kind::Item { health, .. } | Kind::Orb { health, .. } = &mut self.kind {
            *health -= amount;
            if *health <= 0 {
                self.dead = true;
            }
        }
    }

    /// Entity.onEntityUpdate, then EntityItem.onUpdate through its move. Returns whether it is
    /// in water, and the pitch of the fizz when lava threw it up.
    pub(crate) fn tick_item(
        &mut self,
        terrain: &Terrain,
        boats: &[BoundingBox],
    ) -> (bool, Option<f32>) {
        let bb = drop_physics::bounds(self.position, false);
        let in_water = water_current_box(terrain, bb).0;
        if in_water {
            self.fall_distance = 0.;
            self.fire = 0;
        }
        if self.fire > 0 {
            if self.fire % 20 == 0 {
                self.hurt(1);
            }
            self.fire -= 1;
        }
        // Entity.handleLavaMovement: lava in the box shrunk by 0.1 across and 0.4 up and down
        // (which turns an item's box inside out, as in Java).
        let inset = DVec3::new(0.1_f32.into(), 0.4_f32.into(), 0.1_f32.into());
        let lava_box = BoundingBox {
            min: bb.min + inset,
            max: bb.max - inset,
        };
        if blocks(lava_box).any(|p| lava(terrain.block(p))) {
            self.hurt(4);
            self.fire = 600;
        }
        if self.position.y < -64. {
            self.dead = true;
        }
        if let Kind::Item { delay, .. } = &mut self.kind
            && *delay > 0
        {
            *delay -= 1;
        }
        let contact = self
            .motion
            .tick_among(&mut self.position, terrain, false, boats);
        for _ in 0..contact.cactus {
            self.hurt(1);
        }
        (in_water, contact.fizz)
    }

    /// The end of Entity.moveEntity, once the world knows whether the item is wet (in water or
    /// rain), then EntityItem's age. Returns the pitch of the fizz when water put it out.
    pub(crate) fn finish_item(&mut self, terrain: &Terrain, wet: bool) -> Option<f32> {
        // Fire or lava touching the box burns.
        let bb = drop_physics::bounds(self.position, false).inflate(DVec3::splat(-0.001));
        let burning = blocks(bb).any(|p| {
            let id = terrain.block(p);
            id == block::FIRE || lava(id)
        });
        if burning {
            self.hurt(1);
            if !wet {
                self.fire += 1;
                if self.fire == 0 {
                    self.fire = 300;
                }
            }
        } else if self.fire <= 0 {
            self.fire = -1;
        }
        let mut fizz = None;
        if wet && self.fire > 0 {
            let r = &mut self.motion;
            fizz = Some(1.6 + (r.random() - r.random()) * 0.4);
            self.fire = -1;
        }
        if let Kind::Item { age, .. } = &mut self.kind {
            *age += 1;
            if *age >= 6000 {
                self.dead = true;
            }
        }
        fizz
    }

    /// Entity.readFromNBT with EntityItem's or EntityFallingSand's own fields. Other kinds are
    /// left to the caller.
    pub(crate) fn from_nbt(tag: &Tag, seed: u64) -> Option<Self> {
        let pos = tag.doubles("Pos");
        if pos.len() != 3 {
            return None;
        }
        let kind = match tag.string("id") {
            "Item" => {
                let item = tag.compound("Item")?;
                if item.short("id") <= 0 {
                    return None;
                }
                Kind::Item {
                    stack: ItemStack {
                        id: item.short("id") as u16,
                        count: item.byte("Count") as u8,
                        damage: item.short("Damage") as u16,
                        enchants: crate::enchanting::read(item),
                    },
                    age: tag.short("Age").into(),
                    delay: 0,
                    health: i32::from(tag.short("Health") & 255),
                }
            }
            "XPOrb" => Kind::Orb {
                value: tag.short("Value").into(),
                age: tag.short("Age").into(),
                health: i32::from(tag.short("Health") & 255),
                color: 0,
                size: 0.25,
            },
            "FallingSand" => Kind::Falling {
                block: tag.byte("Tile") as u8,
                time: 0,
            },
            "PrimedTnt" => Kind::Tnt {
                fuse: tag.byte("Fuse").into(),
            },
            "Boat" => Kind::Boat(Box::new(Boat {
                rand: JavaRandom::new(seed as i64),
                damage: 0,
                since_hit: 0,
                rock: 1,
                in_water: false,
                fresh: true,
            })),
            "Minecart" => {
                // Only 1 and 2 mean anything to EntityMinecart; a damaged Type is a plain cart.
                let cart = u8::from(tag.int("Type") == 1) + 2 * u8::from(tag.int("Type") == 2);
                let mut m = Minecart::new(cart, seed);
                if m.cart == 2 {
                    m.push = [tag.double("PushX"), tag.double("PushZ")];
                    m.fuel = tag.short("Fuel").into();
                } else if m.cart == 1 {
                    m.cargo = crate::world_tiles::read_items(tag, 27);
                }
                Kind::Minecart(m)
            }
            // EntityPainting.readEntityFromNBT: an unknown Motive is Kebab.
            "Painting" => {
                let motive = tag.string("Motive");
                let art = crate::object_mesh::arts()
                    .iter()
                    .position(|a| a.0 == motive)
                    .unwrap_or(0);
                Kind::Painting {
                    art: art as u8,
                    direction: (tag.byte("Dir") & 3) as u8,
                    // Kept inside the world so a damaged save can't overflow the block maths.
                    tile: IVec3::new(tag.int("TileX"), tag.int("TileY"), tag.int("TileZ"))
                        .clamp(IVec3::splat(-32_000_000), IVec3::splat(32_000_000)),
                    check: 0,
                }
            }
            "Arrow" | "Snowball" => {
                let rotation = tag.floats("Rotation");
                let flight = Box::new(Arrow {
                    rand: JavaRandom::new(seed as i64),
                    tile: IVec3::new(
                        tag.short("xTile").into(),
                        tag.short("yTile").into(),
                        tag.short("zTile").into(),
                    ),
                    in_tile: tag.byte("inTile") as u8,
                    in_data: tag.byte("inData") as u8,
                    in_ground: tag.byte("inGround") == 1,
                    shake: i32::from(tag.byte("shake") as u8),
                    player: tag.byte("player") != 0,
                    owner: None,
                    owner_at: DVec3::ZERO,
                    owner_monster: false,
                    ground_ticks: 0,
                    air_ticks: 0,
                    in_water: false,
                    first_update: true,
                    previous_yaw: rotation.first().copied().unwrap_or(0.),
                    previous_pitch: rotation.get(1).copied().unwrap_or(0.),
                    critical: false,
                });
                if tag.string("id") == "Snowball" {
                    Kind::Thrown { egg: false, flight }
                } else {
                    Kind::Arrow(flight)
                }
            }
            name => {
                let feet = DVec3::new(pos[0], pos[1], pos[2]);
                let yaw = tag.floats("Rotation").first().copied().unwrap_or(0.);
                if let Some(mut thing) = crate::world_end::from_nbt(name, tag, feet, yaw, seed) {
                    thing.read_base(tag);
                    return Some(thing);
                }
                let species = crate::world_mobs::Species::from_name(name)?;
                let mut mob = crate::world_mobs::mob_from_nbt(species, tag, feet, yaw, seed);
                mob.read_base(tag);
                return Some(mob);
            }
        };
        let rotation = tag.floats("Rotation");
        let mut entity = Self::new(
            kind,
            DVec3::new(pos[0], pos[1], pos[2]),
            DVec3::ZERO,
            rotation.first().copied().unwrap_or(0.),
            seed,
        );
        entity.read_base(tag);
        // Then func_412_b puts a painting back on its wall.
        if let Kind::Painting {
            art,
            direction,
            tile,
            ..
        } = entity.kind
        {
            entity.position = painting_place(tile, direction, art).0;
            entity.previous = entity.position;
            entity.yaw = f32::from(direction) * 90.;
        }
        Some(entity)
    }

    /// Entity.readFromNBT's own fields past the place: motion, pitch, fall, fire and air.
    fn read_base(&mut self, tag: &Tag) {
        let motion = tag.doubles("Motion");
        self.motion.velocity = DVec3::from_array(std::array::from_fn(|i| {
            motion
                .get(i)
                .copied()
                .filter(|v| v.abs() <= 10.)
                .unwrap_or(0.)
        }));
        self.pitch = tag.floats("Rotation").get(1).copied().unwrap_or(0.);
        self.motion.grounded = tag.byte("OnGround") != 0;
        self.fall_distance = match tag.get("FallDistance") {
            Some(Tag::Float(v)) => *v,
            _ => 0.,
        };
        self.air = tag.short("Air");
        self.fire = tag.short("Fire").into();
    }

    /// Entity.addEntityID and the kind's writeEntityToNBT.
    pub(crate) fn to_nbt(&self) -> Tag {
        let v = self.motion.velocity;
        let tag = |pairs: Vec<(&str, Tag)>| {
            Tag::Compound(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
        };
        let name = match self.kind {
            Kind::Item { .. } => "Item",
            Kind::Falling { .. } => "FallingSand",
            Kind::Tnt { .. } => "PrimedTnt",
            Kind::Mob(ref living) => living.species.name(),
            Kind::Arrow(_) => "Arrow",
            Kind::Thrown { .. } => "Snowball",
            Kind::Fireball { .. } => "Fireball",
            Kind::Potion { .. } => "Potion",
            Kind::Painting { .. } => "Painting",
            Kind::Orb { .. } => "XPOrb",
            Kind::Boat(_) => "Boat",
            Kind::Minecart(_) => "Minecart",
            // EntityList has no name for EntityFish, so it isn't saved.
            Kind::Fish { .. } => "Fish",
            Kind::End(ref thing) => thing.name(),
        };
        // Entity.writeToNBT: the position with ySize.
        let y_size = self.living().map_or(0., |l| f64::from(l.y_size));
        let at = self.position + DVec3::Y * y_size;
        let mut fields = vec![
            ("id", Tag::String(name.into())),
            ("Pos", Tag::List(6, at.to_array().map(Tag::Double).into())),
            ("Motion", Tag::List(6, v.to_array().map(Tag::Double).into())),
            (
                "Rotation",
                Tag::List(5, vec![Tag::Float(self.yaw), Tag::Float(self.pitch)]),
            ),
            ("FallDistance", Tag::Float(self.fall_distance)),
            ("Fire", Tag::Short(self.fire as i16)),
            ("Air", Tag::Short(self.air)),
            ("OnGround", Tag::Byte(i8::from(self.motion.grounded))),
        ];
        match self.kind {
            Kind::Item {
                stack, age, health, ..
            } => fields.extend([
                ("Health", Tag::Short(i16::from(health as u8 as i8))),
                ("Age", Tag::Short(age as i16)),
                ("Item", {
                    let mut item = vec![
                        ("id".into(), Tag::Short(stack.id as i16)),
                        ("Count".into(), Tag::Byte(stack.count as i8)),
                        ("Damage".into(), Tag::Short(stack.damage as i16)),
                    ];
                    crate::enchanting::write(stack, &mut item);
                    Tag::Compound(item)
                }),
            ]),
            Kind::Orb {
                value, age, health, ..
            } => fields.extend([
                ("Health", Tag::Short(i16::from(health as u8 as i8))),
                ("Age", Tag::Short(age as i16)),
                ("Value", Tag::Short(value as i16)),
            ]),
            Kind::Falling { block, .. } => fields.push(("Tile", Tag::Byte(block as i8))),
            Kind::Tnt { fuse } => fields.push(("Fuse", Tag::Byte(fuse as i8))),
            Kind::End(ref thing) => thing.to_nbt(&mut fields),
            Kind::Boat(_) => {}
            Kind::Minecart(ref m) => {
                fields.push(("Type", Tag::Int(m.cart.into())));
                if m.cart == 2 {
                    fields.extend([
                        ("PushX", Tag::Double(m.push[0])),
                        ("PushZ", Tag::Double(m.push[1])),
                        ("Fuel", Tag::Short(m.fuel as i16)),
                    ]);
                } else if m.cart == 1 {
                    fields.push(("Items", crate::world_tiles::write_items(&m.cargo)));
                }
            }
            Kind::Painting {
                art,
                direction,
                tile,
                ..
            } => fields.extend([
                ("Dir", Tag::Byte(direction as i8)),
                (
                    "Motive",
                    Tag::String(crate::object_mesh::arts()[usize::from(art)].0.clone()),
                ),
                ("TileX", Tag::Int(tile.x)),
                ("TileY", Tag::Int(tile.y)),
                ("TileZ", Tag::Int(tile.z)),
            ]),
            Kind::Mob(_) => self.mob_nbt(&mut fields),
            Kind::Arrow(ref a) => fields.extend([
                ("xTile", Tag::Short(a.tile.x as i16)),
                ("yTile", Tag::Short(a.tile.y as i16)),
                ("zTile", Tag::Short(a.tile.z as i16)),
                ("inTile", Tag::Byte(a.in_tile as i8)),
                ("inData", Tag::Byte(a.in_data as i8)),
                ("shake", Tag::Byte(a.shake as i8)),
                ("inGround", Tag::Byte(i8::from(a.in_ground))),
                ("player", Tag::Byte(i8::from(a.player))),
            ]),
            Kind::Thrown { flight: ref a, .. }
            | Kind::Potion { flight: ref a, .. }
            | Kind::Fireball { flight: ref a, .. }
            | Kind::Fish { flight: ref a, .. } => fields.extend([
                ("xTile", Tag::Short(a.tile.x as i16)),
                ("yTile", Tag::Short(a.tile.y as i16)),
                ("zTile", Tag::Short(a.tile.z as i16)),
                ("inTile", Tag::Byte(a.in_tile as i8)),
                ("shake", Tag::Byte(a.shake as i8)),
                ("inGround", Tag::Byte(i8::from(a.in_ground))),
            ]),
        }
        tag(fields)
    }
}

/// EntityPainting.func_412_b: the art's centre, 9/16 out from the block it hangs on and over
/// to the middle of the art, and its box, a little inside the art. Worked in floats, as Java.
pub(crate) fn painting_place(tile: IVec3, direction: u8, art: u8) -> (DVec3, BoundingBox) {
    let (_, width, height, ..) = crate::object_mesh::arts()[usize::from(art)];
    let (width, height) = (f32::from(width), f32::from(height));
    let (mut across_x, mut across_z) = (width, width);
    if direction % 2 == 1 {
        across_x = 0.5;
    } else {
        across_z = 0.5;
    }
    let half = glam::Vec3::new(across_x, height, across_z) / 32.;
    let mut c = tile.as_vec3() + glam::Vec3::splat(0.5);
    let out = 9. / 16.;
    let middle = |size: f32| if size == 32. || size == 64. { 0.5 } else { 0. };
    match direction {
        0 => {
            c.z -= out;
            c.x -= middle(width);
        }
        1 => {
            c.x -= out;
            c.z += middle(width);
        }
        2 => {
            c.z += out;
            c.x += middle(width);
        }
        _ => {
            c.x += out;
            c.z -= middle(width);
        }
    }
    c.y += middle(height);
    let inset = -(0.1_f32 / 16.);
    let bounds = BoundingBox {
        min: (c - half - glam::Vec3::splat(inset)).as_dvec3(),
        max: (c + half + glam::Vec3::splat(inset)).as_dvec3(),
    };
    (c.as_dvec3(), bounds)
}
