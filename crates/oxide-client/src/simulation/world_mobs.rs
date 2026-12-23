//! Mobs in native singleplayer, as Beta's EntityLiving, EntityCreature, EntityAnimal and
//! EntityMob run them: the pig, sheep, cow, chicken and wolf, the zombie, skeleton, spider and
//! creeper, and EntitySlime and EntitySquid with their own ways. The world ticks them in World.updateEntities; what they need from it comes
//! through `Surroundings`.
use crate::{
    biome::JavaRandom,
    block, block_update,
    geometry::BoundingBox,
    inventory::ItemStack,
    lighting::{java_cos, java_sin},
    movement_environment as environment,
    nbt::Tag,
    pathfinding::{self, Path},
    terrain::Terrain,
    world_entities::Entity,
};
use glam::{DVec3, IVec3};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Species {
    Pig,
    Sheep,
    Cow,
    Chicken,
    Wolf,
    Zombie,
    Skeleton,
    Spider,
    Creeper,
    Slime,
    Squid,
    Ghast,
    PigZombie,
    Enderman,
    Silverfish,
    CaveSpider,
    Mooshroom,
    SnowGolem,
    Villager,
    // The Nether's of Release 1.0 (`nether`).
    Blaze,
    MagmaCube,
}

impl Species {
    /// IMob: counted against the monster cap.
    pub(crate) fn hostile(self) -> bool {
        self.monster() || matches!(self, Self::Slime | Self::Ghast | Self::MagmaCube)
    }
    /// EntityMob: hunts, ages in the light, its hits scale with the difficulty, and it's
    /// gone in Peaceful.
    pub(crate) fn monster(self) -> bool {
        matches!(
            self,
            Self::Zombie | Self::Skeleton | Self::Spider | Self::Creeper | Self::PigZombie
                | Self::Enderman | Self::Silverfish | Self::CaveSpider | Self::Blaze
        )
    }
    /// Entity.isImmuneToFire.
    pub(crate) fn fireproof(self) -> bool {
        matches!(self, Self::Ghast | Self::PigZombie)
            || matches!(self, Self::Blaze | Self::MagmaCube)
    }
    /// EntityLiving.moveSpeed.
    fn speed(self) -> f32 {
        match self {
            Self::Zombie | Self::PigZombie => 0.5,
            Self::Spider => 0.8,
            Self::Wolf => 1.1,
            Self::Silverfish => 0.6,
            Self::CaveSpider => 0.8,
            Self::Villager => 0.5,
            _ => 0.7,
        }
    }
    /// EntityMob.attackStrength.
    fn strength(self) -> i32 {
        match self {
            Self::Zombie | Self::PigZombie => 5,
            Self::Enderman => 7,
            Self::Blaze => 6,
            Self::Silverfish => 1,
            _ => 2,
        }
    }
    /// setSize: width and height.
    pub(crate) fn size(self) -> (f32, f32) {
        match self {
            Self::Pig => (0.9, 0.9),
            Self::Sheep | Self::Cow => (0.9, 1.3),
            Self::Chicken => (0.3, 0.4),
            Self::Spider => (1.4, 0.9),
            Self::Zombie | Self::Skeleton | Self::Creeper | Self::PigZombie => (0.6, 1.8),
            Self::Ghast => (4., 4.),
            Self::Slime => (0.6, 0.6),
            Self::Squid => (0.95, 0.95),
            Self::Wolf => (0.8, 0.8),
            Self::Enderman => (0.6, 2.9),
            Self::Silverfish => (0.3, 0.7),
            Self::CaveSpider => (0.7, 0.5),
            Self::Mooshroom => (0.9, 1.3),
            Self::SnowGolem => (0.4, 1.8),
            Self::Villager => (0.6, 1.8),
            Self::Blaze => (0.6, 1.8),
            Self::MagmaCube => (0.6, 0.6),
        }
    }
    /// The mob type in Packet24MobSpawn, which the renderer knows them by.
    pub(crate) fn protocol(self) -> u8 {
        match self {
            Self::Pig => 90,
            Self::Sheep => 91,
            Self::Cow => 92,
            Self::Chicken => 93,
            Self::Creeper => 50,
            Self::Skeleton => 51,
            Self::Spider => 52,
            Self::Zombie => 54,
            Self::Slime => 55,
            Self::Squid => 94,
            Self::Wolf => 95,
            Self::Ghast => 56,
            Self::PigZombie => 57,
            Self::Enderman => 58,
            Self::Silverfish => 60,
            Self::CaveSpider => 59,
            Self::Mooshroom => 96,
            Self::SnowGolem => 97,
            Self::Villager => 120,
            Self::Blaze => 61,
            Self::MagmaCube => 62,
        }
    }
    /// EntityList's name, the save's "id".
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pig => "Pig",
            Self::Sheep => "Sheep",
            Self::Cow => "Cow",
            Self::Chicken => "Chicken",
            Self::Zombie => "Zombie",
            Self::Skeleton => "Skeleton",
            Self::Spider => "Spider",
            Self::Creeper => "Creeper",
            Self::Slime => "Slime",
            Self::Squid => "Squid",
            Self::Wolf => "Wolf",
            Self::Ghast => "Ghast",
            Self::PigZombie => "PigZombie",
            Self::Enderman => "Enderman",
            Self::Silverfish => "Silverfish",
            Self::CaveSpider => "CaveSpider",
            Self::Mooshroom => "MushroomCow",
            Self::SnowGolem => "SnowMan",
            Self::Villager => "Villager",
            Self::Blaze => "Blaze",
            Self::MagmaCube => "LavaSlime",
        }
    }
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "Pig" => Self::Pig,
            "Sheep" => Self::Sheep,
            "Cow" => Self::Cow,
            "Chicken" => Self::Chicken,
            "Zombie" => Self::Zombie,
            "Skeleton" => Self::Skeleton,
            "Spider" => Self::Spider,
            "Creeper" => Self::Creeper,
            "Slime" => Self::Slime,
            "Squid" => Self::Squid,
            "Wolf" => Self::Wolf,
            "Ghast" => Self::Ghast,
            "PigZombie" => Self::PigZombie,
            // Only a world that knows what came after Beta 1.7.3 has these.
            _ if !crate::late::known() => return None,
            "Enderman" => Self::Enderman,
            "Silverfish" => Self::Silverfish,
            "CaveSpider" => Self::CaveSpider,
            "MushroomCow" => Self::Mooshroom,
            "SnowMan" => Self::SnowGolem,
            "Villager" => Self::Villager,
            "Blaze" => Self::Blaze,
            "LavaSlime" => Self::MagmaCube,
            _ => return None,
        })
    }
    fn living_sound(self) -> Option<&'static str> {
        Some(match self {
            Self::Pig => "mob.pig",
            Self::Sheep => "mob.sheep",
            Self::Cow => "mob.cow",
            Self::Chicken => "mob.chicken",
            Self::Zombie => "mob.zombie",
            Self::Skeleton => "mob.skeleton",
            Self::Spider => "mob.spider",
            Self::Ghast => "mob.ghast.moan",
            Self::PigZombie => "mob.zombiepig.zpig",
            Self::Blaze => "mob.blaze.breathe",
            Self::MagmaCube => return None,
            Self::Creeper | Self::Slime | Self::Squid | Self::Wolf => return None,
            Self::Enderman => "mob.endermen.idle",
            Self::Silverfish => "mob.silverfish.say",
            Self::CaveSpider => "mob.spider",
            Self::Mooshroom => "mob.cow",
            Self::SnowGolem => return None,
            Self::Villager => "mob.villager.default",
        })
    }
    fn hurt_sound(self) -> Option<&'static str> {
        Some(match self {
            Self::Pig => "mob.pig",
            Self::Sheep => "mob.sheep",
            Self::Cow => "mob.cowhurt",
            Self::Chicken => "mob.chickenhurt",
            Self::Zombie => "mob.zombiehurt",
            Self::Skeleton => "mob.skeletonhurt",
            Self::Spider => "mob.spider",
            Self::Creeper => "mob.creeper",
            Self::Slime => "mob.slime",
            Self::Wolf => "mob.wolf.hurt",
            Self::Ghast => "mob.ghast.scream",
            Self::PigZombie => "mob.zombiepig.zpighurt",
            Self::Blaze => "mob.blaze.hit",
            Self::MagmaCube => "mob.slime",
            Self::Squid => return None,
            Self::Enderman => "mob.endermen.hit",
            Self::Silverfish => "mob.silverfish.hit",
            Self::CaveSpider => "mob.spider",
            Self::Mooshroom => "mob.cowhurt",
            Self::SnowGolem => return None,
            Self::Villager => "mob.villager.defaulthurt",
        })
    }
    fn death_sound(self) -> Option<&'static str> {
        Some(match self {
            Self::Pig => "mob.pigdeath",
            Self::Sheep => "mob.sheep",
            Self::Cow => "mob.cowhurt",
            Self::Chicken => "mob.chickenhurt",
            Self::Zombie => "mob.zombiedeath",
            Self::Skeleton => "mob.skeletonhurt",
            Self::Spider => "mob.spiderdeath",
            Self::Creeper => "mob.creeperdeath",
            Self::Slime => "mob.slime",
            Self::Wolf => "mob.wolf.death",
            Self::Ghast => "mob.ghast.death",
            Self::PigZombie => "mob.zombiepig.zpigdeath",
            Self::Blaze => "mob.blaze.death",
            Self::MagmaCube => "mob.slime",
            Self::Squid => return None,
            Self::Enderman => "mob.endermen.death",
            Self::Silverfish => "mob.silverfish.kill",
            Self::CaveSpider => "mob.spiderdeath",
            Self::Mooshroom => "mob.cowhurt",
            Self::SnowGolem => return None,
            Self::Villager => "mob.villager.defaultdeath",
        })
    }
    fn volume(self) -> f32 {
        match self {
            Self::Cow | Self::Squid | Self::Wolf | Self::Mooshroom => 0.4,
            Self::Slime => 0.6,
            Self::Ghast => 10.,
            _ => 1.,
        }
    }
}

/// Who a mob is after, or who hit it: the player or another entity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Player,
    Entity(i32),
}

/// Where a target is as Java keeps it: posX, posY (the eyes, for the player) and posZ,
/// getEyeHeight above that, its box, whether it's alive, and what it is.
pub(crate) struct Body {
    pub(crate) position: DVec3,
    pub(crate) eyes: f32,
    pub(crate) bounds: BoundingBox,
    pub(crate) alive: bool,
    pub(crate) species: Option<Species>,
}

/// The attacker in attackEntityFrom: where it stands, and who it is (none for an arrow whose
/// shooter is gone).
#[derive(Clone, Copy)]
pub(crate) struct Attacker {
    pub(crate) at: DVec3,
    pub(crate) who: Option<Target>,
}

/// What a mob needs from the world while it ticks.
pub(crate) trait Surroundings: late::LateWorld {
    fn terrain(&self) -> &Terrain;
    /// World.getLightBrightness.
    fn brightness(&mut self, p: IVec3) -> f32;
    /// World.canBlockBeRainedOn.
    fn rained_on(&mut self, p: IVec3) -> bool;
    /// The player in World.playerEntities: posX, posY (at the eyes), posZ.
    fn player(&self) -> Option<DVec3>;
    /// World.getClosestVulnerablePlayerToEntity, as release 1.6.4 has it: the player, unless
    /// in Creative mode, where nothing hunts it.
    fn prey(&self) -> Option<DVec3> {
        self.player()
    }
    fn sound(&mut self, sound: crate::sound_rules::Sound);
    /// World.spawnParticle.
    fn particle(&mut self, kind: crate::ambient_particles::Spawned, at: DVec3, velocity: DVec3);
    /// Entity.entityDropItem: an EntityItem there, picked up after 10 ticks.
    fn drop_item(&mut self, at: DVec3, stack: ItemStack);
    /// Math.random.
    fn math_random(&mut self) -> f64;
    fn body(&self, target: Target) -> Option<Body>;
    /// target.attackEntityFrom(attacker, amount); `monster` scales it by the difficulty when
    /// the player is hit (EntityMob or EntityArrow).
    fn hit(&mut self, target: Target, by: Option<Attacker>, amount: i32, monster: bool) -> bool;
    /// World.createExplosion by the mob, not flaming.
    fn explode(&mut self, at: DVec3, size: f32, by: Attacker);
    /// The player's name, and the item they hold.
    fn username(&self) -> &str;
    fn held(&self) -> Option<ItemStack>;
    /// World.rand.nextInt.
    fn world_rand(&mut self, bound: u32) -> u32;
    /// World.getEntitiesWithinAABB for one kind of mob, and a mob by its ID.
    fn mobs_in(&self, bb: BoundingBox, species: Species) -> Vec<i32>;
    /// The boxes of boats touching `bb`, which World.getCollidingBoundingBoxes counts as solid.
    fn vehicles(&self, bb: BoundingBox) -> Vec<BoundingBox>;
    fn mob_mut(&mut self, id: i32) -> Option<&mut Entity>;
    /// A seed for a new entity's Entity.rand, and World.entityJoinedWorld.
    fn seed(&mut self) -> u64;
    fn spawn(&mut self, entity: Entity);
    /// World.isDaytime.
    fn daytime(&self) -> bool;
    /// World.canBlockSeeTheSky.
    fn sees_sky(&mut self, p: IVec3) -> bool;
    fn difficulty(&self) -> u8;
    /// What the world plays by.
    fn rules(&self) -> &crate::rules::Rules;
    /// EnchantmentHelper.getLootingModifier: how much more the player's weapon has a mob it
    /// kills leave.
    fn looting(&self) -> u8 {
        0
    }
    /// Whether a hit is the player's or a tame wolf's.
    fn by_the_player(&self, _by: Target) -> bool {
        false
    }
    /// Experience orbs where a mob died, worth `amount` together; nothing without the rule.
    fn drop_experience(&mut self, _at: DVec3, _amount: i32) {}
    /// Entity.fall passing a fall on to the rider.
    fn rider_fall(&mut self, rider: Target, distance: f32);
}

/// EntityLiving's state and the creature's own, beside what every Entity has.
pub(crate) struct Living {
    pub(crate) species: Species,
    /// Entity.rand.
    pub(crate) rand: JavaRandom,
    pub(crate) health: i32,
    pub(crate) hurt_time: i32,
    pub(crate) death_time: i32,
    pub(crate) attack_time: i32,
    /// field_34905_c of Beta 1.8: ticks since the player or a tame wolf hit it, down from 60.
    /// Only one that dies meanwhile leaves experience.
    pub(crate) hit_by_player: i32,
    /// heartsLife and field_9346_af: the invulnerability after a fresh hit, and that hit.
    hearts: i32,
    last_damage: i32,
    age: i32,
    forward: f32,
    strafe: f32,
    turning: f32,
    jumping: bool,
    talk: i32,
    /// currentTarget (always the player for animals) and numTicksToChaseTarget.
    watching: bool,
    chase: i32,
    path: Option<Path>,
    /// renderYawOffset, the body's facing.
    pub(crate) body_yaw: f32,
    pub(crate) previous_body_yaw: f32,
    pub(crate) previous_yaw: f32,
    pub(crate) previous_pitch: f32,
    /// field_704_R and field_703_S: how fast the legs swing and where they are.
    pub(crate) limb_amount: f32,
    pub(crate) previous_limb_amount: f32,
    pub(crate) limb_phase: f32,
    pub(crate) previous_limb_phase: f32,
    in_water: bool,
    first_update: bool,
    /// Entity.ySize: how far a step up still has to be eased.
    pub(crate) y_size: f32,
    walked: f32,
    next_step: i32,
    collided_horizontally: bool,
    /// DataWatcher 16: the pig's saddle (1), the sheep's colour and shorn flag (16).
    pub(crate) flags: u8,
    egg_time: i32,
    /// The entity's ID, known while it ticks.
    id: i32,
    /// EntityCreature.playerToAttack and hasAttacked.
    pub(crate) target: Option<Target>,
    has_attacked: bool,
    /// EntityCreeper.timeSinceIgnited, and DataWatcher 17 (struck by lightning).
    pub(crate) fuse: i32,
    pub(crate) powered: bool,
    /// EntitySlime.slimeJumpDelay, and field_768_a: how squashed it looks.
    jump_delay: i32,
    pub(crate) squish: f32,
    pub(crate) previous_squish: f32,
    pub(crate) squid: Squid,
    /// EntityWolf's owner, and its shaking off water: isWolfShaking, field_25052_g (the shake
    /// under way) and its time; looksWithInterest.
    pub(crate) owner: String,
    wet: bool,
    shaking: bool,
    previous_shake: f32,
    shake_time: f32,
    interested: bool,
    /// EntityGhast's waypoint, courseChangeCooldown, aggroCooldown and attackCounter.
    waypoint: DVec3,
    course_cooldown: i32,
    aggro_cooldown: i32,
    attack_counter: i32,
    /// EntityPigZombie.angerLevel and randomSoundDelay, and its moveSpeed at the start of
    /// the tick (faster with a target).
    pub(crate) anger: i32,
    angry_sound: i32,
    fast: bool,
    /// EntityLiving.activePotionsMap, and the twenty-fifths resistance left over.
    pub(crate) effects: crate::gameplay::effects::Effects,
    remainder: i32,
    /// What the mobs after Beta 1.7.3 keep.
    pub(crate) late: late::Late,
    /// The Nether's mobs of Release 1.0, and an animal's young and loves.
    pub(crate) nether: nether::State,
    pub(crate) growth: breeding::State,
}

/// EntitySquid's swimming and the angles it's drawn with.
#[derive(Default)]
pub(crate) struct Squid {
    /// field_21085_g and field_21080_l: the stroke's phase and how fast it goes.
    phase: f32,
    rate: f32,
    /// randomMotionSpeed, and field_21079_m for the roll.
    speed: f32,
    roll_speed: f32,
    heading: [f32; 3],
    /// field_21083_i, field_21089_a and field_21087_c, now and on the last tick.
    pub(crate) tentacle: (f32, f32),
    pub(crate) pitch: (f32, f32),
    pub(crate) roll: (f32, f32),
}

impl Living {
    #[cfg(test)]
    pub(crate) fn hearts_reset(&mut self) {
        self.hearts = 0;
    }
    /// EntityPigZombie.becomeAngryAt the player.
    fn anger_at_player(&mut self) {
        self.target = Some(Target::Player);
        self.anger = 400 + self.rand.int(400) as i32;
        self.angry_sound = self.rand.int(40) as i32;
    }
    /// A wolf's looksWithInterest, its shake's last two times, and isWolfShaking.
    pub(crate) fn wolf_pose(&self) -> (bool, (f32, f32), bool) {
        let shake = (self.previous_shake, self.shake_time);
        (self.interested, shake, self.wet)
    }
    /// setSize, which for a slime follows its size.
    fn size(&self) -> (f32, f32) {
        if self.species.slimy() {
            let side = 0.6 * f32::from(self.flags);
            (side, side)
        } else {
            self.species.size()
        }
    }
    /// EntitySlime.setSlimeSize: DataWatcher 16, the box and the health.
    fn set_slime_size(&mut self, size: u8) {
        self.flags = size;
        self.health = i32::from(size) * i32::from(size);
    }
}

/// EntityLiving's constructor draws four Math.random values; the last is the yaw.
pub(crate) fn new_mob(
    species: Species,
    feet: DVec3,
    seed: u64,
    world: &mut impl Surroundings,
) -> Entity {
    for _ in 0..3 {
        world.math_random();
    }
    let yaw = (world.math_random() * f64::from(std::f32::consts::PI) * 2.) as f32;
    mob(species, feet, yaw, seed)
}

pub(crate) fn mob(species: Species, feet: DVec3, yaw: f32, seed: u64) -> Entity {
    let mut rand = JavaRandom::new(seed as i64);
    let egg_time = if species == Species::Chicken {
        rand.int(6000) as i32 + 6000
    } else {
        0
    };
    let living = Living {
        species,
        rand,
        health: match species {
            Species::Chicken => 4,
            Species::Wolf => 8,
            // EntityGhast keeps EntityLiving's 10.
            Species::Ghast => 10,
            s if s.late() => s.late_health().unwrap_or(10),
            s if s.hostile() => 20,
            _ => 10,
        },
        hurt_time: 0,
        death_time: 0,
        attack_time: 0,
        hit_by_player: 0,
        hearts: 0,
        last_damage: 0,
        age: 0,
        forward: 0.,
        strafe: 0.,
        turning: 0.,
        jumping: false,
        talk: 0,
        watching: false,
        chase: 0,
        path: None,
        body_yaw: 0.,
        previous_body_yaw: 0.,
        previous_yaw: yaw,
        previous_pitch: 0.,
        limb_amount: 0.,
        previous_limb_amount: 0.,
        limb_phase: 0.,
        previous_limb_phase: 0.,
        in_water: false,
        first_update: true,
        y_size: 0.,
        walked: 0.,
        next_step: 1,
        collided_horizontally: false,
        // EntityCreeper's DataWatcher 16 starts at -1, not swelling.
        flags: if species == Species::Creeper { 255 } else { 0 },
        egg_time,
        id: 0,
        target: None,
        has_attacked: false,
        fuse: 0,
        powered: false,
        jump_delay: 0,
        squish: 0.,
        previous_squish: 0.,
        squid: Squid::default(),
        owner: String::new(),
        wet: false,
        shaking: false,
        previous_shake: 0.,
        shake_time: 0.,
        interested: false,
        waypoint: DVec3::ZERO,
        course_cooldown: 0,
        aggro_cooldown: 0,
        attack_counter: 0,
        anger: 0,
        angry_sound: 0,
        fast: false,
        effects: Default::default(),
        remainder: 0,
        late: late::Late::default(),
        nether: Default::default(),
        growth: Default::default(),
    };
    let mut living = living;
    match species {
        // The EntitySlime constructor: 1, 2 or 4 across, and a first jump in 10 to 29 ticks.
        Species::Slime | Species::MagmaCube => {
            let size = 1 << living.rand.int(3);
            living.jump_delay = living.rand.int(20) as i32 + 10;
            living.set_slime_size(size);
        }
        Species::Squid => living.squid.rate = 1. / (living.rand.float() + 1.) * 0.2,
        _ => {}
    }
    Entity::mob(Box::new(living), feet, yaw, seed)
}

/// The box of a mob `size` big standing at `feet`, raised by ySize.
pub(crate) fn bounds(feet: DVec3, (width, height): (f32, f32), y_size: f32) -> BoundingBox {
    let half = f64::from(width / 2.);
    let min = DVec3::new(feet.x - half, feet.y + f64::from(y_size), feet.z - half);
    BoundingBox {
        min,
        max: min + DVec3::new(half * 2., f64::from(height), half * 2.),
    }
}

/// World.getCollidingBoundingBoxes: blocks' collision boxes touching `bb`.
pub(crate) fn colliders(terrain: &Terrain, bb: BoundingBox) -> Vec<BoundingBox> {
    let min = bb.min.floor().as_ivec3() - IVec3::Y;
    let max = (bb.max + DVec3::ONE).floor().as_ivec3();
    let mut boxes = Vec::new();
    for x in min.x..max.x {
        for z in min.z..max.z {
            for y in min.y.max(0)..max.y.min(128) {
                boxes.extend(
                    terrain
                        .collision(IVec3::new(x, y, z))
                        .filter(|b| b.intersects(bb)),
                );
            }
        }
    }
    boxes
}

/// Entity.getLook(1.0F): which way something with this yaw and pitch faces.
pub(crate) fn look(yaw: f32, pitch: f32) -> DVec3 {
    let radians = 0.017_453_292_f32;
    let (z, x) = (
        java_cos(-yaw * radians - std::f32::consts::PI),
        java_sin(-yaw * radians - std::f32::consts::PI),
    );
    let (horizontal, y) = (-java_cos(-pitch * radians), java_sin(-pitch * radians));
    DVec3::new(
        f64::from(x * horizontal),
        f64::from(y),
        f64::from(z * horizontal),
    )
}

fn say(world: &mut impl Surroundings, name: &str, volume: f32, pitch: f32, at: DVec3) {
    world.sound(crate::sound_rules::Sound::new(name, volume, pitch, at));
}

fn wrap(mut degrees: f32) -> f32 {
    while degrees < -180. {
        degrees += 360.;
    }
    while degrees >= 180. {
        degrees -= 360.;
    }
    degrees
}

/// atan2 in degrees as Beta writes it, less 90.
fn heading(dz: f64, dx: f64) -> f32 {
    (dz.atan2(dx) * 180. / f64::from(std::f32::consts::PI)) as f32 - 90.
}

/// The block a mob walked onto, for Block.onEntityWalking.
pub(crate) struct Walked(pub(crate) Option<(u8, IVec3)>);

impl Entity {
    fn size(&self) -> (f32, f32) {
        self.living().map_or((0.98, 0.98), |l| l.size())
    }
    pub(crate) fn mob_bounds(&self) -> BoundingBox {
        let living = self.living().expect("a mob");
        bounds(self.position, living.size(), living.y_size)
    }
    pub(crate) fn eye_height(&self) -> f32 {
        // EntityWolf.getEyeHeight.
        let wolf = self.living().is_some_and(|l| l.species == Species::Wolf);
        self.size().1 * if wolf { 0.8 } else { 0.85 }
    }
    /// Entity.getMountedYOffset (EntitySpider's sits half a block lower): how far above its
    /// feet a rider's posY goes, before the rider's own getYOffset.
    pub(crate) fn mounted_offset(&self) -> f64 {
        // EntityBoat's and EntityMinecart's: a little below the middle.
        if matches!(
            self.kind,
            crate::world_entities::Kind::Boat(_) | crate::world_entities::Kind::Minecart(_)
        ) {
            return -f64::from(0.3_f32);
        }
        let spider = (self.living())
            .is_some_and(|l| matches!(l.species, Species::Spider | Species::CaveSpider));
        f64::from(self.size().1) * 0.75 - if spider { 0.5 } else { 0. }
    }
    /// EntityLiving.isEntityAlive.
    pub(crate) fn alive(&self) -> bool {
        !self.dead && self.living().is_some_and(|l| l.health > 0)
    }

    /// EntityLiving.onUpdate: Entity.onEntityUpdate and EntityLiving's, the living update with
    /// its move, then the body turning toward where it walks.
    pub(crate) fn tick_mob(&mut self, id: i32, world: &mut impl Surroundings) -> Walked {
        let (grounded, position) = (self.motion.grounded, self.position);
        let l = self.living_mut();
        l.id = id;
        // EntityPigZombie.onUpdate: faster with a target, and the angry grunt it was due.
        if l.species == Species::PigZombie {
            l.fast = l.target.is_some();
            if l.angry_sound > 0 {
                l.angry_sound -= 1;
                if l.angry_sound == 0 {
                    let pitch = ((l.rand.float() - l.rand.float()) * 0.2 + 1.) * 1.8;
                    say(world, "mob.zombiepig.zpigangry", 2., pitch, position);
                }
            }
        }
        l.previous_squish = l.squish;
        let species = l.species;
        self.late_start();
        if species == Species::MagmaCube {
            self.magma_squish();
        }
        let size = self.size();
        let (yaw, pitch) = (self.yaw, self.pitch);
        let l = self.living_mut();
        l.previous_yaw = yaw;
        l.previous_pitch = pitch;
        // Entity.onEntityUpdate.
        let bb = self.mob_bounds();
        let (in_water, current) = environment::water_current(world.terrain(), bb);
        self.motion.velocity += current;
        if in_water {
            let l = self.living_mut();
            if !l.in_water && !l.first_update {
                let v = self.motion.velocity;
                let volume =
                    ((v.x * v.x * f64::from(0.2_f32) + v.y * v.y + v.z * v.z * f64::from(0.2_f32))
                        .sqrt() as f32
                        * 0.2)
                        .min(1.);
                let l = self.living_mut();
                let pitch = 1. + (l.rand.float() - l.rand.float()) * 0.4;
                // The bubbles and splashes.
                let count = (1. + size.0 * 20.).ceil() as usize;
                for _ in 0..count * 5 {
                    l.rand.float();
                }
                say(world, "random.splash", volume, pitch, self.position);
            }
            self.fall_distance = 0.;
            self.fire = 0;
        }
        self.living_mut().in_water = in_water;
        let fireproof = self.living().expect("a mob").species.fireproof();
        if self.fire > 0 {
            if fireproof {
                self.fire = (self.fire - 4).max(0);
            } else {
                if self.fire % 20 == 0 {
                    self.burn(1, world);
                }
                self.fire -= 1;
            }
        }
        if !fireproof && environment::in_lava(world.terrain(), self.mob_bounds()) {
            self.burn(4, world);
            self.fire = 600;
        }
        // EntityLiving.onEntityUpdate: the fire-immune never stay lit.
        if fireproof {
            self.fire = 0;
        }
        if self.position.y < -64. {
            // EntityLiving.kill.
            self.attack_piercing(4, world);
        }
        self.living_mut().first_update = false;
        // EntityLiving.onEntityUpdate.
        let species = self.living().expect("a mob").species;
        let l = self.living_mut();
        let talk = l.talk;
        l.talk += 1;
        if (l.rand.int(1000) as i32) < talk {
            // getTalkInterval: EntityAnimal's 120, otherwise 80.
            l.talk = if species.hostile() || species == Species::Villager { -80 } else { -120 };
            self.talk(world);
        }
        if self.alive() && self.inside_opaque(world.terrain()) {
            self.attack_piercing(1, world);
        }
        let eyes = self.position + DVec3::Y * f64::from(self.eye_height());
        // EntityWaterMob.canBreatheUnderwater.
        if self.alive()
            && species != Species::Squid
            && !(self.living().expect("a mob").effects).has(crate::gameplay::effects::Effect::WaterBreathing)
            && crate::interactions::eyes_in_water(world.terrain(), eyes)
        {
            self.air -= 1;
            if self.air == -20 {
                self.air = 0;
                let l = self.living_mut();
                for _ in 0..48 {
                    l.rand.float();
                }
                self.attack_piercing(2, world);
            }
            self.fire = 0;
        } else {
            self.air = 300;
        }
        let l = self.living_mut();
        if l.attack_time > 0 {
            l.attack_time -= 1;
        }
        if l.hurt_time > 0 {
            l.hurt_time -= 1;
        }
        if l.hearts > 0 {
            l.hearts -= 1;
        }
        if l.health <= 0 {
            l.death_time += 1;
            // EntityLiving.func_40120_m_ of Release 1.0.
            if l.death_time == 20 && l.hit_by_player > 0 {
                self.leave_experience(world);
            }
            let l = self.living_mut();
            if l.death_time > 20 {
                self.dead = true;
                self.split(world);
                let l = self.living_mut();
                // The puffs of smoke.
                for _ in 0..20 {
                    l.rand.gaussian();
                    l.rand.gaussian();
                    l.rand.gaussian();
                    l.rand.float();
                    l.rand.float();
                    l.rand.float();
                }
            }
        }
        self.tick_effects(world);
        let l = self.living_mut();
        l.hit_by_player = (l.hit_by_player - 1).max(0);
        l.previous_body_yaw = l.body_yaw;
        // EntityZombie and EntitySkeleton.onLivingUpdate: they catch fire in the sun.
        if matches!(
            species,
            Species::Zombie | Species::Skeleton | Species::PigZombie
        ) && world.daytime()
        {
            let light = self.brightness(world);
            let at = self.position.floor().as_ivec3();
            if light > 0.5
                && world.sees_sky(at)
                && self.living_mut().rand.float() * 30. < (light - 0.4) * 2.
            {
                self.fire = 300;
            }
        }
        if species == Species::Enderman {
            self.enderman_living(world);
        }
        if species == Species::Blaze {
            self.blaze_living(world);
        }
        // EntityMob.onLivingUpdate: in the light they age faster.
        if species.monster() && self.brightness(world) > 0.5 {
            self.living_mut().age += 2;
        }
        // EntityLiving.onLivingUpdate.
        if self.living().expect("a mob").health <= 0 {
            let l = self.living_mut();
            l.jumping = false;
            l.strafe = 0.;
            l.forward = 0.;
            l.turning = 0.;
        } else {
            self.think(world);
        }
        let in_water = if species == Species::Squid {
            // EntitySquid.isInWater: asked again here, the current pushes it again.
            let bb = self
                .mob_bounds()
                .inflate(DVec3::new(0., -f64::from(0.6_f32), 0.));
            let (wet, current) = environment::water_current_box(world.terrain(), bb);
            self.motion.velocity += current;
            wet
        } else {
            self.living().expect("a mob").in_water
        };
        // EntityMagmaCube.handleLavaMovement: it goes through lava as through air.
        let in_lava = species != Species::MagmaCube
            && environment::in_lava(world.terrain(), self.mob_bounds());
        if self.living().expect("a mob").jumping {
            if in_water || in_lava {
                self.motion.velocity.y += f64::from(0.04_f32);
            } else if self.motion.grounded {
                let leap = self.living().expect("a mob").effects.leap();
                let mut up = 0.42_f32;
                // EntityMagmaCube.jump: the higher the bigger it is.
                if species == Species::MagmaCube {
                    up += f32::from(self.living().expect("a mob").flags) * 0.1;
                }
                self.motion.velocity.y = f64::from(up) + f64::from(leap);
            }
        }
        let l = self.living_mut();
        l.strafe *= 0.98;
        l.forward *= 0.98;
        l.turning *= 0.9;
        let (strafe, forward) = (l.strafe, l.forward);
        let walked = if species == Species::Squid {
            // EntitySquid.moveEntityWithHeading: just its motion.
            let v = self.motion.velocity;
            let walked = self.move_entity(v, world);
            self.swim(world);
            walked
        } else if species == Species::Ghast {
            self.fly(strafe, forward, in_water, in_lava, world)
        } else {
            self.move_with_heading(strafe, forward, in_water, in_lava, world)
        };
        if species.breeds() {
            self.grow(world);
        }
        if species == Species::Wolf {
            self.wolf_living(world);
        }
        if species == Species::SnowGolem {
            self.golem_living(world);
        }
        // EntityChicken.onLivingUpdate: it flutters down and lays.
        if species == Species::Chicken {
            if !self.motion.grounded && self.motion.velocity.y < 0. {
                self.motion.velocity.y *= 0.6;
            }
            let l = self.living_mut();
            // A young one of Release 1.0's lays nothing.
            if !l.young() {
                l.egg_time -= 1;
            }
            if l.egg_time <= 0 {
                let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
                l.egg_time = l.rand.int(6000) as i32 + 6000;
                say(world, "mob.chickenplop", 1., pitch, self.position);
                let egg = ItemStack {
                    id: 344,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                world.drop_item(self.position, egg);
            }
        }
        // The rest of EntityLiving.onUpdate (prevPosX follows a wolf set down by its owner).
        let dx = self.position.x - self.previous.x;
        let dz = self.position.z - self.previous.z;
        let distance = (dx * dx + dz * dz).sqrt() as f32;
        let yaw = self.yaw;
        let l = self.living_mut();
        let mut facing = l.body_yaw;
        if distance > 0.05 {
            facing = (dz.atan2(dx) as f32) * 180. / std::f32::consts::PI - 90.;
        }
        l.body_yaw += wrap(facing - l.body_yaw) * 0.3;
        let turn = wrap(yaw - l.body_yaw).clamp(-75., 75.);
        l.body_yaw = yaw - turn;
        if turn * turn > 2500. {
            l.body_yaw += turn * 0.2;
        }
        while yaw - l.previous_yaw < -180. {
            l.previous_yaw -= 360.;
        }
        while yaw - l.previous_yaw >= 180. {
            l.previous_yaw += 360.;
        }
        while l.body_yaw - l.previous_body_yaw < -180. {
            l.previous_body_yaw -= 360.;
        }
        while l.body_yaw - l.previous_body_yaw >= 180. {
            l.previous_body_yaw += 360.;
        }
        // EntityMob.onUpdate: Peaceful takes them; EntityCreeper.onUpdate: with nobody to
        // chase the fuse winds back.
        if species.monster() && world.difficulty() == 0 {
            self.dead = true;
        }
        if species == Species::Wolf {
            self.wolf_update(world);
        }
        if species == Species::MagmaCube {
            self.magma_update(self.motion.grounded && !grounded, world);
        }
        // EntitySlime.onUpdate: landing splats (louder for big ones) and squashes it.
        if species == Species::Slime {
            let position = self.position;
            let landed = self.motion.grounded && !grounded;
            let l = self.living_mut();
            if landed {
                let size = l.flags;
                for _ in 0..u32::from(size) * 8 {
                    l.rand.float();
                    l.rand.float();
                }
                if size > 2 {
                    let pitch = ((l.rand.float() - l.rand.float()) * 0.2 + 1.) / 0.8;
                    say(world, "mob.slime", 0.6, pitch, position);
                }
                self.living_mut().squish = -0.5;
            }
            self.living_mut().squish *= 0.6;
        }
        let l = self.living_mut();
        if species == Species::Creeper && l.target.is_none() && l.fuse > 0 {
            l.flags = 255;
            l.fuse -= 1;
        }
        walked
    }

    /// EntitySquid.onLivingUpdate after its move: the stroke, and in water the motion it
    /// swims with and the angles it turns to; out of water it falls and droops.
    fn swim(&mut self, world: &mut impl Surroundings) {
        use std::f32::consts::PI;
        // EntitySquid.isInWater: water in a box 0.6 shorter at each end.
        let bb = self
            .mob_bounds()
            .inflate(DVec3::new(0., -f64::from(0.6_f32), 0.));
        let (wet, current) = environment::water_current_box(world.terrain(), bb);
        self.motion.velocity += current;
        let l = self.living_mut();
        let s = &mut l.squid;
        s.pitch.0 = s.pitch.1;
        s.roll.0 = s.roll.1;
        s.tentacle.0 = s.tentacle.1;
        s.phase += s.rate;
        if s.phase > PI * 2. {
            s.phase -= PI * 2.;
            if l.rand.int(10) == 0 {
                l.squid.rate = 1. / (l.rand.float() + 1.) * 0.2;
            }
        }
        let s = &mut l.squid;
        if wet {
            if s.phase < PI {
                let f = s.phase / PI;
                s.tentacle.1 = java_sin(f * f * PI) * PI * 0.25;
                if f64::from(f) > 0.75 {
                    s.speed = 1.;
                    s.roll_speed = 1.;
                } else {
                    s.roll_speed *= 0.8;
                }
            } else {
                s.tentacle.1 = 0.;
                s.speed *= 0.9;
                s.roll_speed *= 0.99;
            }
            let v = DVec3::from_array(s.heading.map(|h| f64::from(h * s.speed)));
            let across = (v.x * v.x + v.z * v.z).sqrt() as f32;
            l.body_yaw += (-(v.x.atan2(v.z) as f32) * 180. / PI - l.body_yaw) * 0.1;
            let s = &mut l.squid;
            s.roll.1 += PI * s.roll_speed * 1.5;
            s.pitch.1 += (-(f64::from(across).atan2(v.y) as f32) * 180. / PI - s.pitch.1) * 0.1;
            let body_yaw = l.body_yaw;
            self.motion.velocity = v;
            self.yaw = body_yaw;
        } else {
            s.tentacle.1 = java_sin(s.phase).abs() * PI * 0.25;
            s.pitch.1 = (f64::from(s.pitch.1) + f64::from(-90. - s.pitch.1) * 0.02) as f32;
            let v = &mut self.motion.velocity;
            v.x = 0.;
            v.y -= 0.08;
            v.y *= f64::from(0.98_f32);
            v.z = 0.;
        }
    }

    /// EntitySlime.setEntityDead: one bigger than 1 that died at exactly no health splits in
    /// four half its size.
    fn split(&mut self, world: &mut impl Surroundings) {
        let l = self.living().expect("a mob");
        if l.species == Species::MagmaCube {
            return self.magma_split(world);
        }
        if l.species != Species::Slime || l.flags <= 1 || l.health != 0 {
            return;
        }
        let size = l.flags;
        for i in 0..4 {
            let dx = ((i % 2) as f32 - 0.5) * f32::from(size) / 4.;
            let dz = ((i / 2) as f32 - 0.5) * f32::from(size) / 4.;
            let at = self.position + DVec3::new(f64::from(dx), 0.5, f64::from(dz));
            let seed = world.seed();
            let mut child = new_mob(Species::Slime, at, seed, world);
            child.living_mut().set_slime_size(size / 2);
            child.yaw = self.living_mut().rand.float() * 360.;
            child.living_mut().previous_yaw = child.yaw;
            world.spawn(child);
        }
    }

    /// EntitySlime.updatePlayerActionState: it faces the player within 16 blocks and hops at
    /// it every 10 to 29 ticks, three times as often when someone is near.
    fn hop(&mut self, world: &mut impl Surroundings) {
        self.despawn(world);
        let near = world
            .prey()
            .filter(|p| (*p - self.position).length_squared() < 256.)
            .and_then(|_| world.body(Target::Player));
        if let Some(body) = &near {
            self.face(body, 10., 20.);
        }
        let position = self.position;
        let grounded = self.motion.grounded;
        let l = self.living_mut();
        let ready = grounded && {
            let delay = l.jump_delay;
            l.jump_delay -= 1;
            delay <= 0
        };
        if ready {
            l.jump_delay = l.rand.int(20) as i32 + 10;
            // EntityMagmaCube.func_40131_af.
            let magma = l.species == Species::MagmaCube;
            if magma {
                l.jump_delay *= 4;
            }
            if near.is_some() {
                l.jump_delay /= 3;
            }
            l.jumping = true;
            let size = l.flags;
            if size > 1 {
                let pitch = ((l.rand.float() - l.rand.float()) * 0.2 + 1.) * 0.8;
                if magma {
                    say(world, l.magma_sound(), l.volume(), pitch, position);
                } else {
                    say(world, "mob.slime", 0.6, pitch, position);
                }
            }
            let l = self.living_mut();
            if magma {
                l.nether.squish_to = 1.;
            } else {
                l.squish = 1.;
            }
            l.strafe = 1. - l.rand.float() * 2.;
            l.forward = f32::from(l.flags);
        } else {
            l.jumping = false;
            if grounded {
                l.strafe = 0.;
                l.forward = 0.;
            }
        }
    }

    /// EntitySquid.updatePlayerActionState: now and then, or when out of water or still, a
    /// new way to swim.
    fn steer(&mut self, world: &mut impl Surroundings) {
        let l = self.living_mut();
        let s = &l.squid;
        if l.rand.int(50) == 0 || !l.in_water || s.heading == [0.; 3] {
            let angle = l.rand.float() * std::f32::consts::PI * 2.;
            let up = -0.1 + l.rand.float() * 0.2;
            l.squid.heading = [java_cos(angle) * 0.2, up, java_sin(angle) * 0.2];
        }
        self.despawn(world);
    }

    /// EntitySlime.onCollideWithPlayer: one bigger than 1 hurts a player it sees within 0.6
    /// of a block per size.
    pub(crate) fn touch_player(&mut self, world: &mut impl Surroundings) {
        let l = self.living().expect("a mob");
        let (size, id) = (l.flags, l.id);
        // EntityMagmaCube.func_40137_ah and func_40130_ai: of any size, and by two more.
        let magma = l.species == Species::MagmaCube;
        let damage = i32::from(size) + if magma { 2 } else { 0 };
        let Some(body) = world.body(Target::Player) else {
            return;
        };
        if !l.species.slimy()
            || size <= 1 && !magma
            || !self.sees(&body, world)
            || f64::from(self.distance_to(&body)) >= 0.6 * f64::from(size)
        {
            return;
        }
        let by = Attacker {
            at: self.position,
            who: Some(Target::Entity(id)),
        };
        if world.hit(Target::Player, Some(by), damage, false) {
            let l = self.living_mut();
            let pitch = (l.rand.float() - l.rand.float()) * 0.2 + 1.;
            say(world, "mob.slimeattack", 1., pitch, self.position);
        }
    }

    /// EntityLiving.func_27021_X: far from the player it's gone, and old ones go now and then.
    /// Where the rules have animals stay (EntityAnimal.canDespawn of Beta 1.8, which is false),
    /// a pig, sheep, cow or chicken is never gone; its age is drawn against all the same.
    fn despawn(&mut self, world: &impl Surroundings) {
        let Some(p) = world.player() else {
            return;
        };
        let stays = world.rules().mobs.animals_persist
            && matches!(
                self.living().expect("a mob").species,
                Species::Pig | Species::Sheep | Species::Cow | Species::Chicken | Species::Mooshroom
            )
            || late::stays(self.living().expect("a mob").species);
        // EntityWolf.canDespawn: not once tamed.
        let l = self.living().expect("a mob");
        if l.species == Species::Wolf && l.flags & 4 != 0 {
            return;
        }
        let distance = (p - self.position).length_squared();
        if distance > 16384. && !stays {
            self.dead = true;
        }
        let l = self.living_mut();
        if l.age > 600 && l.rand.int(800) == 0 {
            if distance < 1024. {
                l.age = 0;
            } else if !stays {
                self.dead = true;
            }
        }
        // Release 1.0's despawnEntity: near the player it is always young.
        let l = self.living_mut();
        if l.species.late() && distance < 1024. {
            l.age = 0;
        }
    }

    pub(crate) fn living(&self) -> Option<&Living> {
        match &self.kind {
            crate::world_entities::Kind::Mob(l) => Some(l),
            _ => None,
        }
    }
    pub(crate) fn living_mut(&mut self) -> &mut Living {
        match &mut self.kind {
            crate::world_entities::Kind::Mob(l) => l,
            _ => panic!("not a mob"),
        }
    }

    /// EntityLiving's and the kind's writeEntityToNBT.
    pub(crate) fn mob_nbt(&self, fields: &mut Vec<(&str, Tag)>) {
        let l = self.living().expect("a mob");
        fields.extend([
            ("Health", Tag::Short(l.health as i16)),
            ("HurtTime", Tag::Short(l.hurt_time as i16)),
            ("DeathTime", Tag::Short(l.death_time as i16)),
            ("AttackTime", Tag::Short(l.attack_time as i16)),
        ]);
        match l.species {
            Species::Pig => fields.push(("Saddle", Tag::Byte((l.flags & 1) as i8))),
            Species::Sheep => {
                fields.push(("Sheared", Tag::Byte(i8::from(l.flags & 16 != 0))));
                fields.push(("Color", Tag::Byte((l.flags & 15) as i8)));
            }
            Species::Creeper if l.powered => fields.push(("powered", Tag::Byte(1))),
            Species::Slime | Species::MagmaCube => {
                fields.push(("Size", Tag::Int(i32::from(l.flags) - 1)));
            }
            Species::PigZombie => fields.push(("Anger", Tag::Short(l.anger as i16))),
            Species::Wolf => fields.extend([
                ("Angry", Tag::Byte(i8::from(l.flags & 2 != 0))),
                ("Sitting", Tag::Byte(i8::from(l.flags & 1 != 0))),
                ("Owner", Tag::String(l.owner.clone())),
            ]),
            species if species.late() => l.late_nbt(fields),
            _ => {}
        }
        if let Some(effects) = l.effects.tag() {
            fields.push(("ActiveEffects", effects));
        }
        // EntityAnimal.writeEntityToNBT of Release 1.0. Nothing is written of an animal of
        // Beta's, for which both are 0.
        if l.growth.age != 0 || l.growth.love != 0 {
            fields.push(("Age", Tag::Int(l.growth.age)));
            fields.push(("InLove", Tag::Int(l.growth.love)));
        }
    }
}

/// A mob read from its chunk: EntityLiving.readEntityFromNBT and the kind's own fields.
pub(crate) fn mob_from_nbt(
    species: Species,
    tag: &Tag,
    feet: DVec3,
    yaw: f32,
    seed: u64,
) -> Entity {
    let mut entity = mob(species, feet, yaw, seed);
    let l = entity.living_mut();
    l.health = if tag.get("Health").is_some() {
        tag.short("Health").into()
    } else {
        10
    };
    l.hurt_time = tag.short("HurtTime").into();
    l.death_time = tag.short("DeathTime").into();
    l.attack_time = tag.short("AttackTime").into();
    l.effects = crate::gameplay::effects::Effects::read(tag);
    l.flags = match species {
        Species::Pig => u8::from(tag.byte("Saddle") != 0),
        Species::Sheep => {
            (tag.byte("Color") as u8 & 15) | if tag.byte("Sheared") != 0 { 16 } else { 0 }
        }
        Species::Creeper => 255,
        _ => 0,
    };
    l.powered = species == Species::Creeper && tag.byte("powered") != 0;
    if species == Species::PigZombie {
        l.anger = tag.short("Anger").into();
    }
    if species == Species::Wolf {
        let owner = tag.string("Owner");
        l.flags = u8::from(tag.byte("Sitting") != 0) | u8::from(tag.byte("Angry") != 0) << 1;
        if !owner.is_empty() {
            l.flags |= 4;
            l.owner = owner.to_owned();
        }
    }
    l.read_late(tag);
    if species.breeds() {
        l.growth.age = tag.int("Age").clamp(-24000, 24000);
        l.growth.love = tag.int("InLove").clamp(0, 24000);
    }
    // EntitySlime.readEntityFromNBT sets the size after the health, and so the health too.
    if species.slimy() {
        let size = tag.int("Size").saturating_add(1).clamp(1, 127) as u8;
        l.set_slime_size(size);
    }
    entity
}

/// Chunk.func_997_a(987234911): whether slimes may spawn in a chunk of the world `seed`.
pub(crate) fn slime_chunk(seed: i64, x: i32, z: i32) -> bool {
    let mixed = seed
        .wrapping_add(i64::from(x.wrapping_mul(x).wrapping_mul(4_987_142)))
        .wrapping_add(i64::from(x.wrapping_mul(5_947_611)))
        .wrapping_add(i64::from(z.wrapping_mul(z)).wrapping_mul(4_392_871))
        .wrapping_add(i64::from(z.wrapping_mul(389_711)))
        ^ 987_234_911;
    JavaRandom::new(mixed).int(10) == 0
}

/// getBlockPathWeight. EntityMob: the darker the better. EntityAnimal: grass beneath is best,
/// otherwise the light.
fn path_weight(world: &mut impl Surroundings, species: Species, p: IVec3) -> f32 {
    if late::stays(species) {
        // EntityCreature's own: one place is as good as another.
        0.
    } else if species == Species::Silverfish
        && world.terrain().block(p - IVec3::Y) == block::STONE
    {
        10.
    } else if species.monster() {
        0.5 - world.brightness(p)
    } else if world.terrain().block(p - IVec3::Y) == block::GRASS {
        10.
    } else {
        world.brightness(p) - 0.5
    }
}

/// EntitySheep.getRandomFleeceColor: mostly white, then black, grey, brown, and rarely pink.
pub(crate) fn fleece(random: &mut JavaRandom) -> u8 {
    match random.int(100) {
        0..5 => 15,
        5..10 => 7,
        10..15 => 8,
        15..18 => 12,
        _ if random.int(500) == 0 => 6,
        _ => 0,
    }
}

mod ai;
mod breeding;
mod damage;
pub(crate) mod late;
mod movement;
mod status;
pub(crate) use status::at_once;
mod nether;
