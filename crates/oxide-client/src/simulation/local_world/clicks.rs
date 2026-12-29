//! What PlayerControllerSP does with the player's clicks: digging and harvesting, placing, using
//! items and buckets, activating blocks, and hitting and using entities.

use super::*;

impl LocalWorld {
    /// PlayerControllerSP.clickBlock (`status` 0) and the end of sendBlockRemoving (2). Returns
    /// the block that broke, for World.playAuxSFX(2001).
    pub(crate) fn dig(
        &mut self,
        status: u8,
        hit: BlockHit,
        inventory: &mut Inventory,
    ) -> Option<(u8, u8)> {
        let pos = hit.pos;
        if !(0..128).contains(&pos.y) || !self.terrain.chunks.contains_key(&chunk_of(pos)) {
            return None;
        }
        match status {
            // Release 1.6.4's PlayerControllerMP.clickBlockCreative: a click that puts out
            // fire does only that; otherwise the block goes at once.
            0 if self.creative => {
                let side = pos + delta(hit.face.min(5));
                if self.terrain.block(side) == block::FIRE {
                    self.set_block(side, block::AIR, 0);
                    return None;
                }
                self.break_creatively(pos, inventory.held().map_or(0, |s| s.id))
            }
            0 => {
                // World.onBlockHit puts out fire on the clicked face.
                let side = pos + delta(hit.face.min(5));
                if self.terrain.block(side) == block::FIRE {
                    self.set_block(side, block::AIR, 0);
                }
                let tool = inventory.held().map_or(0, |s| s.id);
                self.clicked(pos, tool);
                let id = self.terrain.block(pos);
                // Block.blockStrength: EntityPlayer.getCurrentPlayerStrVsBlock slows in water
                // (at the eyes) and off the ground.
                let eyes = self.player.feet + DVec3::Y * crate::player::MATERIAL_EYE_HEIGHT;
                let in_water = crate::interactions::eyes_in_water(&self.terrain, eyes);
                let strength = crate::registry::strength(tool, id, in_water, self.on_ground);
                (id != block::AIR && strength >= 1.)
                    .then(|| self.remove(pos, inventory))
                    .flatten()
            }
            2 => self.remove(pos, inventory),
            _ => None,
        }
    }

    /// Release 1.6.4's PlayerControllerMP.onPlayerDestroyBlock in Creative: the block is gone,
    /// nothing drops and the tool does not wear; a sword in the hand breaks nothing. The half
    /// of a door, bed or piston that would drop the whole as its other half goes is taken
    /// after that other half, so it has nothing to drop (as BlockDoor.onBlockHarvested does).
    fn break_creatively(&mut self, pos: IVec3, tool: u16) -> Option<(u8, u8)> {
        if matches!(tool, 267 | 268 | 272 | 276 | 283) {
            return None;
        }
        let (id, meta) = self.terrain.block_state(pos);
        if id == block::AIR {
            return None;
        }
        let other = match id {
            // The upper half of a door: the lower one drops the door when it is left alone.
            block::WOOD_DOOR | block::IRON_DOOR if meta & 8 != 0 => Some(pos - IVec3::Y),
            // The half of a bed with bit 8 set: the other drops the bed.
            block::BED if meta & 8 != 0 => Some(pos - bed_step(meta)),
            // A piston's head: its base drops the piston.
            block::PISTON_EXT => Some(pos - delta(meta & 7)),
            _ => None,
        };
        if let Some(other) = other {
            self.set_block(other, block::AIR, 0);
        }
        self.set_block(pos, block::AIR, 0);
        Some((id, meta))
    }

    /// PlayerControllerSP.sendBlockRemoved: whether the tool can harvest is decided first, then
    /// the block is removed, the tool wears, and the block drops what it drops.
    pub(super) fn remove(&mut self, pos: IVec3, inventory: &mut Inventory) -> Option<(u8, u8)> {
        let (id, meta) = self.terrain.block_state(pos);
        if id == block::AIR {
            return None;
        }
        let index = 36 + usize::from(inventory.selected);
        let tool = inventory.slots[index].map_or(0, |s| s.id);
        let harvest = crate::registry::harvest(tool, id);
        let removed = self.set_block(pos, block::AIR, 0);
        // BlockTNT.onBlockDestroyedByPlayer: unlit TNT drops itself, lit TNT is primed.
        if removed && id == block::TNT {
            if meta & 1 == 0 {
                let tnt = ItemStack {
                    id: block::TNT.into(),
                    count: 1,
                    damage: 0,
                };
                self.blocks(|b| b.drop_stack(pos, tnt));
            } else {
                use block_update::Level;
                self.prime_tnt(pos);
            }
        }
        // ItemTool and ItemSword.onBlockDestroyed, ItemShears on leaves and cobweb.
        let amount = match tool {
            267 | 268 | 272 | 276 | 283 => 2,
            256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => 1,
            359 if matches!(id, block::LEAVES | block::COBWEB) => 1,
            // A mod's tool wears as Beta's of its kind does.
            _ => match crate::content::item(tool).and_then(|item| item.tool) {
                Some(own) if own.tool == crate::content::Tool::Sword => 2,
                Some(_) => 1,
                None => 0,
            },
        };
        damage_item(&mut inventory.slots[index], amount);
        // The mods hear of a block of theirs dug out, and of any dug with a tool of theirs.
        if removed && (crate::content::kind(id).is_some() || crate::content::item(tool).is_some()) {
            self.tell_mods(crate::content::WorldEvent::Broken {
                at: pos.to_array(),
                block: (id, meta),
                tool,
            });
        }
        if removed && harvest {
            self.harvest(pos, id, meta, inventory.slots[index].map_or(0, |s| s.id));
        }
        Some((id, meta))
    }

    /// Block.harvestBlock.
    fn harvest(&mut self, pos: IVec3, id: u8, meta: u8, tool: u16) {
        match id {
            // BlockLeaves.harvestBlock: shears take the leaves themselves.
            block::LEAVES if tool == 359 => {
                let leaves = ItemStack {
                    id: block::LEAVES.into(),
                    count: 1,
                    damage: (meta & 3).into(),
                };
                self.blocks(|b| b.drop_stack(pos, leaves));
            }
            // BlockSnow.harvestBlock: one snowball.
            block::SNOW => {
                let snowball = ItemStack {
                    id: 332,
                    count: 1,
                    damage: 0,
                };
                self.blocks(|b| b.drop_stack(pos, snowball));
            }
            _ => self.blocks(|b| b.drop_as_item(pos, id, meta)),
        }
        // BlockIce.harvestBlock: ice over something solid or liquid leaves flowing water.
        let below = self.terrain.block(pos - IVec3::Y);
        if id == block::ICE && (block_update::solid(below) || block_update::liquid(below)) {
            self.set_block(pos, block::WATER_MOVING, 0);
        }
    }

    /// Minecraft.clickMouse(1) on a block. PlayerControllerSP.sendPlaceBlock: the block's
    /// blockActivated, otherwise the held item's onItemUse, which places a block and uses one
    /// or acts on the block. When neither happens, sendUseItem.
    pub(crate) fn place(&mut self, hit: BlockHit, inventory: &mut Inventory) {
        let state = self.terrain.block_state(hit.pos);
        if placement::activates(state) {
            self.activate(hit.pos, inventory);
            return;
        }
        // A block of a mod's that is used, or an item a mod takes the use of on this block:
        // the mods are told, and the click does nothing else.
        let held = inventory.slots[36 + usize::from(inventory.selected)];
        // An item that puts down this very block goes on to (BlockGenericPipe lets a pipe
        // be placed against a pipe that is used).
        let places_it = held
            .and_then(|stack| crate::content::item(stack.id))
            .is_some_and(|item| item.places.is_some_and(|(id, _)| id == state.0));
        let kind = crate::content::kind(state.0);
        // A block that lets what places blocks be placed against it (`lets_place`).
        let places_any = kind.as_ref().is_some_and(|kind| kind.lets_place)
            && held.is_some_and(|stack| placement::block_item(stack.id).is_some());
        if !places_it
            && !places_any
            && kind.is_some_and(|kind| kind.usable & (1 << (state.1 & 15)) != 0)
        {
            self.tell_mods(crate::content::WorldEvent::Used {
                at: hit.pos.to_array(),
                face: hit.face,
                block: state,
                item: held,
            });
            return;
        }
        if let Some(item) = held
            && crate::content::claimed_use(item.id, Some(state.0))
        {
            self.tell_mods(crate::content::WorldEvent::ItemUsed {
                item,
                on: Some((hit.pos.to_array(), hit.face)),
            });
            return;
        }
        // BlockRedstoneOre.blockActivated glows, then lets the item be used.
        if matches!(state.0, block::REDSTONE_ORE | block::REDSTONE_ORE_LIT) {
            self.light_redstone_ore(hit.pos);
        }
        let index = 36 + usize::from(inventory.selected);
        let Some(stack) = inventory.slots[index] else {
            return;
        };
        if self.use_on(hit, &mut inventory.slots[index]) {
            return;
        }
        let plan = (0..128)
            .contains(&hit.pos.y)
            .then(|| placement::plan(&self.terrain, hit, stack, self.player.feet, self.player.yaw));
        // World.canBlockBePlacedAt: not where something that keeps blocks out stands.
        let Some(plan) = plan.flatten().filter(|plan| self.placement_clear(plan)) else {
            self.use_item(inventory);
            return;
        };
        for (p, id, meta) in plan.blocks {
            // ItemBlock places a piston, furnace or dispenser with metadata 0;
            // onBlockPlacedBy turns it.
            let first = if matches!(
                id,
                block::PISTON | block::STICKY_PISTON | block::FURNACE | block::DISPENSER
            ) {
                0
            } else {
                meta
            };
            if self.set_block(p, id, first) {
                self.blocks(|b| b.placed(p, id, meta));
                if crate::content::kind(id).is_some() {
                    self.tell_mods(crate::content::WorldEvent::Placed {
                        at: p.to_array(),
                        block: self.terrain.block_state(p),
                        face: hit.face,
                        item: stack,
                        yaw: self.player.yaw,
                        pitch: self.player.pitch,
                    });
                }
            }
        }
        inventory.slots[index] = (stack.count > 1).then_some(ItemStack {
            count: stack.count - 1,
            ..stack
        });
    }

    /// World.checkIfAABBIsClear over the blocks' collision boxes: none of the entities that
    /// keep blocks out (Entity.preventEntitySpawning: mobs, falling blocks, lit TNT, boats and
    /// minecarts) is in them. A block with no collision box, a torch or a flower, goes
    /// anywhere.
    fn placement_clear(&self, plan: &placement::Placement) -> bool {
        !plan.blocks.iter().any(|&(p, id, meta)| {
            crate::shapes::collision(p, id, meta).any(|bb| {
                // The others keep blocks out as well; whether the player placing it is in the
                // way was asked when the click was made out (`placement::plan`).
                let taken =
                    |p: Someone| p.id != self.acting && !p.gone() && p.bounds().intersects(bb);
                self.present().any(taken)
                    || self.entities.values().any(|e| {
                        !e.dead
                            && matches!(
                                e.kind,
                                Kind::Mob(_)
                                    | Kind::Tnt { .. }
                                    | Kind::Falling { .. }
                                    | Kind::Boat { .. }
                                    | Kind::Minecart { .. }
                            )
                            && e.bounds().intersects(bb)
                    })
            })
        })
    }

    /// Item.onItemUse for the items that act on a block: flint and steel lights the face,
    /// hoes till, bone meal grows, and a record goes into an empty jukebox.
    pub(super) fn use_on(&mut self, hit: BlockHit, slot: &mut Option<ItemStack>) -> bool {
        let Some(mut stack) = *slot else {
            return false;
        };
        let p = hit.pos;
        let (id, meta) = self.terrain.block_state(p);
        match stack.id {
            // ItemFlintAndSteel: fire on air beside the face; it wears either way.
            259 => {
                let q = p + delta(hit.face);
                if let Some(sound) =
                    crate::sound_rules::fire_ignite(&self.terrain, q, &mut self.item_random)
                {
                    self.sound(sound);
                    self.set_block(q, block::FIRE, 0);
                }
                damage_item(slot, 1);
            }
            // ItemHoe: dirt, or grass with air above clicked other than from below.
            290..=294 => {
                let above = self.terrain.block(p + IVec3::Y);
                if (hit.face == 0 || above != block::AIR || id != block::GRASS) && id != block::DIRT
                {
                    return false;
                }
                // Farmland's step sound, at (volume + 1) / 2 and 0.8 of its pitch.
                self.block_sound("step.gravel", 1., 0.8, p);
                self.set_block(p, block::FARMLAND, 0);
                damage_item(slot, 1);
            }
            // ItemDye's bone meal.
            351 if stack.damage == 15 => {
                match id {
                    block::SAPLING => self.blocks(|b| b.grow_tree(p, meta & 3)),
                    // BlockCrops.fertilize.
                    block::WHEAT => self.blocks(|b| b.set_meta_notify(p, 7)),
                    block::GRASS => self.bone_meal_grass(p),
                    _ => return false,
                }
                stack.count -= 1;
                *slot = (stack.count > 0).then_some(stack);
            }
            // ItemPainting: on a wall's side, if any art fits there.
            321 => {
                let direction = match hit.face {
                    2 => 0,
                    4 => 1,
                    3 => 2,
                    5 => 3,
                    _ => return false,
                };
                if self.hang_painting(p, direction) {
                    stack.count -= 1;
                    *slot = (stack.count > 0).then_some(stack);
                }
            }
            // ItemMinecart: on a rail.
            328 | 342 | 343 => {
                if !self.place_minecart(p, stack.id) {
                    return false;
                }
                stack.count -= 1;
                *slot = (stack.count > 0).then_some(stack);
            }
            // ItemRecord: BlockJukeBox.ejectRecord puts it in, then the music starts.
            2256 | 2257 => {
                if id != block::JUKEBOX || meta != 0 {
                    return false;
                }
                if let Some(Tile::Record(record)) = self.tile(p) {
                    *record = stack.id.into();
                }
                self.modified.insert(chunk_of(p));
                self.blocks(|b| b.set_meta_notify(p, 1));
                self.effects.push((1005, p, stack.id.into()));
                stack.count -= 1;
                *slot = (stack.count > 0).then_some(stack);
            }
            _ => return false,
        }
        true
    }

    /// The EntityPainting constructor and ItemPainting: of the arts that fit, one at random from
    /// the painting's own Random (the last tried when none do), hung if it fits.
    fn hang_painting(&mut self, tile: IVec3, direction: u8) -> bool {
        let seed = self.seed_entity();
        let count = crate::object_mesh::arts().len() as u8;
        let fitting: Vec<u8> = (0..count)
            .filter(|&art| self.painting_fits(None, tile, direction, art))
            .collect();
        let art = if fitting.is_empty() {
            count - 1
        } else {
            let mut rand = JavaRandom::new(seed as i64);
            fitting[rand.int(fitting.len() as u32)]
        };
        if !self.painting_fits(None, tile, direction, art) {
            return false;
        }
        self.add_entity(Entity::painting(tile, direction, art, seed));
        true
    }

    /// EntityPainting.func_410_i: nothing solid in its box, solid blocks behind all of it, and
    /// no other painting in the way.
    pub(super) fn painting_fits(
        &self,
        id: Option<i32>,
        tile: IVec3,
        direction: u8,
        art: u8,
    ) -> bool {
        let (centre, bb) = crate::world_entities::painting_place(tile, direction, art);
        // World.getCollidingBoundingBoxes, a block lower too.
        let (low, high) = (bb.min.floor().as_ivec3(), (bb.max + 1.).floor().as_ivec3());
        for x in low.x..high.x {
            for z in low.z..high.z {
                for y in low.y - 1..high.y {
                    if self
                        .terrain
                        .collision(IVec3::new(x, y, z))
                        .any(|b| b.intersects(bb))
                    {
                        return false;
                    }
                }
            }
        }
        let (_, width, height, ..) = crate::object_mesh::arts()[usize::from(art)];
        let (mut x, mut z) = (tile.x, tile.z);
        let across = f64::from(f32::from(width) / 32.);
        if direction.is_multiple_of(2) {
            x = (centre.x - across).floor() as i32;
        } else {
            z = (centre.z - across).floor() as i32;
        }
        let y = (centre.y - f64::from(f32::from(height) / 32.)).floor() as i32;
        for i in 0..i32::from(width / 16) {
            for j in 0..i32::from(height / 16) {
                let behind = if direction % 2 == 1 {
                    IVec3::new(tile.x, y + j, z + i)
                } else {
                    IVec3::new(x + i, y + j, tile.z)
                };
                if !block_update::solid(self.terrain.block(behind)) {
                    return false;
                }
            }
        }
        !self.entities.iter().any(|(&other, e)| {
            Some(other) != id
                && matches!(e.kind, Kind::Painting { .. })
                && e.bounds().intersects(bb)
        })
    }

    /// EntityPainting.onUpdate: every hundred ticks it checks it still fits, and falls off as
    /// an item when it doesn't.
    pub(super) fn tick_painting(&mut self, id: i32) {
        let entity = self.entities.get_mut(&id).expect("ticked by ID");
        let Kind::Painting {
            art,
            direction,
            tile,
            check,
        } = &mut entity.kind
        else {
            return;
        };
        let due = *check == 100;
        *check += 1;
        if !due {
            return;
        }
        *check = 0;
        let (art, direction, tile) = (*art, *direction, *tile);
        if !self.painting_fits(Some(id), tile, direction, art) {
            let mut painting = self.entities.remove(&id).expect("ticked by ID");
            self.drop_painting(&mut painting);
            self.entities.insert(id, painting);
        }
    }

    /// EntityPainting.attackEntityFrom, moveEntity and addVelocity: it comes off as an item.
    pub(super) fn drop_painting(&mut self, painting: &mut Entity) {
        if !painting.dead {
            painting.dead = true;
            let stack = ItemStack {
                id: 321,
                count: 1,
                damage: 0,
            };
            self.new_item(painting.position, stack, None, 0);
        }
    }

    /// ItemDye on grass: 128 tries, each walking a sixteenth of its number of steps over grass
    /// from above the block, to plant tall grass, or one time in ten a flower, on air.
    fn bone_meal_grass(&mut self, p: IVec3) {
        'tries: for i in 0..128 {
            let mut q = p + IVec3::Y;
            for _ in 0..i / 16 {
                let r = &mut self.item_random;
                q.x += r.int(3) as i32 - 1;
                q.y += (r.int(3) as i32 - 1) * r.int(3) as i32 / 2;
                q.z += r.int(3) as i32 - 1;
                if self.terrain.block(q - IVec3::Y) != block::GRASS
                    || block_update::normal(self.terrain.block(q))
                {
                    continue 'tries;
                }
            }
            if self.terrain.block(q) != block::AIR {
                continue;
            }
            if self.item_random.int(10) != 0 {
                self.set_block(q, block::TALL_GRASS, 1);
            } else if self.item_random.int(3) != 0 {
                self.set_block(q, block::DANDELION, 0);
            } else {
                self.set_block(q, block::POPPY, 0);
            }
        }
    }

    /// PlayerController.sendUseItem: the held item's onItemRightClick, whose result replaces it.
    /// Food heals (soup leaves its bowl) and buckets fill and empty.
    pub(crate) fn use_item(&mut self, inventory: &mut Inventory) {
        let index = 36 + usize::from(inventory.selected);
        let Some(stack) = inventory.slots[index] else {
            return;
        };
        if crate::content::claimed_use(stack.id, None) {
            self.tell_mods(crate::content::WorldEvent::ItemUsed {
                item: stack,
                on: None,
            });
            return;
        }
        if stack.id == 261 {
            self.shoot(inventory);
            return;
        }
        if matches!(stack.id, 332 | 344) {
            self.throw_snowball_or_egg(inventory, stack.id == 344);
            return;
        }
        if stack.id == 333 {
            self.launch_boat(inventory);
            return;
        }
        if stack.id == 346 {
            self.use_rod(inventory);
            return;
        }
        let bucket = |id| {
            Some(ItemStack {
                id,
                count: 1,
                damage: 0,
            })
        };
        // ItemFood's heal amounts.
        let heal = match stack.id {
            260 => 4,
            282 => 10,
            297 => 5,
            319 => 3,
            320 => 8,
            322 => 42,
            349 => 2,
            350 => 5,
            357 => 1,
            // What a mod said its item heals.
            id => crate::content::item(id)
                .and_then(|item| item.food)
                .unwrap_or(0),
        };
        inventory.slots[index] = if heal > 0 {
            self.heal(heal);
            if stack.id == 282 {
                bucket(281)
            } else {
                (stack.count > 1).then_some(ItemStack {
                    count: stack.count - 1,
                    ..stack
                })
            }
        } else if matches!(stack.id, 325..=327 | 335)
            || crate::content::bucket_liquid(stack.id).is_some()
        {
            match self.bucket(stack.id) {
                Some(id) => bucket(id),
                None => return,
            }
        } else {
            return;
        };
    }

    /// ItemSnowball and ItemEgg.onItemRightClick: one off the held stack, thrown where the
    /// player looks.
    fn throw_snowball_or_egg(&mut self, inventory: &mut Inventory, egg: bool) {
        let index = 36 + usize::from(inventory.selected);
        let Some(stack) = inventory.slots[index] else {
            return;
        };
        inventory.slots[index] = (stack.count > 1).then_some(ItemStack {
            count: stack.count - 1,
            ..stack
        });
        let pitch = 0.4 / (self.item_random.float() * 0.4 + 0.8);
        let feet = self.player.feet;
        self.sound(crate::sound_rules::Sound::new(
            "random.bow",
            0.5,
            pitch,
            feet,
        ));
        let eyes = feet + DVec3::Y * f64::from(1.62_f32) + DVec3::Y * f64::from(0.12_f32);
        let (yaw, look) = (self.player.yaw, self.player.pitch);
        let seed = self.seed_entity();
        let thrown = Entity::thrown(eyes, yaw, look, Some(self.me()), egg, seed);
        self.add_entity(thrown);
    }

    /// ItemBow.onItemRightClick: an arrow from the inventory (hotbar first), fired where the
    /// player looks.
    fn shoot(&mut self, inventory: &mut Inventory) {
        // Release 1.6.4's ItemBow: in Creative it needs no arrow, and its arrows can't be
        // picked up.
        if !self.creative {
            let Some(slot) = (36..45)
                .chain(9..36)
                .find(|&i| inventory.slots[i].is_some_and(|s| s.id == 262))
            else {
                return;
            };
            let stack = inventory.slots[slot].as_mut().expect("found");
            stack.count -= 1;
            if stack.count == 0 {
                inventory.slots[slot] = None;
            }
        }
        let pitch = 1. / (self.item_random.float() * 0.4 + 0.8);
        let feet = self.player.feet;
        self.sound(crate::sound_rules::Sound::new(
            "random.bow",
            1.,
            pitch,
            feet,
        ));
        // posY is at the eyes, and getEyeHeight adds 0.12.
        let eyes = feet + DVec3::Y * f64::from(1.62_f32) + DVec3::Y * f64::from(0.12_f32);
        let (yaw, look) = (self.player.yaw, self.player.pitch);
        let seed = self.seed_entity();
        let own = !self.creative;
        let arrow = Entity::arrow(eyes, yaw, look, Some(self.me()), own, seed);
        self.add_entity(arrow);
    }

    /// ItemBucket.onItemRightClick: a ray 5 blocks from the eyes. Empty, it takes a still
    /// source of water or lava; full, it pours a flowing source beside the face hit when that
    /// is air or not solid; milk empties on any block. Returns the bucket it becomes.
    fn bucket(&mut self, item: u16) -> Option<u16> {
        let hit = self.look_ray(item == 325)?;
        let (id, meta) = self.terrain.block_state(hit.pos);
        match item {
            325 if meta == 0 && block_update::liquid(id) => {
                // A mod's liquid goes into its own bucket, and stays where it has none.
                let full = match id {
                    block::WATER_MOVING | block::WATER_STILL => 326,
                    block::LAVA_MOVING | block::LAVA_STILL => 327,
                    _ => crate::content::liquid(id).and_then(|(_, kind)| kind.bucket)?,
                };
                self.set_block(hit.pos, block::AIR, 0);
                Some(full)
            }
            325 => None,
            335 => Some(325),
            _ => {
                let q = hit.pos + delta(hit.face);
                if block_update::solid(self.terrain.block(q)) {
                    return None;
                }
                // ItemBucket: water boils away in the Nether.
                if item == 326 && self.in_nether() {
                    let pitch = 2.6 + (self.random.float() - self.random.float()) * 0.8;
                    self.block_sound("random.fizz", 0.5, pitch, hit.pos);
                    for _ in 0..8 {
                        let r =
                            DVec3::new(self.math.double(), self.math.double(), self.math.double());
                        let smoke = crate::ambient_particles::Spawned::LargeSmoke;
                        self.particle(smoke, q.as_dvec3() + r, DVec3::ZERO);
                    }
                    return Some(325);
                }
                let liquid = match item {
                    326 => block::WATER_MOVING,
                    327 => block::LAVA_MOVING,
                    _ => crate::content::bucket_liquid(item)?,
                };
                self.set_block(q, liquid, 0);
                Some(325)
            }
        }
    }

    pub(super) fn look_ray(&self, liquids: bool) -> Option<BlockHit> {
        let p = &self.player;
        crate::targeting::item_ray(&self.terrain, p.feet, p.yaw, p.pitch, liquids)
    }

    /// World.playSoundEffect at the middle of a block.
    fn block_sound(&mut self, name: &str, volume: f32, pitch: f32, p: IVec3) {
        let at = p.as_dvec3() + DVec3::splat(0.5);
        self.sound(crate::sound_rules::Sound::new(name, volume, pitch, at));
    }

    /// EntityPlayer.attackTargetEntityWithCurrentItem on a mob or another player: the held
    /// item's damage, one more while falling (or standing), then the item's hitEntity.
    pub(crate) fn attack_entity(&mut self, id: i32, inventory: &mut Inventory) {
        if id != self.acting && self.someone_present(id).is_some() {
            self.attack_player(id, inventory);
            return;
        }
        if !self.entities.get(&id).is_some_and(|e| {
            matches!(
                e.kind,
                Kind::Mob(_)
                    | Kind::Fireball { .. }
                    | Kind::Painting { .. }
                    | Kind::Boat(_)
                    | Kind::Minecart(_)
            )
        }) || self.player.health <= 0
        {
            return;
        }
        if let Some(mut painting) = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, Kind::Painting { .. }))
            .then(|| self.entities.remove(&id).expect("checked"))
        {
            self.drop_painting(&mut painting);
            self.entities.insert(id, painting);
            return;
        }
        // EntityBoat and EntityMinecart.attackEntityFrom with the held item's damage.
        if let Some(mut boat) = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, Kind::Boat(_) | Kind::Minecart(_)))
            .then(|| self.entities.remove(&id).expect("checked"))
        {
            let held = inventory.slots[36 + usize::from(inventory.selected)];
            let damage = held.map_or(1, |s| weapon_damage(s.id)) + i32::from(self.falling);
            self.hurt_vehicle(id, &mut boat, damage);
            self.entities.insert(id, boat);
            return;
        }
        // EntityFireball.attackEntityFrom: off where the player looks, wearing nothing.
        if let Some(look) = self.look_of(self.me())
            && let Some(fireball) = self.entities.get_mut(&id)
            && matches!(fireball.kind, Kind::Fireball { .. })
        {
            fireball.deflect(look);
            return;
        }
        let index = 36 + usize::from(inventory.selected);
        let held = inventory.slots[index];
        let mut damage = held.map_or(1, |s| weapon_damage(s.id));
        if self.falling {
            damage += 1;
        }
        // SinglePlayerCommands' instantkill: attackEntityFrom(player, Integer.MAX_VALUE).
        if self.cheats.instant_kill {
            damage = i32::MAX;
        }
        let from = self.eyes();
        let mut mob = self.entities.remove(&id).expect("checked");
        let by = Attacker {
            at: from,
            who: Some(self.me()),
        };
        mob.attack_mob(Some(by), damage, self);
        let alive = mob.alive();
        if let Some(l) = mob.living()
            && self.mod_events.len() < 4096
        {
            self.tell_mods(crate::content::WorldEvent::PlayerAttack {
                id,
                name: l.species.saved_name(),
                item: held,
                health: l.health,
            });
        }
        if let Some(stack) = held {
            match stack.id {
                // ItemSaddle.hitEntity saddles a pig too.
                329 => saddle(&mut mob, &mut inventory.slots[index]),
                id => damage_item(&mut inventory.slots[index], hit_wear(id)),
            }
        }
        self.entities.insert(id, mob);
        if alive {
            self.alert_wolves(Target::Entity(id), true);
        }
    }

    /// EntityPlayer.alertWolves: the player's tame wolves within 16 blocks with no target of
    /// their own stand and go after the mob (not a creeper, nor one of themselves) or the other
    /// player; when the player attacked, sitting ones stay put.
    pub(super) fn alert_wolves(&mut self, foe: Target, attacked: bool) {
        use crate::world_mobs::Species;
        match foe {
            Target::Player(id) if id == self.acting => return,
            Target::Player(_) => {}
            Target::Entity(id) => {
                let ticking = self.ticking.filter(|t| t.0 == id).map(|(_, s)| s);
                let foe = self.entities.get(&id).and_then(|e| e.living());
                let owned = foe.is_some_and(|l| l.flags & 4 != 0 && l.owner == self.username);
                match foe.map(|l| l.species).or(ticking) {
                    None | Some(Species::Creeper) => return,
                    Some(Species::Wolf) if owned => return,
                    Some(_) => {}
                }
            }
        }
        let eyes = self.eyes();
        let bb = BoundingBox {
            min: eyes - DVec3::new(16., 4., 16.),
            max: eyes + DVec3::new(17., 5., 17.),
        };
        let wolves = crate::world_mobs::Surroundings::mobs_in(self, bb, Species::Wolf);
        for wolf in wolves {
            let username = self.username.clone();
            let l = self.entities.get_mut(&wolf).expect("listed").living_mut();
            let mine = l.flags & 4 != 0 && l.owner == username;
            if mine && l.target.is_none() && !(attacked && l.flags & 1 != 0) {
                l.flags &= !1;
                l.target = Some(foe);
            }
        }
    }

    /// EntityPlayer.useCurrentItemOnEntity: the mob's interact (milking, shearing, a saddled
    /// pig), otherwise the held item's saddleEntity (a saddle on a pig, dye on a sheep).
    pub(crate) fn use_on_entity(&mut self, id: i32, inventory: &mut Inventory) {
        use crate::world_mobs::Species;
        let index = 36 + usize::from(inventory.selected);
        if let Some(mut cart) = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, Kind::Minecart(_)))
            .then(|| self.entities.remove(&id).expect("checked"))
        {
            self.use_minecart(id, &mut cart, inventory);
            self.entities.insert(id, cart);
            return;
        }
        // EntityBoat.interact: on, or off again.
        if let Some(mut boat) = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, Kind::Boat(_)))
            .then(|| self.entities.remove(&id).expect("checked"))
        {
            if boat.rider.is_none_or(|r| r == self.me()) {
                self.mount(id, &mut boat);
            }
            self.entities.insert(id, boat);
            return;
        }
        let Some(mut mob) = self
            .entities
            .get(&id)
            .is_some_and(|e| matches!(e.kind, Kind::Mob(_)))
            .then(|| self.entities.remove(&id).expect("checked"))
        else {
            return;
        };
        let held = inventory.slots[index];
        let (rider, me) = (mob.rider, self.me());
        let l = mob.living_mut();
        let used = match (l.species, held.map(|s| s.id)) {
            // A mod's creature: its mod is told, and does what its interact does.
            (Species::Mod(_), _) => {
                if let Some(kind) = l.species.modded()
                    && self.mod_events.len() < 4096
                {
                    self.tell_mods(crate::content::WorldEvent::EntityUsed {
                        id,
                        owner: kind.owner.clone(),
                        name: kind.name.clone(),
                        item: held,
                    });
                }
                true
            }
            // EntityCow.interact.
            (Species::Cow, Some(325)) => {
                inventory.slots[index] = Some(ItemStack {
                    id: 335,
                    count: 1,
                    damage: 0,
                });
                true
            }
            (Species::Wolf, _) => {
                let username = self.username.clone();
                let wild = l.flags & 4 == 0;
                let (used, left) = mob.wolf_interact(held, &username);
                inventory.slots[index] = left;
                // The hearts (7) or smoke (6) of a bone given to a wild wolf.
                if wild && used && self.statuses.len() < 256 {
                    let tame = mob.living().expect("a wolf").flags & 4 != 0;
                    self.statuses.push((id, if tame { 7 } else { 6 }));
                }
                used
            }
            // EntityPig.interact: a saddled pig nobody else rides takes the player on, or off.
            (Species::Pig, _) if l.flags & 1 != 0 && rider.is_none_or(|r| r == me) => {
                self.mount(id, &mut mob);
                true
            }
            // EntitySheep.interact: 2 to 4 wool flying off, and the shears wear.
            (Species::Sheep, Some(359)) if l.flags & 16 == 0 => {
                l.flags |= 16;
                let color = l.flags & 15;
                let count = 2 + l.rand.int(3);
                for _ in 0..count {
                    let wool = ItemStack {
                        id: block::WOOL.into(),
                        count: 1,
                        damage: color.into(),
                    };
                    let dropped = self.new_item(mob.position + DVec3::Y, wool, None, 10);
                    let r = &mut mob.living_mut().rand;
                    let y = r.float() * 0.05;
                    let x = (r.float() - r.float()) * 0.1;
                    let z = (r.float() - r.float()) * 0.1;
                    if let Some(item) = dropped.and_then(|i| self.entities.get_mut(&i)) {
                        item.motion.velocity += DVec3::new(x.into(), y.into(), z.into());
                    }
                }
                damage_item(&mut inventory.slots[index], 1);
                false
            }
            _ => false,
        };
        if !used && let Some(stack) = held {
            match stack.id {
                329 => saddle(&mut mob, &mut inventory.slots[index]),
                // ItemDye.saddleEntity: an unshorn sheep takes the dye's wool colour.
                351 => {
                    let l = mob.living_mut();
                    let color = !(stack.damage as u8) & 15;
                    if l.species == Species::Sheep && l.flags & 16 == 0 && l.flags & 15 != color {
                        l.flags = l.flags & !15 | color;
                        take_one(&mut inventory.slots[index]);
                    }
                }
                _ => {}
            }
        }
        self.entities.insert(id, mob);
    }

    /// Entity.mountEntity for the player and a mob out of the list: off it, onto its back,
    /// or on.
    pub(super) fn mount(&mut self, id: i32, mob: &mut Entity) {
        if self.vehicle == Some(id) {
            mob.rider = None;
            self.vehicle = None;
            let top = mob.bounds().max.y;
            let feet = DVec3::new(mob.position.x, top, mob.position.z);
            self.player.feet = feet;
            self.moved = Some(feet);
            return;
        }
        if let Some(old) = self.vehicle.and_then(|v| self.entities.get_mut(&v)) {
            old.rider = None;
        }
        if let Some(Target::Entity(r)) = mob.rider {
            self.unseat(Target::Entity(r));
        }
        self.vehicle = Some(id);
        mob.rider = Some(self.me());
    }

    /// Puts the player on a creature, or takes them off what they ride (`None`, or the same
    /// again), as a mod asks. A creature another player is on is not to be had.
    pub(super) fn mount_for_mod(&mut self, id: Option<i32>) -> bool {
        let Some(mount) = id.or(self.vehicle) else {
            return false;
        };
        let taken = |p: Someone| p.id != self.acting && p.vehicle == Some(mount);
        if self.players().any(taken) {
            return false;
        }
        let off = self.vehicle == Some(mount);
        let Some(mut mob) = self.entities.remove(&mount) else {
            if off {
                self.vehicle = None;
            }
            return off;
        };
        let can = off || mob.living().is_some();
        if can {
            self.mount(mount, &mut mob);
        }
        self.entities.insert(mount, mob);
        can
    }

    /// Block.blockActivated for the blocks that do something.
    pub(super) fn activate(&mut self, p: IVec3, inventory: &mut Inventory) {
        match self.terrain.block(p) {
            block::CRAFTING_TABLE => self.open_window(1, "Crafting", vec![p], inventory),
            block::FURNACE | block::FURNACE_LIT => {
                self.open_window(2, "Furnace", vec![p], inventory)
            }
            block::DISPENSER => self.open_window(3, "Trap", vec![p], inventory),
            block::CHEST => self.open_chest(p, inventory),
            // BlockNote: the next pitch, then play it.
            block::NOTE_BLOCK => {
                if let Some(Tile::Note(note, _)) = self.tile(p) {
                    *note = (*note + 1) % 25;
                    self.modified.insert(chunk_of(p));
                }
                self.play_note(p);
            }
            block::CAKE => self.eat_cake(p),
            block::JUKEBOX => self.blocks(|b| b.throw_record(p)),
            block::BED => self.use_bed(p),
            _ => self.blocks(|b| b.use_block(p)),
        }
    }

    /// Block.onBlockClicked, when a press starts digging: note blocks play, cake is eaten,
    /// redstone ore glows, doors, trapdoors, levers and buttons work as when used, and flint
    /// and steel marks TNT lit (without notifying).
    fn clicked(&mut self, p: IVec3, tool: u16) {
        match self.terrain.block(p) {
            block::NOTE_BLOCK => self.play_note(p),
            block::CAKE => self.eat_cake(p),
            block::REDSTONE_ORE | block::REDSTONE_ORE_LIT => self.light_redstone_ore(p),
            block::WOOD_DOOR | block::TRAPDOOR | block::LEVER | block::BUTTON => {
                self.blocks(|b| b.use_block(p))
            }
            block::TNT if tool == 259 => {
                self.blocks(|b| b.set_meta(p, 1));
            }
            _ => {}
        }
    }
}

/// ItemSword and ItemTool.hitEntity: how much hitting somebody wears what is held. A mod's
/// sword wears by 1 and its tools by 2, as Beta's do.
pub(super) fn hit_wear(item: u16) -> u16 {
    match item {
        267 | 268 | 272 | 276 | 283 => 1,
        256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => 2,
        id => match crate::content::item(id).and_then(|item| item.tool) {
            Some(own) if own.tool == crate::content::Tool::Sword => 1,
            Some(_) => 2,
            None => 0,
        },
    }
}
