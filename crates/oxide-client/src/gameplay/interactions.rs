//! Fixed-tick input controller. Multiplayer commands never fabricate drops or inventory changes.
use crate::{
    inventory::ItemStack,
    registry,
    targeting::{BlockHit, Target},
    terrain::Terrain,
};
use glam::{DVec3, IVec3};
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Dig {
        status: u8,
        hit: BlockHit,
    },
    Use(Option<BlockHit>),
    Entity {
        id: i32,
        attack: bool,
    },
    Hit(BlockHit),
    /// Alpha's PlayerControllerMP.sendBlockRemoving: the button is still held on this block.
    Mining(BlockHit),
    /// Alpha's PlayerControllerMP.func_6468_a: the button let go of the block it held.
    Release,
    /// A right click on the pet under the hand (`InteractionInput::pat`). It is the game's
    /// own: no server hears of it.
    Pat,
}
#[derive(Clone, Copy)]
struct Mining {
    hit: BlockHit,
    progress: f32,
    previous_progress: f32,
    ticks: u32,
}
#[derive(Default)]
pub struct Controller {
    mining: Option<Mining>,
    cooldown: u8,
    use_delay: u8,
    entity_delay: u8,
    accumulator: f64,
    attack_press: bool,
    use_press: bool,
    awaiting: Option<(IVec3, (u8, u8), u8)>,
    /// Native singleplayer mines by PlayerControllerSP's rules instead.
    pub local: bool,
    /// The singleplayer world is in Creative mode: blocks break at a click.
    pub creative: bool,
    /// An Alpha 1.2.6 or Beta 1.1_02 server breaks the block itself, counting a dig packet
    /// a tick.
    pub alpha: bool,
    hitting: bool,
    /// A press waiting for its tick: Minecraft.clickMouse(0).
    pressed: bool,
}
impl Controller {
    pub fn press_attack(&mut self) {
        self.attack_press = true;
    }

    pub fn press_use(&mut self) {
        self.use_press = true;
    }

    pub fn break_predicted(&mut self, hit: BlockHit) {
        if self
            .awaiting
            .is_some_and(|(pos, state, _)| (pos, state) == (hit.pos, hit.state))
        {
            self.awaiting = None;
        }
    }

    pub fn reset(&mut self) -> Vec<Command> {
        let c = self.mining.take().map(|m| Command::Dig {
            status: 1,
            hit: m.hit,
        });
        self.accumulator = 0.;
        self.awaiting = None;
        self.attack_press = false;
        if std::mem::take(&mut self.hitting) {
            return vec![Command::Release];
        }
        c.into_iter().collect()
    }
    pub fn cracks(&self) -> Option<(BlockHit, u8)> {
        let m = self.mining?;
        let partial = (self.accumulator / 0.05).clamp(0., 1.) as f32;
        let progress = m.previous_progress + (m.progress - m.previous_progress) * partial;
        (progress > 0.).then(|| (m.hit, ((progress * 10.) as u8).min(9)))
    }
    pub fn advance(
        &mut self,
        seconds: f64,
        input: InteractionInput,
        terrain: &Terrain,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        self.accumulator += seconds.clamp(0., 0.25);
        // A press/release can both arrive before the next redraw. Start a fresh
        // attack on that input event, while keeping held mining at 20 Hz.
        if std::mem::take(&mut self.attack_press)
            && input.attack
            && (self.local || self.alpha || self.mining.is_none())
        {
            self.pressed = true;
            self.accumulator = self.accumulator.max(0.05);
        }
        // Minecraft.runTick: every right-click press clicks at once and restarts the 5-tick repeat.
        if std::mem::take(&mut self.use_press) && input.use_item {
            self.use_delay = 0;
            self.accumulator = self.accumulator.max(0.05);
        }
        // Cancel immediately on release or target change. Both controllers keep mining
        // through a change of tool, and a new block only restarts the damage, within the
        // same tick. sendBlockRemoving matches the position only, so a state change at
        // the target (a door, trapdoor, lever or button its click toggled) keeps mining.
        if !self.alpha
            && self.mining.is_some_and(|m| {
                !input.attack || !matches!(input.target,Some(Target::Block(h)) if h.pos==m.hit.pos)
            })
        {
            if self.local {
                self.mining = None;
            } else {
                commands.extend(self.reset());
            }
        }
        // PlayerControllerSP.resetBlockRemoving on release also ends the wait between blocks.
        if self.local && !input.attack {
            self.cooldown = 0;
            self.pressed = false;
        }
        while self.accumulator + 1e-12 >= 0.05 {
            self.accumulator = (self.accumulator - 0.05).max(0.);
            commands.extend(self.tick(input, terrain));
        }
        commands
    }
    fn tick(&mut self, input: InteractionInput, terrain: &Terrain) -> Vec<Command> {
        if let Some(m) = &mut self.mining {
            m.previous_progress = m.progress;
        }
        let mut out = Vec::new();
        let tool = input.held.map_or(0, |s| s.id);
        if let Some((pos, state, time)) = &mut self.awaiting {
            if terrain.block_state(*pos) != *state || *time == 0 {
                self.awaiting = None;
            } else {
                *time -= 1;
            }
        }
        self.use_delay = self.use_delay.saturating_sub(1);
        self.entity_delay = self.entity_delay.saturating_sub(1);
        // PlayerControllerMP.blockHitDelay only delays mining, never right-click.
        let cooling = self.cooldown > 0;
        self.cooldown = self.cooldown.saturating_sub(1);
        if input.use_item && self.use_delay == 0 {
            // Beta clicks again every 5 ticks held; release 1.6.4's rightClickDelayTimer,
            // which Creative mode keeps, every 4.
            self.use_delay = if self.creative { 4 } else { 5 };
            // A pet under an empty hand takes the click, as an entity in the way does: it is
            // patted.
            if input.pat {
                out.push(Command::Pat);
                return out;
            }
            match input.target {
                Some(Target::Entity(id)) => out.push(Command::Entity { id, attack: false }),
                Some(Target::Block(h)) => out.push(Command::Use(Some(h))),
                None => {
                    if input.held.is_some() {
                        out.push(Command::Use(None));
                    }
                }
            }
            return out;
        }
        if self.alpha {
            return self.mine_alpha(input, cooling, out);
        }
        if self.local
            && input.attack
            && let Some(Target::Block(h)) = input.target
        {
            return self.mine_local(h, input, terrain, cooling, out);
        }
        // Minecraft.clickMouse(0): a press clicks its block there and then. Only the held
        // button waits, for blockHitDelay after mining a block and 5 ticks between clicks.
        let pressed = std::mem::take(&mut self.pressed);
        if !input.attack {
            return out;
        }
        match input.target {
            Some(Target::Entity(id)) => {
                if !cooling && self.entity_delay == 0 {
                    out.push(Command::Entity { id, attack: true });
                    self.entity_delay = 5;
                }
            }
            Some(Target::Block(h)) => {
                if self.awaiting.is_some_and(|a| a.0 == h.pos) {
                    return out;
                }
                if terrain.block_state(h.pos) != h.state {
                    return out;
                }
                let strength = registry::strength(tool, h.state.0, input.in_water, input.on_ground)
                    * input.digging.on(tool, h.state.0);
                if self.mining.is_none() {
                    if cooling && !pressed {
                        return out;
                    }
                    // PlayerControllerMP.clickBlock: a block that gives way at once (tall
                    // grass, a torch) breaks on every click, as fast as they come.
                    out.push(Command::Dig { status: 0, hit: h });
                    if strength >= 1. {
                        self.awaiting = Some((h.pos, h.state, 40));
                        // Held, the next click is 5 ticks after this one.
                        self.cooldown = 4;
                        return out;
                    } else {
                        self.mining = Some(Mining {
                            hit: h,
                            progress: 0.,
                            previous_progress: 0.,
                            ticks: 0,
                        });
                    }
                }
                // Minecraft processes clickBlock and sendBlockRemoving in the
                // same input tick: the first mining hit must sound immediately.
                // sendBlockRemoving itself waits out blockHitDelay.
                if cooling {
                    return out;
                }
                if let Some(m) = &mut self.mining {
                    m.hit = h;
                    m.progress += strength;
                    if m.ticks % 4 == 0 {
                        out.push(Command::Hit(h));
                    }
                    m.ticks += 1;
                    if m.progress >= 1. {
                        out.push(Command::Dig { status: 2, hit: h });
                        self.mining = None;
                        self.awaiting = Some((h.pos, h.state, 40));
                        self.cooldown = 5;
                    }
                }
            }
            None => {}
        }
        out
    }
}
impl Controller {
    /// Minecraft.clickMouse(0) on a press: PlayerControllerSP.clickBlock, which the world
    /// answers (onBlockHit, onBlockClicked, and breaking a block that gives way at once).
    /// Then each tick held, sendBlockRemoving: after a break, 5 ticks' wait; on a new block
    /// the damage starts over without a click; on the same block it adds up until it breaks.
    fn mine_local(
        &mut self,
        h: BlockHit,
        input: InteractionInput,
        terrain: &Terrain,
        cooling: bool,
        mut out: Vec<Command>,
    ) -> Vec<Command> {
        // Release 1.6.4's PlayerControllerMP in Creative: the click breaks the block, and
        // held, another breaks every time blockHitDelay's five ticks run out. Nothing cracks.
        if self.creative {
            self.mining = None;
            if std::mem::take(&mut self.pressed) {
                // clickBlock sets blockHitDelay to 5, and the same tick's
                // onPlayerDamageBlock takes one off: the next break is 5 ticks on.
                out.push(Command::Dig { status: 0, hit: h });
                self.cooldown = 4;
            } else if !cooling {
                // Held, onPlayerDamageBlock breaks when the delay has run out and sets
                // it to 5 again, untouched that tick: 6 ticks to the one after.
                out.push(Command::Dig { status: 0, hit: h });
                self.cooldown = 5;
            }
            return out;
        }
        if std::mem::take(&mut self.pressed) {
            out.push(Command::Dig { status: 0, hit: h });
        }
        if cooling || terrain.block_state(h.pos) != h.state {
            return out;
        }
        let tool = input.held.map_or(0, |s| s.id);
        let strength = registry::strength_with(
            tool,
            h.state.0,
            input.in_water,
            input.on_ground,
            crate::enchanting::efficiency(input.held),
        ) * input.digging.on(tool, h.state.0);
        self.advance_mining(h, strength, out)
    }

    /// Alpha's PlayerControllerMP. A click on the press and every 5 ticks held, which only
    /// matters to the server before any damage; then each tick held a dig packet, the damage
    /// adding up on the same block and starting over on a new one.
    fn mine_alpha(
        &mut self,
        input: InteractionInput,
        cooling: bool,
        mut out: Vec<Command>,
    ) -> Vec<Command> {
        let click = std::mem::take(&mut self.pressed) || self.entity_delay == 0;
        match input.target.filter(|_| input.attack) {
            Some(Target::Block(h)) => {
                if click {
                    self.entity_delay = 5;
                    if self
                        .mining
                        .is_none_or(|m| m.hit.pos != h.pos || m.progress == 0.)
                    {
                        out.push(Command::Dig { status: 0, hit: h });
                    }
                }
                self.hitting = true;
                out.push(Command::Mining(h));
                if cooling {
                    return out;
                }
                let tool = input.held.map_or(0, |s| s.id);
                let more = crate::enchanting::efficiency(input.held);
                let (wet, down) = (input.in_water, input.on_ground);
                let strength = strength(true, tool, h.state.0, wet, down, more)
                    * input.digging.on(tool, h.state.0);
                return self.advance_mining(h, strength, out);
            }
            Some(Target::Entity(id)) if click => {
                out.push(Command::Entity { id, attack: true });
                self.entity_delay = 5;
            }
            _ => {}
        }
        if std::mem::take(&mut self.hitting) {
            if let Some(m) = &mut self.mining {
                (m.progress, m.previous_progress) = (0., 0.);
            }
            self.cooldown = 0;
            out.push(Command::Release);
        }
        out
    }

    fn advance_mining(
        &mut self,
        h: BlockHit,
        strength: f32,
        mut out: Vec<Command>,
    ) -> Vec<Command> {
        match &mut self.mining {
            Some(m) if m.hit.pos == h.pos => {
                m.hit = h;
                m.progress += strength;
                if m.ticks % 4 == 0 {
                    out.push(Command::Hit(h));
                }
                m.ticks += 1;
                if m.progress >= 1. {
                    out.push(Command::Dig { status: 2, hit: h });
                    *m = Mining {
                        progress: 0.,
                        previous_progress: 0.,
                        ticks: 0,
                        ..*m
                    };
                    self.cooldown = 5;
                }
            }
            _ => {
                self.mining = Some(Mining {
                    hit: h,
                    progress: 0.,
                    previous_progress: 0.,
                    ticks: 0,
                });
            }
        }
        out
    }
}
/// Whether a dig command breaks its block there and then, so that the break's sound and
/// debris are due (World.playAuxSFX 2001). `status` is 0 for the click and 2 for the last of
/// the mining; `strength` is Block.blockStrength for the held tool, and `fire` says the click
/// was on a face with fire against it.
///
/// Outside Creative the mining's end breaks it, and the click only a block that gives way at
/// once. In Creative (release 1.6.4's clickBlockCreative) every click breaks its block,
/// unless it put out fire instead or a sword is in the hand.
pub fn breaks_now(creative: bool, status: u8, held: u16, strength: f32, fire: bool) -> bool {
    if creative {
        status == 0 && !fire && !matches!(held, 267 | 268 | 272 | 276 | 283)
    } else {
        status == 2 || status == 0 && strength >= 1.
    }
}

/// Block.blockStrength. Alpha 1.2.6's gold tools dig like wood, and its shovels are no faster
/// on farmland or soul sand.
/// `more` is what efficiency adds (`registry::strength_with`).
pub fn strength(
    alpha: bool,
    tool: u16,
    block: u8,
    in_water: bool,
    on_ground: bool,
    more: f32,
) -> f32 {
    use crate::block::{FARMLAND, SOULSAND};
    let tool = match tool {
        256 | 269 | 273 | 277 | 284 if alpha && matches!(block, FARMLAND | SOULSAND) => 0,
        284..=286 if alpha => tool - 15,
        _ => tool,
    };
    registry::strength_with(tool, block, in_water, on_ground, more)
}

#[derive(Clone, Copy, Default)]
pub struct InteractionInput {
    pub attack: bool,
    pub use_item: bool,
    pub target: Option<Target>,
    pub held: Option<ItemStack>,
    pub in_water: bool,
    pub on_ground: bool,
    /// Haste and mining fatigue.
    pub digging: crate::gameplay::effects::Digging,
    /// A pet that can be patted is under the empty hand of a sneaking player, nearer than
    /// `target`: a right click pats it instead of reaching what is behind it.
    pub pat: bool,
}

/// A mod's liquid made of water counts, as Material.water does.
pub fn eyes_in_water(terrain: &Terrain, eye: DVec3) -> bool {
    eyes_in(terrain, eye, crate::block_update::water)
}
pub fn eyes_in_lava(terrain: &Terrain, eye: DVec3) -> bool {
    eyes_in(terrain, eye, crate::block_update::lava)
}
/// Entity.isInsideOfMaterial.
fn eyes_in(terrain: &Terrain, eye: DVec3, liquid: fn(u8) -> bool) -> bool {
    let p = eye.floor().as_ivec3();
    let (id, meta) = terrain.block_state(p);
    if !liquid(id) {
        return false;
    }
    let level = if meta >= 8 { 0 } else { meta };
    let air = f32::from(level + 1) / 9. - 1_f32 / 9.;
    eye.y < f64::from((p.y + 1) as f32 - air)
}

#[cfg(test)]
mod tests;
