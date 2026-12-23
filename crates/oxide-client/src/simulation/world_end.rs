//! What Release 1.0's End has that is no block: the dragon (EntityDragon and its DragonParts)
//! and the crystals (EntityEnderCrystal), and what the player throws to get there and about in
//! it, the eye (EntityEnderEye) and the pearl (EntityEnderPearl). Here is what each is and how
//! it is saved; what they do to the world is in `local_world::the_end`.
use crate::{
    biome::JavaRandom,
    geometry::BoundingBox,
    lighting::{java_cos, java_sin},
    nbt::Tag,
    world_entities::{Arrow, Entity, Kind},
};
use glam::DVec3;

/// EntityDragon's field_40157_aB, its health at the start.
pub(crate) const HEALTH: i32 = 200;
/// The parts of a dragon: the head, the body, three of the tail and two wings.
pub(crate) const PARTS: usize = 7;
pub(crate) const HEAD: usize = 0;
pub(crate) const BODY: usize = 1;
pub(crate) const TAIL: usize = 2;
pub(crate) const WINGS: usize = 5;
/// How wide and how high each part is once the dragon has flown.
const SIZES: [(f32, f32); PARTS] = [
    (3., 3.),
    (5., 3.),
    (2., 2.),
    (2., 2.),
    (2., 2.),
    (4., 2.),
    (4., 3.),
];
/// The ticks of its death (field_40178_aA).
pub(crate) const DYING: i32 = 200;

pub(crate) struct Dragon {
    /// Entity.rand.
    pub(crate) rand: JavaRandom,
    pub(crate) health: i32,
    pub(crate) hurt_time: i32,
    /// heartsLife and naturalArmorRating: the invulnerability after a fresh hit, and that hit.
    hearts: i32,
    last_hit: i32,
    /// maxHurtTime is no longer 0: the dragon has been hurt since it was loaded.
    pub(crate) stung: bool,
    /// Entity.ticksExisted.
    pub(crate) ticks: i32,
    /// field_40167_a, b and c: where it is going.
    pub(crate) goal: DVec3,
    /// field_40179_aC: it is after the player.
    pub(crate) hunting: bool,
    /// field_40163_ay and field_40161_az: it wants a new goal, and it is in what it cannot
    /// break, which slows it.
    pub(crate) lost: bool,
    pub(crate) slowed: bool,
    /// field_40162_d and field_40164_e: the yaw and the height of its last 64 ticks.
    trail: [(f64, f64); 64],
    index: i32,
    /// field_40173_aw and field_40172_ax: how far through a beat its wings are.
    pub(crate) previous_beat: f32,
    pub(crate) beat: f32,
    /// randomYawVelocity.
    pub(crate) turning: f32,
    /// posX, posY and posZ of each part.
    pub(crate) parts: [DVec3; PARTS],
    /// field_41013_bH: the crystal that heals it, and that it has gone up.
    pub(crate) crystal: Option<i32>,
    pub(crate) burst: bool,
    /// field_40178_aA.
    pub(crate) dying: i32,
}

impl Dragon {
    fn new(seed: u64) -> Self {
        Self {
            rand: JavaRandom::new(seed as i64),
            health: HEALTH,
            hurt_time: 0,
            hearts: 0,
            last_hit: 0,
            stung: false,
            ticks: 0,
            goal: DVec3::new(0., 100., 0.),
            hunting: false,
            lost: false,
            slowed: false,
            trail: [(0., 0.); 64],
            index: -1,
            previous_beat: 0.,
            beat: 0.,
            turning: 0.,
            parts: [DVec3::ZERO; PARTS],
            crystal: None,
            burst: false,
            dying: 0,
        }
    }

    /// EntityDragon.func_40160_a at the end of the tick: its yaw and its height `back` ago.
    pub(crate) fn was(&self, back: i32) -> (f64, f64) {
        self.trail[(self.index.wrapping_sub(back) & 63) as usize]
    }

    /// The start of the living update: where it is goes into what it remembers.
    pub(crate) fn remember(&mut self, yaw: f32, height: f64) {
        if self.index < 0 {
            self.trail = [(f64::from(yaw), height); 64];
        }
        self.index = (self.index + 1) & 63;
        self.trail[self.index as usize] = (f64::from(yaw), height);
    }

    /// What its renderer reads: the trail from the tick now to the 63rd before it.
    pub(crate) fn remembered(&self) -> [(f32, f64); 64] {
        std::array::from_fn(|back| {
            let (yaw, height) = self.was(back as i32);
            (yaw as f32, height)
        })
    }

    pub(crate) fn part_box(&self, part: usize) -> BoundingBox {
        let (width, height) = SIZES[part];
        crate::world_mobs::bounds(self.parts[part], (width, height), 0.)
    }

    /// EntityLiving.onEntityUpdate's counters.
    pub(crate) fn count_down(&mut self) {
        self.ticks += 1;
        self.hurt_time = (self.hurt_time - 1).max(0);
        self.hearts = (self.hearts - 1).max(0);
    }

    /// EntityLiving.attackEntityFrom as far as its health goes: whether it was hurt, and
    /// whether that was a fresh hit.
    pub(crate) fn hurt(&mut self, amount: i32) -> (bool, bool) {
        if self.health <= 0 {
            return (false, false);
        }
        if self.hearts > 10 {
            if amount <= self.last_hit {
                return (false, false);
            }
            self.health -= amount - self.last_hit;
            self.last_hit = amount;
            return (true, false);
        }
        self.last_hit = amount;
        self.hearts = 20;
        self.health -= amount;
        self.hurt_time = 10;
        self.stung = true;
        (true, true)
    }
}

/// EntityEnderEye: where it flies to, for how long it has, and whether it will drop.
pub(crate) struct Eye {
    pub(crate) rand: JavaRandom,
    pub(crate) goal: DVec3,
    pub(crate) ticks: i32,
    pub(crate) drops: bool,
}

pub(crate) enum Thing {
    Dragon(Box<Dragon>),
    /// EntityEnderCrystal, by its innerRotation (field_41032_a).
    Crystal(i32),
    Eye(Eye),
    /// EntityEnderPearl, which flies as every EntityThrowable does.
    Pearl(Box<Arrow>),
}

impl Entity {
    fn of_the_end(thing: Thing, at: DVec3, yaw: f32, seed: u64) -> Self {
        // Every entity's fields but its kind are a falling block's at rest.
        let mut entity = Self::falling(at, 0, seed);
        entity.kind = Kind::End(thing);
        entity.yaw = yaw;
        entity
    }

    pub(crate) fn dragon(at: DVec3, yaw: f32, seed: u64) -> Self {
        Self::of_the_end(Thing::Dragon(Box::new(Dragon::new(seed))), at, yaw, seed)
    }

    /// EntityEnderCrystal set down by setLocationAndAngles: its position is a block up it.
    pub(crate) fn crystal(on: DVec3, yaw: f32, seed: u64) -> Self {
        let spin = JavaRandom::new(seed as i64).int(100_000) as i32;
        Self::of_the_end(Thing::Crystal(spin), on + DVec3::Y, yaw, seed)
    }

    /// EntityEnderEye(World, x, y, z) and func_40090_a: off to a place, or to twelve blocks
    /// from here on the way there and eight up. Four in five are found again.
    pub(crate) fn eye(at: DVec3, to: DVec3, seed: u64) -> Self {
        let mut rand = JavaRandom::new(seed as i64);
        let (dx, dz) = (to.x - at.x, to.z - at.z);
        let far = (dx * dx + dz * dz).sqrt() as f32;
        let goal = if far > 12. {
            let far = f64::from(far);
            DVec3::new(at.x + dx / far * 12., at.y + 8., at.z + dz / far * 12.)
        } else {
            to
        };
        let drops = rand.int(5) > 0;
        let eye = Eye {
            rand,
            goal,
            ticks: 0,
            drops,
        };
        Self::of_the_end(Thing::Eye(eye), at, 0., seed)
    }

    /// EntityEnderPearl(World, EntityLiving), thrown as a snowball is.
    pub(crate) fn pearl(eyes: DVec3, yaw: f32, pitch: f32, seed: u64) -> Self {
        let player = Some(crate::world_mobs::Target::Player);
        let mut entity = Self::thrown(eyes, yaw, pitch, player, false, seed);
        let kind = std::mem::replace(&mut entity.kind, Kind::Tnt { fuse: 0 });
        if let Kind::Thrown { flight, .. } = kind {
            entity.kind = Kind::End(Thing::Pearl(flight));
        }
        entity
    }

    pub(crate) fn as_dragon(&self) -> Option<&Dragon> {
        match &self.kind {
            Kind::End(Thing::Dragon(dragon)) => Some(dragon),
            _ => None,
        }
    }

    pub(crate) fn as_dragon_mut(&mut self) -> Option<&mut Dragon> {
        match &mut self.kind {
            Kind::End(Thing::Dragon(dragon)) => Some(dragon),
            _ => None,
        }
    }

    /// How many of Entity.nextEntityID it takes: a dragon's parts are entities after it.
    pub(crate) fn ids(&self) -> i32 {
        if self.as_dragon().is_some() {
            1 + PARTS as i32
        } else {
            1
        }
    }

    /// EntityLiving.moveFlying: a push of `speed` along (`strafe`, `forward`) from where it
    /// faces.
    pub(crate) fn push_flying(&mut self, strafe: f32, forward: f32, speed: f32) {
        let length = (strafe * strafe + forward * forward).sqrt();
        if length < 0.01 {
            return;
        }
        let scale = speed / length.max(1.);
        let (strafe, forward) = (strafe * scale, forward * scale);
        let turn = self.yaw * std::f32::consts::PI / 180.;
        let (sin, cos) = (java_sin(turn), java_cos(turn));
        self.motion.velocity.x += f64::from(strafe * cos - forward * sin);
        self.motion.velocity.z += f64::from(forward * cos + strafe * sin);
    }
}

impl Thing {
    /// boundingBox. The dragon's own is what setSize(16, 8) gives; nothing hits that, but
    /// its parts.
    pub(crate) fn bounds(&self, at: DVec3) -> BoundingBox {
        match self {
            Self::Dragon(_) => crate::world_mobs::bounds(at, (16., 8.), 0.),
            Self::Crystal(_) => crate::world_mobs::bounds(at - DVec3::Y, (2., 2.), 0.),
            Self::Eye(_) | Self::Pearl(_) => crate::world_mobs::bounds(at, (0.25, 0.25), 0.),
        }
    }

    /// How the session's entity store shows it: the dragon by EntityList's number for it, and
    /// the others by the ones Release 1.0's EntityList has for them.
    pub(crate) fn shown(&self) -> crate::entities::Kind {
        use crate::entities::Kind;
        match self {
            Self::Dragon(_) => Kind::Mob(63),
            Self::Crystal(_) => Kind::Object { kind: 200 },
            Self::Eye(_) => Kind::Object { kind: 15 },
            Self::Pearl(_) => Kind::Object { kind: 14 },
        }
    }

    /// EntityList's name.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Dragon(_) => "EnderDragon",
            Self::Crystal(_) => "EnderCrystal",
            Self::Eye(_) => "EyeOfEnderSignal",
            Self::Pearl(_) => "ThrownEnderpearl",
        }
    }

    /// Whether what is thrown and shot stops at it (canBeCollidedWith), itself or its parts.
    pub(crate) fn solid(&self) -> bool {
        matches!(self, Self::Dragon(_) | Self::Crystal(_))
    }

    /// writeEntityToNBT. An eye saves nothing in Java, and flies to the middle of the world
    /// when it is read; where it was going and whether it drops are kept here.
    pub(crate) fn to_nbt(&self, fields: &mut Vec<(&str, Tag)>) {
        match self {
            Self::Dragon(dragon) => fields.extend([
                ("Health", Tag::Short(dragon.health as i16)),
                ("HurtTime", Tag::Short(dragon.hurt_time as i16)),
                ("DeathTime", Tag::Short(0)),
                ("AttackTime", Tag::Short(0)),
                ("DragonDying", Tag::Short(dragon.dying as i16)),
            ]),
            Self::Crystal(_) => {}
            Self::Eye(eye) => fields.extend([
                ("Goal", Tag::List(6, eye.goal.to_array().map(Tag::Double).into())),
                ("Age", Tag::Short(eye.ticks as i16)),
                ("Drops", Tag::Byte(i8::from(eye.drops))),
            ]),
            Self::Pearl(a) => fields.extend([
                ("xTile", Tag::Short(a.tile.x as i16)),
                ("yTile", Tag::Short(a.tile.y as i16)),
                ("zTile", Tag::Short(a.tile.z as i16)),
                ("inTile", Tag::Byte(a.in_tile as i8)),
                ("shake", Tag::Byte(a.shake as i8)),
                ("inGround", Tag::Byte(i8::from(a.in_ground))),
            ]),
        }
    }
}

/// One of these read from its chunk, in a world that has them; its motion and the rest that
/// every entity has are the caller's to read. A pearl has lost whoever threw it, as Java's
/// has, and takes nobody anywhere.
pub(crate) fn from_nbt(name: &str, tag: &Tag, at: DVec3, yaw: f32, seed: u64) -> Option<Entity> {
    if !crate::late::known() || !at.is_finite() {
        return None;
    }
    Some(match name {
        "EnderDragon" => {
            let mut entity = Entity::dragon(at, yaw, seed);
            let dragon = entity.as_dragon_mut()?;
            if tag.get("Health").is_some() {
                dragon.health = i32::from(tag.short("Health")).clamp(0, HEALTH);
            }
            dragon.hurt_time = i32::from(tag.short("HurtTime")).clamp(0, 10);
            dragon.dying = i32::from(tag.short("DragonDying")).clamp(0, DYING - 1);
            entity
        }
        "EnderCrystal" => Entity::crystal(at - DVec3::Y, yaw, seed),
        "EyeOfEnderSignal" => {
            let mut entity = Entity::eye(at, at, seed);
            if let (Kind::End(Thing::Eye(eye)), &[x, y, z]) =
                (&mut entity.kind, &tag.doubles("Goal")[..])
            {
                eye.goal = DVec3::new(x, y, z);
                eye.ticks = tag.short("Age").into();
                eye.drops = tag.byte("Drops") != 0;
            }
            entity
        }
        "ThrownEnderpearl" => {
            let mut entity = Entity::pearl(at, 0., 0., seed);
            (entity.position, entity.previous) = (at, at);
            if let Kind::End(Thing::Pearl(flight)) = &mut entity.kind {
                flight.owner = None;
            }
            entity
        }
        _ => return None,
    })
}
