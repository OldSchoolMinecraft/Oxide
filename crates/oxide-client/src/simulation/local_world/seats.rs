//! Several players in one world. `LocalWorld`'s own fields are the player acting now; a `Seat`
//! holds the same fields for everybody else, and `as_player` swaps the two for as long as
//! something is done as another player. The one at this computer, the host, is entity 1 and
//! acts unless something says otherwise, so with nobody else here nothing is ever swapped.
//!
//! One dimension is loaded at a time, so the guests go wherever the host goes.
// Most of this is for whoever serves the guests, which a build for the browser has nobody to.

use super::*;

/// The player whose computer runs the world.
pub(crate) const HOST: i32 = 1;
/// How many chunks round a guest are kept, as a Beta server's view-distance does, and how
/// many before one is let go again.
pub(crate) const GUEST_VIEW: i32 = 10;
pub(super) const GUEST_KEEP: i32 = GUEST_VIEW + 2;
/// The fastest a vehicle's rider can be steering, a little over what walking input adds up to.
const STEERING: f64 = 0.25;
/// No player is further out, up or down than Beta lets one be across, nor falls further.
const FURTHEST: f64 = 3.2e7;
/// The most events, and chat lines, kept for a guest whose client is not being told of them.
const NEWS: usize = 64;

/// Where a guest who has yet to come into the world is to be set down. Until the land there
/// is loaded they are held: not moved, hurt, hunted or seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Landing {
    /// Where their feet are, as their file said.
    Here,
    /// Beside the bed they slept in last, or at the world's spawn.
    Home,
    /// Where the host is.
    Host,
}

/// The fields of `LocalWorld` that are one player's own, held for a player not acting now.
macro_rules! seat {
    ($($field:ident: $kind:ty,)*) => {
        pub(super) struct Seat {
            $(pub(super) $field: $kind,)*
        }

        impl LocalWorld {
            fn exchange(&mut self, seat: &mut Seat) {
                $(std::mem::swap(&mut self.$field, &mut seat.$field);)*
            }
        }
    };
}

seat! {
    player: PlayerData,
    player_random: JavaRandom,
    life: Life,
    player_events: Vec<PlayerEvent>,
    open: Option<Open>,
    window_id: u8,
    player_order: i32,
    on_ground: bool,
    must_close: bool,
    push: DVec3,
    falling: bool,
    y_size: f32,
    motion: DVec3,
    knocked: Option<DVec3>,
    username: String,
    selected: u8,
    sneaking: bool,
    bed: Option<IVec3>,
    moved: Option<DVec3>,
    messages: Vec<&'static str>,
    shove: DVec3,
    vehicle: Option<i32>,
    flew_pig: bool,
    riding_input: DVec3,
    hook: Option<i32>,
    hook_left: Option<Entity>,
    fish_caught: u64,
    in_portal: bool,
    portal_time: (f32, f32),
    portal_cooldown: i32,
    softened: bool,
    cheats: Cheats,
    kept: Option<[Option<ItemStack>; 40]>,
    harms_creative: bool,
    landing: Option<Landing>,
    max_health: i16,
}

/// A player as anybody may look at them, whether they are acting or not.
#[derive(Clone, Copy)]
pub(crate) struct Someone<'a> {
    pub(crate) id: i32,
    pub(crate) name: &'a str,
    pub(crate) data: &'a PlayerData,
    pub(crate) selected: u8,
    pub(crate) vehicle: Option<i32>,
    pub(crate) hook: Option<i32>,
    /// The bed they lie in, or slept in last.
    pub(crate) bed: Option<IVec3>,
    pub(crate) sneaking: bool,
    /// Still to be set down (`Landing`).
    pub(crate) waiting: bool,
    pub(super) y_size: f32,
    pub(super) death_time: i32,
    pub(super) order: i32,
}

impl Someone<'_> {
    /// The player's posY: its eyes, 1.62 up, or 0.2 lying in bed, or 0.1 dead (yOffset).
    pub(crate) fn eyes(&self) -> DVec3 {
        let height = if self.data.sleeping {
            0.2_f32
        } else if self.data.health <= 0 {
            0.1
        } else {
            1.62 - self.y_size
        };
        self.data.feet + DVec3::Y * f64::from(height)
    }

    /// The player's boundingBox: 0.6 by 1.8, or 0.2 by 0.2 lying in bed or dead
    /// (EntityPlayer.sleepInBedAt's and onDeath's setSize).
    pub(crate) fn bounds(&self) -> BoundingBox {
        if self.data.sleeping || self.data.health <= 0 {
            let half = DVec3::new(f64::from(0.1_f32), 0., f64::from(0.1_f32));
            let feet = self.data.feet;
            BoundingBox {
                min: feet - half,
                max: feet + half + DVec3::Y * f64::from(0.2_f32),
            }
        } else {
            crate::player::body(self.data.feet)
        }
    }

    pub(crate) fn held(&self) -> Option<ItemStack> {
        self.data.slots[36 + usize::from(self.selected).min(8)]
    }

    /// DataWatcher 0 as Beta sends it: burning (1), sneaking (2) and riding (4).
    pub(crate) fn flags(&self) -> u8 {
        u8::from(self.data.fire > 0)
            | u8::from(self.sneaking) << 1
            | u8::from(self.vehicle.is_some()) << 2
    }

    /// EntityLiving.deathTime is up: the dead player has left the world.
    pub(super) fn gone(&self) -> bool {
        self.death_time > 20
    }

    fn seated(id: i32, seat: &Seat) -> Someone<'_> {
        Someone {
            id,
            name: &seat.username,
            data: &seat.player,
            selected: seat.selected,
            vehicle: seat.vehicle,
            hook: seat.hook,
            bed: seat.bed,
            sneaking: seat.sneaking,
            waiting: seat.landing.is_some(),
            y_size: seat.y_size,
            death_time: seat.life.death_time,
            order: seat.player_order,
        }
    }
}

impl LocalWorld {
    /// The player acting now, as a mob's or a hit's target.
    pub(super) fn me(&self) -> Target {
        Target::Player(self.acting)
    }

    /// The player acting now.
    pub(super) fn myself(&self) -> Someone<'_> {
        Someone {
            id: self.acting,
            name: &self.username,
            data: &self.player,
            selected: self.selected,
            vehicle: self.vehicle,
            hook: self.hook,
            bed: self.bed,
            sneaking: self.sneaking,
            waiting: self.landing.is_some(),
            y_size: self.y_size,
            death_time: self.life.death_time,
            order: self.player_order,
        }
    }

    /// Everybody, by ID and so the host first, those waiting to be set down among them.
    pub(crate) fn players(&self) -> impl Iterator<Item = Someone<'_>> {
        let seated = |(&id, seat)| Someone::seated(id, seat);
        self.seats
            .range(..self.acting)
            .map(seated)
            .chain(std::iter::once(self.myself()))
            .chain(self.seats.range(self.acting..).map(seated))
    }

    /// Everybody who is in the world.
    pub(super) fn present(&self) -> impl Iterator<Item = Someone<'_>> {
        self.players().filter(|p| !p.waiting)
    }

    /// The first player in the world after `last` that `wanted` picks: a walk over them all
    /// that leaves the world free to be changed between one and the next.
    pub(super) fn next_present(&self, last: i32, wanted: impl Fn(&Someone) -> bool) -> Option<i32> {
        self.present()
            .find(|p| p.id > last && wanted(p))
            .map(|p| p.id)
    }

    pub(crate) fn player_ids(&self) -> impl Iterator<Item = i32> {
        self.players().map(|p| p.id)
    }

    pub(crate) fn someone(&self, id: i32) -> Option<Someone<'_>> {
        if id == self.acting {
            return Some(self.myself());
        }
        self.seats.get(&id).map(|seat| Someone::seated(id, seat))
    }

    /// `someone`, unless they are waiting to be set down.
    pub(super) fn someone_present(&self, id: i32) -> Option<Someone<'_>> {
        self.someone(id).filter(|p| !p.waiting)
    }

    /// Only the host is here.
    pub(crate) fn alone(&self) -> bool {
        self.seats.is_empty()
    }

    /// Runs `f` with the player `id` acting, then gives the turn back. It may be asked for
    /// again inside `f`, for anybody. None when there is no such player.
    pub(crate) fn as_player<R>(&mut self, id: i32, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if id == self.acting {
            return Some(f(self));
        }
        let mut seat = self.seats.remove(&id)?;
        // SinglePlayerCommands' settings are the host's own but for the drops, which are the
        // world's whoever makes them.
        let drops = self.cheats.drops;
        self.exchange(&mut seat);
        let before = std::mem::replace(&mut self.acting, id);
        self.seats.insert(before, seat);
        if id != HOST {
            self.cheats = Cheats {
                drops,
                ..Default::default()
            };
        }
        self.swapped += 1;
        let result = f(self);
        self.swapped -= 1;
        // Whoever acted before is still seated: nobody is removed while a turn is borrowed.
        if let Some(mut seat) = self.seats.remove(&before) {
            self.exchange(&mut seat);
            self.acting = before;
            self.seats.insert(id, seat);
        }
        Some(result)
    }

    /// Lets another player in, with what their file kept or as a new player, and returns
    /// their entity ID. They are held until the land where they belong is loaded.
    pub(crate) fn add_player(&mut self, name: &str, saved: Option<PlayerData>) -> i32 {
        let id = self.next_entity;
        self.next_entity += 1;
        let dimension = self.player.dimension;
        // A player's constructor seeds its Entity.rand like any other entity's.
        let seed = self.seed_entity() as i64;
        let landing = match &saved {
            Some(player) if player.dimension == dimension => Landing::Here,
            _ if dimension == 0 => Landing::Home,
            _ => Landing::Host,
        };
        let mut player = saved.unwrap_or_else(|| {
            let mut player = Save::new_player(DVec3::ZERO);
            player.yaw = -180.;
            player
        });
        if landing != Landing::Here {
            // Asleep in another dimension's bed is not asleep here.
            (player.sleeping, player.sleep_timer) = (false, 0);
        }
        player.dimension = dimension;
        let seat = Seat {
            motion: player.motion,
            on_ground: player.on_ground,
            player,
            player_random: JavaRandom::new(seed),
            life: Life::default(),
            player_events: Vec::new(),
            open: None,
            window_id: 0,
            player_order: id,
            must_close: false,
            push: DVec3::ZERO,
            falling: false,
            y_size: 0.,
            knocked: None,
            username: name.to_owned(),
            selected: 0,
            sneaking: false,
            bed: None,
            moved: None,
            messages: Vec::new(),
            shove: DVec3::ZERO,
            vehicle: None,
            flew_pig: false,
            riding_input: DVec3::ZERO,
            hook: None,
            hook_left: None,
            fish_caught: 0,
            in_portal: false,
            portal_time: (0., 0.),
            portal_cooldown: 0,
            softened: false,
            cheats: Cheats::default(),
            kept: None,
            harms_creative: false,
            landing: Some(landing),
            max_health: 20,
        };
        self.seats.insert(id, seat);
        self.gather();
        id
    }

    /// Lets a guest go, out of bed and off any mount, and gives back what to keep of them.
    /// None for the host, for nobody, and while a turn is borrowed (`as_player`).
    pub(crate) fn remove_player(&mut self, id: i32) -> Option<PlayerData> {
        if id == HOST || id == self.acting || self.swapped > 0 {
            return None;
        }
        self.as_player(id, |w| {
            if w.landing.is_none() && w.player.sleeping {
                w.wake(true, false);
            }
            w.dismount();
            w.open = None;
            if let Some(hook) = w.hook.take().and_then(|h| w.entities.get_mut(&h)) {
                hook.dead = true;
            }
            (w.player.motion, w.player.on_ground) = (w.motion, w.on_ground);
        })?;
        let seat = self.seats.remove(&id)?;
        self.gather();
        Some(seat.player)
    }

    /// Off whatever the player rides, set down on top of it (Entity.mountEntity).
    pub(super) fn dismount(&mut self) {
        let Some(v) = self.vehicle else {
            return;
        };
        match self.entities.remove(&v) {
            Some(mut mount) => {
                self.mount(v, &mut mount);
                self.entities.insert(v, mount);
            }
            None => self.vehicle = None,
        }
    }

    /// Reads a guest's file, kept under `key`.
    pub(crate) fn load_guest(&self, key: &str) -> Result<Option<PlayerData>> {
        self.saving.load_guest(key.to_owned())
    }

    /// Writes a guest's file, waiting until it is written.
    pub(crate) fn save_guest(&self, key: &str, player: &PlayerData) -> Result<()> {
        self.saving.save_guest(key.to_owned(), player)
    }

    /// `save_guest` for a guest who stays, written behind the game's back: false when the
    /// disk is too busy to take it now. A failure is printed, as an autosave's is.
    pub(crate) fn autosave_guest(&mut self, id: i32, key: &str) -> Result<bool> {
        if id == HOST {
            return Ok(false);
        }
        let queued = self.as_player(id, |w| {
            (w.player.motion, w.player.on_ground) = (w.motion, w.on_ground);
            w.saving.queue_guest(key.to_owned(), &w.player)
        });
        queued.unwrap_or(Ok(false))
    }

    /// Works out where everybody is, for the chunks kept round them.
    pub(super) fn gather(&mut self) {
        let mut last = HOST;
        while let Some(id) = self.next_waiting(last) {
            last = id;
            self.aim_landing(id);
        }
        // Someone else's turn must not move the host's window.
        if let Some(host) = self.someone(HOST).map(|p| p.data.feet) {
            self.centre = current_chunk(host);
        }
        let mut centres = std::mem::take(&mut self.guest_centres);
        centres.clear();
        centres.extend(
            self.players()
                .filter(|p| p.id != HOST)
                .map(|p| current_chunk(p.data.feet)),
        );
        self.guest_centres = centres;
        for (_, seat) in self.seats.iter_mut().filter(|(id, _)| **id != HOST) {
            let old = seat.player_events.len().saturating_sub(NEWS);
            seat.player_events.drain(..old);
            let old = seat.messages.len().saturating_sub(NEWS);
            seat.messages.drain(..old);
        }
    }

    /// Whether a chunk is one of those kept round a guest, `keep` counting the few more that
    /// are not yet let go.
    pub(super) fn near_guest(&self, key: ChunkKey, keep: bool) -> bool {
        let radius = if keep { GUEST_KEEP } else { GUEST_VIEW };
        self.guest_centres
            .iter()
            .any(|c| (c.0 - key.0).abs().max((c.1 - key.1).abs()) <= radius)
    }

    /// Whether a chunk is near enough to anybody for its entities and tile entities to run.
    pub(super) fn simulated(&self, key: ChunkKey) -> bool {
        simulated(self.centre, key) || self.guest_centres.iter().any(|&c| simulated(c, key))
    }

    /// Puts a waiting guest's feet where they are bound for, so that the land there loads.
    fn aim_landing(&mut self, id: i32) {
        let Some(host) = self.someone(HOST).map(|p| p.data.feet) else {
            return;
        };
        let spawn = self.spawn_feet();
        self.as_player(id, |w| {
            w.player.feet = match w.landing {
                Some(Landing::Home) => w.player.spawn_bed.map_or(spawn, |bed| {
                    bed.as_dvec3() + DVec3::new(0.5, f64::from(0.1_f32), 0.5)
                }),
                Some(Landing::Host) => host,
                Some(Landing::Here) | None => return,
            };
        });
    }

    /// Where the EntityPlayer constructor puts a new player: a block above the spawn point.
    fn spawn_feet(&self) -> DVec3 {
        self.spawn.as_dvec3() + DVec3::new(0.5, 1., 0.5)
    }

    /// Sets down the guests whose land has loaded.
    pub(super) fn land_guests(&mut self) {
        let mut last = HOST;
        while let Some(id) = self.next_waiting(last) {
            last = id;
            self.as_player(id, |w| {
                if w.land_loaded(w.player.feet) {
                    w.set_down();
                }
            });
        }
    }

    fn next_guest(&self, last: i32) -> Option<i32> {
        self.player_ids().find(|&id| id > last)
    }

    fn next_waiting(&self, last: i32) -> Option<i32> {
        self.players()
            .find(|p| p.id > last && p.waiting)
            .map(|p| p.id)
    }

    /// The chunk at `feet` and those around it are loaded.
    fn land_loaded(&self, feet: DVec3) -> bool {
        let (x, z) = chunk_of(feet.floor().as_ivec3());
        (-1..=1).all(|dx| (-1..=1).all(|dz| self.terrain.chunks.contains_key(&(x + dx, z + dz))))
    }

    /// The end of a guest's wait: stands them in the world where they are bound for, clear of
    /// its blocks, and has their client told (`moved`).
    fn set_down(&mut self) {
        let Some(landing) = self.landing else {
            return;
        };
        let mut feet = self.player.feet;
        if landing == Landing::Home {
            // Minecraft.respawn: the bed slept in, if it's still there with room beside it.
            if let Some(bed) = self.player.spawn_bed {
                let spot = (self.terrain.block(bed) == block::BED)
                    .then(|| self.bed_spot(bed, 0))
                    .flatten();
                let Some(spot) = spot else {
                    self.messages
                        .push("Your home bed was missing or obstructed");
                    self.player.spawn_bed = None;
                    self.player.feet = self.spawn_feet();
                    if self.land_loaded(self.player.feet) {
                        self.set_down();
                    }
                    return;
                };
                feet = beside_bed(spot);
            } else {
                feet = self.spawn_ground();
            }
        }
        self.landing = None;
        // EntityPlayer.readEntityFromNBT: one saved asleep gets up beside the bed.
        if self.player.sleeping {
            self.bed = Some(self.eyes().floor().as_ivec3());
            self.wake(true, false);
            feet = self.player.feet;
        }
        // Entity.preparePlayerToSpawn: up until nothing is in the way.
        while feet.y < 128. && self.colliding(feet) {
            feet.y += 1.;
        }
        self.player.feet = feet;
        self.moved = Some(feet);
        self.settle();
    }

    /// World.setSpawnLocation's walk to solid ground, for one player only: the world's spawn
    /// stays, and the walk ends at the land that is loaded.
    fn spawn_ground(&mut self) -> DVec3 {
        let feet = self.spawn_feet();
        let spawn = self.spawn;
        let (mut x, mut z) = (spawn.x, spawn.z);
        for _ in 0..64 {
            let mut y = 63;
            while y < 127 && self.terrain.block(IVec3::new(x, y + 1, z)) != block::AIR {
                y += 1;
            }
            if self.terrain.block(IVec3::new(x, y, z)) != block::AIR {
                return feet + DVec3::new(f64::from(x - spawn.x), 0., f64::from(z - spawn.z));
            }
            let r = &mut self.player_random;
            let step = r.int(8) as i32 - r.int(8) as i32;
            let across = r.int(8) as i32 - r.int(8) as i32;
            if self
                .terrain
                .chunks
                .contains_key(&chunk_of(IVec3::new(x + step, 0, z + across)))
            {
                (x, z) = (x + step, z + across);
            }
        }
        feet
    }

    /// Standing still, having fallen nowhere, with the portal under them not to be minded.
    fn settle(&mut self) {
        self.motion = DVec3::ZERO;
        self.knocked = Some(DVec3::ZERO);
        self.push = DVec3::ZERO;
        self.shove = DVec3::ZERO;
        self.riding_input = DVec3::ZERO;
        self.player.fall_distance = 0.;
        self.life.falls.clear();
        self.life.drowned.clear();
        self.in_portal = false;
        self.portal_time = (0., 0.);
        self.portal_cooldown = 10;
        self.y_size = 0.;
    }

    /// The host is off to another dimension: every guest leaves with them, up from any bed,
    /// off any mount and with the hook and the window of the old world gone, and waits to be
    /// set down beside them.
    pub(super) fn guests_leave(&mut self, to: i8) {
        self.travels += 1;
        let mut last = HOST;
        while let Some(id) = self.next_guest(last) {
            last = id;
            self.as_player(id, |w| {
                if w.landing.is_none() && w.player.sleeping {
                    w.wake(true, false);
                }
                (w.player.sleeping, w.player.sleep_timer) = (false, 0);
                w.dismount();
                w.bed = None;
                (w.hook, w.hook_left) = (None, None);
                w.must_close |= w.open.take().is_some();
                w.moved = None;
                w.player.dimension = to;
                w.landing = Some(Landing::Host);
                w.settle();
            });
        }
    }

    /// `respawn` for a guest: a new player bound for their bed or the spawn, or for the host
    /// where neither is, with nobody else made to wait for the land there to load.
    pub(super) fn respawn_guest(&mut self) {
        if self.player.health > 0 {
            return;
        }
        self.dismount();
        let dimension = self.player.dimension;
        let mut player = Save::new_player(self.player.feet);
        player.yaw = -180.;
        player.dimension = dimension;
        player.spawn_bed = self.player.spawn_bed;
        self.player = player;
        self.life = Life::default();
        self.bed = None;
        (self.hook, self.hook_left) = (None, None);
        self.player_order = self.next_entity;
        self.landing = Some(if dimension == 0 {
            Landing::Home
        } else {
            Landing::Host
        });
        self.settle();
        self.gather();
    }

    /// The closest player to `from` in the world (World.getClosestPlayer), living or not,
    /// and their posX, posY and posZ.
    pub(super) fn nearest(
        &self,
        from: DVec3,
        wanted: impl Fn(&Someone) -> bool,
    ) -> Option<(i32, DVec3)> {
        let mut best: Option<(f64, i32, DVec3)> = None;
        for p in self.present().filter(wanted) {
            let eyes = p.eyes();
            let far = eyes.distance_squared(from);
            if best.is_none_or(|(nearest, ..)| far < nearest) {
                best = Some((far, p.id, eyes));
            }
        }
        best.map(|(_, id, eyes)| (id, eyes))
    }

    /// Whether anybody's eyes are within `reach` of a place.
    pub(super) fn anybody_within(&self, at: DVec3, reach: f64) -> bool {
        self.present()
            .any(|p| p.eyes().distance_squared(at) < reach * reach)
    }

    /// A guest's client says where they are now. What it would have found out about itself is
    /// worked out here, as Beta's server does (Entity.updateFallState): how far they fell,
    /// and what landing did to them. Whether they may be there is for the caller to judge.
    pub(crate) fn guest_moved(
        &mut self,
        id: i32,
        feet: DVec3,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    ) {
        if id != HOST {
            self.as_player(id, |w| w.moved_to(feet, yaw, pitch, on_ground));
        }
    }

    fn moved_to(&mut self, feet: DVec3, yaw: f32, pitch: f32, on_ground: bool) {
        if self.landing.is_some() || self.player.health <= 0 {
            return;
        }
        if yaw.is_finite() && pitch.is_finite() {
            self.player.yaw = yaw;
            self.player.pitch = pitch.clamp(-90., 90.);
        }
        if self.player.sleeping {
            return;
        }
        if self.vehicle.is_some() {
            // The mount carries them, and takes their falls.
            self.player.fall_distance = 0.;
            return;
        }
        if !feet.is_finite() || feet.abs().max_element() > FURTHEST {
            return;
        }
        if self.breaks_fall() {
            self.player.fall_distance = 0.;
        }
        let down = feet.y - self.player.feet.y;
        self.player.feet = feet;
        self.on_ground = on_ground;
        self.falling = down <= 0.;
        // A walking player's motion stays theirs; Beta's server only has the pull of gravity.
        self.motion = DVec3::new(0., -0.0784, 0.);
        if on_ground {
            let fallen = std::mem::take(&mut self.player.fall_distance);
            if fallen > 0. {
                self.landed(fallen);
            }
        } else if down < 0. {
            let fallen = f64::from(self.player.fall_distance) - down;
            self.player.fall_distance = fallen.min(FURTHEST) as f32;
        }
    }

    /// Water, a ladder or a cobweb where the player is: whatever they fell so far is forgotten.
    fn breaks_fall(&self) -> bool {
        let water = self
            .player_box()
            .inflate(DVec3::new(0., -f64::from(0.4_f32), 0.))
            .inflate(DVec3::splat(-0.001));
        let feet = self.player.feet;
        crate::movement_environment::water_current_box(&self.terrain, water).0
            || crate::movement_environment::on_ladder(&self.terrain, feet)
            || crate::movement_environment::blocks(self.player_box().inflate(DVec3::splat(-0.001)))
                .any(|p| self.terrain.block(p) == block::COBWEB)
    }

    /// EntityLiving.fall for the player acting: past three blocks it hurts, with the landing
    /// sound of the block below.
    pub(super) fn landed(&mut self, distance: f32) {
        let damage = (distance - 3.).ceil() as i32;
        if damage <= 0 {
            return;
        }
        self.queue_movement_damage(damage, true);
        let feet = self.player.feet;
        let below = (feet - DVec3::Y * f64::from(0.2_f32)).floor().as_ivec3();
        let id = self.terrain.block(below);
        let land = crate::sound_rules::BlockEvent::Land;
        if let Some(sound) = crate::sound_rules::block(id, land, feet) {
            self.sound(sound);
        }
    }

    /// A guest's breath, once a tick however often their client speaks (EntityLiving.
    /// onEntityUpdate); water, a ladder and a cobweb end a fall here as well, should the
    /// client say nothing while in them.
    pub(super) fn breathe(&mut self) {
        if self.breaks_fall() {
            self.player.fall_distance = 0.;
        }
        let height = crate::player::MATERIAL_EYE_HEIGHT - f64::from(self.y_size);
        let eyes = self.player.feet + DVec3::Y * height;
        if self.player.health <= 0 || !crate::interactions::eyes_in_water(&self.terrain, eyes) {
            self.player.air = 300;
            return;
        }
        self.player.air = self.player.air.saturating_sub(1);
        if self.player.air <= -20 {
            self.player.air = 0;
            self.queue_movement_damage(2, false);
        }
    }

    /// How a guest steers what they ride: the motion their client sends in place of a
    /// position, already slowed as its own update slows it.
    pub(crate) fn guest_steered(&mut self, id: i32, motion: DVec3) {
        if id != HOST {
            let flat = DVec3::new(motion.x, 0., motion.z);
            let input = if flat.is_finite() {
                flat.clamp_length_max(STEERING)
            } else {
                DVec3::ZERO
            };
            self.as_player(id, |w| w.riding_input = input);
        }
    }

    /// EntityPlayer.attackTargetEntityWithCurrentItem on another player: the held item's
    /// damage at any difficulty, their armour taking its share, a push away, the item's wear,
    /// and the attacker's wolves after them.
    pub(super) fn attack_player(&mut self, id: i32, inventory: &mut Inventory) {
        if self.landing.is_some() || self.player.health <= 0 {
            return;
        }
        let index = 36 + usize::from(inventory.selected).min(8);
        let held = inventory.slots[index];
        let mut damage = held.map_or(1, |s| weapon_damage(s.id)) + i32::from(self.falling);
        // SinglePlayerCommands' instantkill, by enough for any armour.
        if self.cheats.instant_kill {
            damage = 1000;
        }
        let by = Attacker {
            at: self.eyes(),
            who: Some(self.me()),
        };
        let alive = self.as_player(id, |w| {
            w.attack_by(Some(by), damage, false);
            w.landing.is_none() && w.player.health > 0
        });
        if let Some(stack) = held {
            damage_item(&mut inventory.slots[index], clicks::hit_wear(stack.id));
        }
        if alive == Some(true) {
            self.alert_wolves(Target::Player(id), true);
        }
    }

    /// A click in the open window with nobody else's changes lost: the window first shows
    /// what its container holds now, whoever changed it, and what the click makes of it goes
    /// straight back. `click` settles its transaction before it returns: a window with one
    /// waiting is not brought up to date.
    pub(crate) fn click_window<R>(
        &mut self,
        inventory: &mut Inventory,
        click: impl FnOnce(&mut Inventory) -> R,
    ) -> R {
        self.show_window(inventory);
        let result = click(inventory);
        self.store_window(inventory);
        result
    }

    /// Whether everybody alive has lain in bed long enough for the night to pass
    /// (World.isAllPlayersFullyAsleep).
    pub(super) fn everybody_asleep(&self) -> bool {
        let mut anybody = false;
        for p in self.players().filter(|p| p.data.health > 0) {
            if p.waiting || !p.data.sleeping || p.data.sleep_timer < 100 {
                return false;
            }
            anybody = true;
        }
        anybody
    }

    /// SpawnerAnimals.performSleepSpawning, which tries for every sleeper: whether a monster
    /// came for any of them.
    pub(super) fn sleep_spawns(&mut self) -> bool {
        let (mut came, mut last) = (false, 0);
        while let Some(id) = self.next_present(last, |p| p.data.sleeping) {
            last = id;
            came |= self.as_player(id, Self::sleep_spawn) == Some(true);
        }
        came
    }

    /// Whether somebody other than the player acting lies in the bed at `p`.
    pub(super) fn bed_taken(&self, p: IVec3) -> bool {
        self.seats
            .values()
            .any(|seat| seat.landing.is_none() && seat.player.sleeping && seat.bed == Some(p))
    }
}

/// Where someone getting up stands, on the free place beside a bed.
pub(super) fn beside_bed(spot: IVec3) -> DVec3 {
    DVec3::new(
        f64::from(spot.x as f32 + 0.5),
        f64::from(spot.y as f32 + 0.1),
        f64::from(spot.z as f32 + 0.5),
    )
}

#[cfg(test)]
mod tests;
