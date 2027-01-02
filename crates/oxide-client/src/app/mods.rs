//! Lua mods in the game: what the mod host is shown of the game, and what the game does of
//! what the mods ask. Every hook the game has for mods goes through here; the browser build,
//! which has no mods, gets hooks that do nothing.

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::frame_metrics::mod_time::{Stage, stage};

/// The Get Mods screen's list of the repository's mods as last read, and the jobs reading it
/// and downloading from it.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct CatalogJobs {
    list: Option<mod_catalog::Catalog>,
    fetching: Option<std::sync::mpsc::Receiver<Result<mod_catalog::Catalog>>>,
    installing: Option<std::sync::mpsc::Receiver<(mod_catalog::Entry, Result<std::path::PathBuf>)>>,
}

/// The keys the game reads for itself: its controls as the player has bound them, and Escape,
/// which no screen rebinds. A mod's default key may not be one of them.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn taken_keys(options: &settings::Settings) -> Vec<KeyCode> {
    let mut keys = options.bindings.clone();
    keys.push(KeyCode::Escape);
    keys
}

/// What the game holds for its mods' drawing.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(crate) struct Drawing {
    /// The maps being drawn for mods.
    maps: mod_map::Maps,
    /// The atlas's tiles as the maps colour their blocks by them, once one has been asked for
    /// since the atlas last changed.
    tile_colors: Option<Arc<mod_map::TileColors>>,
    /// A mod's screen is the one the game is showing.
    shown: bool,
    /// The blocks near the player as the mods read them, when it was filled in and about
    /// which chunk; `None` while no mod reads them.
    world: Option<(Arc<mod_events::WorldView>, Instant, (i32, i32))>,
    /// The entities the mods read, as the last frame has them, and which kinds these are.
    entities: (u16, Arc<Vec<mod_events::EntityView>>),
    spare_entities: Arc<Vec<mod_events::EntityView>>,
    /// The atlas tiles the mods have filled, and what the atlas held there before.
    tiles: Vec<mod_events::TileSlot>,
    saved_tiles: Vec<(u16, image::RgbaImage)>,
    /// The tiles of the sheet of items the mods have filled, and what it held there.
    item_tiles: Vec<mod_events::TileSlot>,
    saved_item_tiles: Vec<(u16, image::RgbaImage)>,
    /// The atlas and its animations as they were, while it is enlarged for the mods' tiles.
    native_atlas: Option<(
        image::RgbaImage,
        Vec<crate::texture_animation::PackAnimation>,
    )>,
    /// The clouds of the weather a mod has put in the game's place, while one has.
    weather: Option<crate::modding::mod_weather::CloudVolume>,
    /// That weather where the camera is, when it was last worked out, and how much it
    /// dims the sky (rain and snow together).
    weather_here: Option<(mod_events::WeatherHere, Instant, f32)>,
    /// Where it rains about the camera, kept between frames.
    rain_columns: crate::modding::mod_weather::RainColumns,
    /// That weather as the last frame had it, for where its rain splashes.
    weather_field: Option<crate::modding::mod_weather::WeatherField>,
    /// How much of its light a mod's sky takes from the land under it: an eclipse.
    sky_darkness: f32,
    /// How wide the mods have the view just now, beside the player's field of view, while
    /// it glides to where they want it.
    fov: Option<f32>,
    /// What spreads the light mods gave a colour, while one has, and how it is shown.
    glow: Option<crate::glow::Worker>,
    glow_look: Option<crate::renderer::GlowLook>,
    /// The word for the host of the friend's world being played (`p2p::join::scope`).
    pub(crate) friend: Option<String>,
    /// What the minimap that was built into the game left for the world being played.
    pub(crate) old_minimap: Option<Arc<crate::modding::old_minimap::OldMinimap>>,
    /// How the frame the mods are drawing is seen, if one of them says.
    perspective: Option<camera::Perspective>,
    /// Since when a turn of theirs waits for the world's tick to end.
    turn_due: Option<Instant>,
    /// The emotes the client knows, as the mods are given them.
    emotes: Arc<Vec<(String, String)>>,
}

/// How far from the player's chunk the mods can read blocks, in chunks, and how old what
/// they read may be.
#[cfg(not(target_arch = "wasm32"))]
const MOD_WORLD_REACH: i32 = 10;
#[cfg(not(target_arch = "wasm32"))]
const MOD_WORLD_AGE: Duration = Duration::from_millis(50);

/// How long the mods' turn waits for the world's tick, cut over several frames, to end: as long
/// as a HUD's drawing stands. Frames further apart than this have whole ticks or no wait.
#[cfg(not(target_arch = "wasm32"))]
const TURN_WAIT: Duration = Duration::from_millis(4);

/// The side in pixels up to which the atlas's tiles are enlarged for a mod's picture.
#[cfg(not(target_arch = "wasm32"))]
const MOD_TILE_SIDE: u32 = 64;

/// Lit sections given to the renderer in one frame, at least: a batch is not split. Each is
/// 23 KB.
#[cfg(not(target_arch = "wasm32"))]
const GLOW_SECTIONS: usize = 24;

#[cfg(not(target_arch = "wasm32"))]
impl Drawing {
    /// Tells the coloured light, if there is any, of a chunk that changed, came or went.
    pub(crate) fn glow_chunk(&self, terrain: &Terrain, key: crate::terrain::ChunkPos) {
        if let Some(worker) = &self.glow {
            worker.chunk(key, terrain.chunks.get(&key).cloned());
        }
    }

    /// The atlas tiles the mods have filled now. `paint` puts them into an atlas.
    pub(crate) fn set_tiles(&mut self, tiles: Vec<mod_events::TileSlot>) {
        self.tiles = tiles;
    }

    /// Paints the mods' tiles into a terrain atlas that has none of them: a texture pack
    /// just loaded, or the game's own after `unpaint`. `pack` is the texture pack in use,
    /// whose own pictures take the place of the mods' where a tile names one and the pack
    /// has it. A picture finer than the atlas's tiles is not shrunk to them: the whole atlas
    /// is enlarged, each texel to a square of its own colour, up to `MOD_TILE_SIDE`.
    pub(crate) fn paint(&mut self, atlas: &mut assets::Atlas, pack: Option<&std::path::Path>) {
        self.saved_tiles.clear();
        self.native_atlas = None;
        if atlas.pixels.width() < 16 || atlas.pixels.height() < 16 {
            return;
        }
        // The mods' tiles go below Beta's 16 rows too.
        if atlas.pixels.height() < atlas.pixels.width() / 16 * assets::ATLAS_ROWS {
            atlas.pixels = assets::tall_atlas(std::mem::take(&mut atlas.pixels));
        }
        let wanted: Vec<&str> = self
            .tiles
            .iter()
            .filter_map(|slot| slot.pack.as_ref().map(|pack| pack.path.as_str()))
            .collect();
        let from_pack = match pack {
            Some(pack) if !wanted.is_empty() => assets::pack_images(pack, &wanted),
            _ => vec![None; wanted.len()],
        };
        let mut from_pack = wanted.iter().zip(from_pack);
        let mut pictures = Vec::with_capacity(self.tiles.len());
        let mut moving = Vec::new();
        for slot in &self.tiles {
            // The same part of the pack's file as of the mod's own, whatever its size.
            let replaced = slot.pack.as_ref().and_then(|pack| {
                let (_, image) = from_pack.next()?;
                let image = image?;
                let scale = |value: u32, side: u32, of: u32| {
                    (u64::from(value) * u64::from(side) / u64::from(of.max(1))) as u32
                };
                let [x, y, part_width, part_height] = pack.part;
                let (left, top) = (
                    scale(x, image.width(), pack.of[0]),
                    scale(y, image.height(), pack.of[1]),
                );
                let (wide, high) = (
                    scale(part_width, image.width(), pack.of[0]).max(1),
                    scale(part_height, image.height(), pack.of[1]).max(1),
                );
                (left + wide <= image.width() && top + high <= image.height())
                    .then(|| image::imageops::crop_imm(&image, left, top, wide, high).to_image())
            });
            // A pack's picture stands still; the mod's own may move.
            let frames = slot.frames.clone().filter(|_| replaced.is_none());
            let Some(picture) = replaced.or_else(|| {
                image::RgbaImage::from_raw(slot.width, slot.height, slot.rgba.to_vec())
            }) else {
                continue;
            };
            pictures.push((slot.tile, picture));
            if let Some(frames) = frames {
                moving.push((slot.tile, frames));
            }
        }

        let side = atlas.pixels.width() / 16;
        let finest = pictures
            .iter()
            .map(|(_, picture)| picture.width().max(picture.height()))
            .max()
            .unwrap_or(0);
        let mut factor = 1;
        while side * factor < finest && side * factor * 2 <= MOD_TILE_SIDE {
            factor *= 2;
        }
        if factor > 1 {
            let enlarged = image::imageops::resize(
                &atlas.pixels,
                atlas.pixels.width() * factor,
                atlas.pixels.height() * factor,
                image::imageops::FilterType::Nearest,
            );
            let animations = atlas
                .animations
                .iter()
                .map(|animation| animation.enlarged(factor))
                .collect();
            self.native_atlas = Some((
                std::mem::replace(&mut atlas.pixels, enlarged),
                std::mem::replace(&mut atlas.animations, animations),
            ));
        }

        // Square tiles, a 16th of the atlas's width.
        let (width, height) = (atlas.pixels.width() / 16, atlas.pixels.width() / 16);
        for (tile, picture) in pictures {
            let (x, y) = (u32::from(tile % 16) * width, u32::from(tile / 16) * height);
            if self.native_atlas.is_none()
                && !self.saved_tiles.iter().any(|(saved, _)| *saved == tile)
            {
                let under = image::imageops::crop_imm(&atlas.pixels, x, y, width, height);
                self.saved_tiles.push((tile, under.to_image()));
            }
            let fitted = image::imageops::resize(
                &picture,
                width,
                height,
                image::imageops::FilterType::Nearest,
            );
            image::imageops::replace(&mut atlas.pixels, &fitted, i64::from(x), i64::from(y));
        }
        // The tiles that move, at the atlas's tile size, for the renderer to step through.
        atlas.animations.retain(|animation| !animation.own);
        for (tile, frames) in moving {
            let Some(strip) = image::RgbaImage::from_raw(
                frames.side,
                frames.side * frames.count,
                frames.rgba.clone(),
            ) else {
                continue;
            };
            let fitted = image::imageops::resize(
                &strip,
                width,
                width * frames.count,
                image::imageops::FilterType::Nearest,
            );
            atlas
                .animations
                .push(crate::texture_animation::PackAnimation::of_mod(
                    u32::from(tile),
                    fitted,
                    width,
                    frames.order.clone(),
                    frames.time,
                ));
        }
    }

    /// The tiles of the sheet of items the mods have filled now.
    pub(crate) fn set_item_tiles(&mut self, tiles: Vec<mod_events::TileSlot>) {
        self.item_tiles = tiles;
    }

    /// Paints the mods' pictures into a sheet of items that has none of them, each fitted
    /// to the sheet's tiles.
    pub(crate) fn paint_items(&mut self, atlas: &mut assets::Atlas) {
        self.saved_item_tiles.clear();
        let sheet = &mut atlas.ui.layers[2];
        let (width, height) = (sheet.width() / 16, sheet.height() / 16);
        if width == 0 || height == 0 {
            return;
        }
        for slot in &self.item_tiles {
            let Some(picture) =
                image::RgbaImage::from_raw(slot.width, slot.height, slot.rgba.to_vec())
            else {
                continue;
            };
            let (x, y) = (
                u32::from(slot.tile % 16) * width,
                u32::from(slot.tile / 16) * height,
            );
            if !(self.saved_item_tiles.iter()).any(|(saved, _)| *saved == slot.tile) {
                let under = image::imageops::crop_imm(&*sheet, x, y, width, height);
                self.saved_item_tiles.push((slot.tile, under.to_image()));
            }
            let fitted = image::imageops::resize(
                &picture,
                width,
                height,
                image::imageops::FilterType::Nearest,
            );
            image::imageops::replace(sheet, &fitted, i64::from(x), i64::from(y));
        }
    }

    /// Puts back what the sheet of items held under the mods' pictures.
    pub(crate) fn unpaint_items(&mut self, atlas: &mut assets::Atlas) {
        let sheet = &mut atlas.ui.layers[2];
        let (width, height) = (sheet.width() / 16, sheet.height() / 16);
        for (tile, under) in self.saved_item_tiles.drain(..) {
            if under.dimensions() == (width, height) {
                image::imageops::replace(
                    sheet,
                    &under,
                    i64::from(u32::from(tile % 16) * width),
                    i64::from(u32::from(tile / 16) * height),
                );
            }
        }
    }

    /// Puts back what the atlas held under the mods' tiles, at the size it had.
    pub(crate) fn unpaint(&mut self, atlas: &mut assets::Atlas) {
        if let Some((pixels, animations)) = self.native_atlas.take() {
            atlas.pixels = pixels;
            atlas.animations = animations;
        }
        atlas.animations.retain(|animation| !animation.own);
        let (width, height) = (atlas.pixels.width() / 16, atlas.pixels.width() / 16);
        for (tile, under) in self.saved_tiles.drain(..) {
            image::imageops::replace(
                &mut atlas.pixels,
                &under,
                i64::from(u32::from(tile % 16) * width),
                i64::from(u32::from(tile / 16) * height),
            );
        }
    }
}

/// What the player carries and has open, as a mod reads it.
#[cfg(not(target_arch = "wasm32"))]
fn mod_inventory(inventory: &inventory::Inventory) -> mod_events::InventoryView {
    mod_events::InventoryView {
        slots: inventory.slots,
        selected: inventory.selected,
        cursor: inventory.cursor,
        window: (inventory.window.as_ref()).map(|window| mod_events::WindowView {
            kind: match (window.id, window.kind) {
                (0, _) => "player",
                (_, 0) => "chest",
                (_, 1) => "workbench",
                (_, 2) => "furnace",
                (_, 3) => "dispenser",
                _ => "other",
            },
            title: window.title.clone(),
            slots: window.slots[..window.top_slots.min(window.slots.len())].to_vec(),
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// The name mods know the open screen by; `None` while the player has control.
    fn mod_screen(&self) -> Option<&'static str> {
        use gui::Screen;
        Some(match self.gui.screen {
            Screen::Game if self.captured => return None,
            Screen::Game
                if self
                    .remote
                    .as_ref()
                    .is_some_and(|s| s.inventory.window.is_some()) =>
            {
                "inventory"
            }
            // The pointer is free without a screen: the window lost the keyboard, or an
            // overlay such as the recipe viewer has it.
            Screen::Game => "released",
            Screen::Chat => "chat",
            Screen::Pause => "pause",
            Screen::Death | Screen::Respawning => "death",
            Screen::Sleep => "sleep",
            Screen::Sign => "sign",
            Screen::Mod => "mod",
            _ => "menu",
        })
    }

    fn mod_view(&self, camera: Option<&Camera>) -> mod_events::HostView {
        let _counting = stage(Stage::View);
        let window = if self.window.is_some() {
            self.window_size
        } else {
            (0, 0)
        };
        let pose = self.camera.network_pose();
        let held = self.gui.options.movement_keys(&self.keys);
        let control = |key| self.captured && held.contains(&key);
        let (gui_scale, gui) = hud::gui_size(window);
        let singleplayer =
            self.local_server.is_some() || self.remote.as_ref().is_some_and(|s| s.is_local());
        mod_events::HostView {
            now: 0.,
            username: self.options.username.clone(),
            window,
            gui,
            gui_scale,
            cursor: (self.cursor[0] / gui_scale, self.cursor[1] / gui_scale),
            screen: self.mod_screen(),
            debug_shown: self.show_performance,
            in_world: self.remote.is_some(),
            singleplayer,
            server: self.options.server.clone().unwrap_or_default(),
            world: if singleplayer {
                self.playing_world.clone()
            } else {
                String::new()
            },
            camera: camera.map(|camera| mod_events::CameraView {
                matrix: camera.relative_matrix(window.0 as f32 / window.1.max(1) as f32),
                eye: camera.precise_position(),
            }),
            entities: self.mod_draw.entities.1.clone(),
            blocks: self
                .mod_draw
                .world
                .as_ref()
                .map(|(world, ..)| world.clone()),
            weather: self.mod_draw.weather_here.map(|(here, ..)| here),
            time: self.remote.as_ref().map(|s| s.visual_time_exact()),
            taken: Vec::new(),
            mod_keys: Vec::new(),
            player: mod_events::PlayerView {
                position: self.player.feet.to_array(),
                yaw: pose.yaw,
                pitch: pose.pitch,
                velocity: self.player.velocity.to_array(),
                on_ground: self.player.on_ground,
                health: self.remote.as_ref().map_or(0, |s| s.health),
                dimension: self.remote.as_ref().map_or(0, |s| s.dimension),
                sneaking: self.sneaking(),
                sprinting: self.player.sprinting,
                flying: self.player.flying,
                can_fly: self.player.can_fly,
            },
            // In the order of `mod_events::CONTROLS`.
            controls: [
                control(KeyCode::KeyW),
                control(KeyCode::KeyS),
                control(KeyCode::KeyA),
                control(KeyCode::KeyD),
                control(KeyCode::Space),
                self.sneak_input(),
            ],
            keys: if self.captured {
                self.keys.iter().copied().collect()
            } else {
                Vec::new()
            },
            glyph_widths: self.atlas.ui.glyph_widths,
            inventory: self
                .remote
                .as_ref()
                .map(|session| mod_inventory(&session.inventory))
                .unwrap_or_default(),
            entities_known: self.mod_draw.entities.0 == mod_events::ALL_ENTITIES,
            climate: self
                .remote
                .as_ref()
                .map(|session| session.terrain.lighting.climate.clone()),
            darkness: self
                .remote
                .as_ref()
                .map_or(0, |session| session.terrain.lighting.sky_subtracted),
            emote: self
                .local_entities
                .tracked
                .get(&0)
                .and_then(|local| local.emote.as_ref())
                .filter(|playing| !playing.stopping())
                .map(|playing| playing.clip.id.clone()),
            emotes: self.mod_draw.emotes.clone(),
            heads: if self.mods.wants_heads() {
                Arc::new(
                    self.appearances
                        .layers()
                        .map(|(name, layer)| (name.clone(), layer))
                        .collect(),
                )
            } else {
                Arc::default()
            },
            old_minimap: self.mod_draw.old_minimap.clone(),
            friend: self.mod_draw.friend.clone(),
        }
    }

    /// The emotes the client knows, for the mods, when the library is not the one last seen.
    fn refresh_mod_emotes(&mut self) {
        let same = self.emotes.clips.len() == self.mod_draw.emotes.len()
            && (self.emotes.clips.iter())
                .zip(self.mod_draw.emotes.iter())
                .all(|(clip, (id, _))| clip.id == *id);
        if !same {
            self.mod_draw.emotes = Arc::new(
                self.emotes
                    .clips
                    .iter()
                    .map(|clip| (clip.id.clone(), clip.name.clone()))
                    .collect(),
            );
        }
    }

    /// Has the frame's view as the mods would have it. The emote editor and a bed keep
    /// views of their own.
    pub(super) fn mod_camera(&mut self, view: &mut Camera, seconds: f32) {
        let (mut change, smooth, _) = self.mods.view_change();
        // Release 1.6.4's EntityRenderer.updateFovModifierHand: half the way each tick.
        let fov = match self.mod_draw.fov {
            Some(fov) if smooth => {
                change.fov + (fov - change.fov) * 0.5_f32.powf(seconds.max(0.) * 20.)
            }
            None if smooth => 1. + (change.fov - 1.) * (1. - 0.5_f32.powf(seconds.max(0.) * 20.)),
            _ => change.fov,
        };
        self.mod_draw.fov = smooth.then_some(fov);
        change.fov = fov;
        if self.emote_editor.is_some() || self.remote.as_ref().is_none_or(|s| s.sleeping.is_some())
        {
            return;
        }
        view.change(
            &change,
            self.remote.as_ref().map(|session| &session.terrain),
        );
    }

    /// The perspective a mod sets, if one does.
    pub(super) fn mod_perspective(&self) -> Option<camera::Perspective> {
        // While they draw it stays what it was: the frame is seen one way from first to last.
        if self.mods.away() {
            return self.mod_draw.perspective;
        }
        self.mods
            .view_change()
            .2
            .filter(|_| self.remote.is_some() && self.emote_editor.is_none())
    }

    /// Has the entities the mods read be as this frame draws them: once a frame, and only
    /// the kinds they ask for.
    fn refresh_mod_entities(&mut self) {
        let _counting = stage(Stage::Entities);
        let kinds = if self.remote.is_some() {
            self.mods.wanted_entities()
        } else {
            0
        };
        if kinds != 0 {
            // The list before the last is nobody's by now: its room is used again.
            let mut list = std::mem::take(&mut self.mod_draw.spare_entities);
            if Arc::get_mut(&mut list).is_none() {
                list = Arc::default();
            }
            if let Some(list) = Arc::get_mut(&mut list) {
                list.clear();
                list.extend(self.mod_entities(kinds));
            }
            let last = std::mem::replace(&mut self.mod_draw.entities, (kinds, list));
            self.mod_draw.spare_entities = last.1;
        } else if self.mod_draw.entities.0 != 0 {
            self.mod_draw.entities = Default::default();
        }
    }

    /// The other entities of these kinds, as a mod reads them.
    fn mod_entities(&self, kinds: u16) -> impl Iterator<Item = mod_events::EntityView> {
        use crate::entities::Kind;
        let now = Instant::now();
        let entities = self.remote.as_ref().map(|session| &session.entities);
        entities.into_iter().flat_map(move |entities| {
            let own = entities.own_id;
            entities
                .tracked
                .iter()
                .filter(move |(id, _)| **id != 0 && Some(**id) != own)
                .filter_map(move |(id, entity)| {
                    let (kind, name) = match &entity.kind {
                        Kind::Player(name) => ("player", name.clone()),
                        // EntityAnimal: pig, sheep, cow, chicken and wolf.
                        Kind::Mob(90..=93 | 95) => ("animal", String::new()),
                        Kind::Mob(94) => ("squid", String::new()),
                        Kind::Mob(55) => ("slime", String::new()),
                        Kind::Mob(_) => ("mob", String::new()),
                        Kind::Modded { number, .. } => {
                            ("mod", crate::content::mob_name(*number).unwrap_or_default())
                        }
                        Kind::Item { .. } => ("item", String::new()),
                        Kind::Painting { .. } => ("painting", String::new()),
                        Kind::Object { .. } => ("object", String::new()),
                    };
                    if mod_events::entity_kind(kind) & kinds == 0 {
                        return None;
                    }
                    let (feet, yaw) = entity.transform(now);
                    Some(mod_events::EntityView {
                        id: *id,
                        kind,
                        species: match entity.kind {
                            Kind::Mob(species) => species,
                            _ => 0,
                        },
                        name,
                        position: feet.to_array(),
                        yaw: yaw.to_degrees(),
                        invisible: entity.byte(0) & 0x20 != 0,
                        pose: matches!(entity.kind, Kind::Mob(_) | Kind::Modded { .. }).then(
                            || {
                                let angles = entity.model_angles(now);
                                let (limb_phase, limb_amount) = entity.limb_pose(now);
                                let (hurt, death) = entity.hurt_and_death();
                                mod_events::PoseView {
                                    body_yaw: angles.body_yaw.to_degrees(),
                                    head_turn: angles.head_turn.to_degrees(),
                                    pitch: angles.pitch.to_degrees(),
                                    limb_phase,
                                    limb_amount,
                                    hurt,
                                    death,
                                    health: entity.byte(18),
                                    flags: entity.byte(16),
                                    burning: entity.byte(0) & 1 != 0,
                                    partial: entity.partial_tick(now),
                                    shown: entity.shown,
                                }
                            },
                        ),
                    })
                })
        })
    }

    /// Keeps the blocks the mods read near the player and no older than a tick, while a
    /// mod reads them. The chunks are shared with the world, not copied.
    fn refresh_mod_world(&mut self) {
        let _counting = stage(Stage::Blocks);
        let Some(session) = self.remote.as_ref().filter(|_| self.mods.wants_world()) else {
            self.mod_draw.world = None;
            return;
        };
        let center = (
            (self.player.feet.x.floor() as i32) >> 4,
            (self.player.feet.z.floor() as i32) >> 4,
        );
        if self
            .mod_draw
            .world
            .as_ref()
            .is_some_and(|(_, filled, about)| *about == center && filled.elapsed() < MOD_WORLD_AGE)
        {
            return;
        }
        let (rain, thunder) = (
            session.visual_rain_strength(),
            session.visual_thunder_strength(),
        );
        // The view holds the chunks, so one that was written to since is another: with none
        // written to, what the mods have is still so.
        if let Some((world, filled, about)) = &mut self.mod_draw.world
            && *about == center
            && (world.rain, world.thunder) == (rain, thunder)
            && (center.0 - MOD_WORLD_REACH..=center.0 + MOD_WORLD_REACH).all(|x| {
                (center.1 - MOD_WORLD_REACH..=center.1 + MOD_WORLD_REACH).all(|z| {
                    let held =
                        |chunks: &crate::chunk_map::ChunkMap| chunks.get(&(x, z)).map(Arc::as_ptr);
                    held(&world.chunks) == held(&session.terrain.chunks)
                })
            })
        {
            *filled = Instant::now();
            return;
        }
        let mut chunks = crate::chunk_map::ChunkMap::new();
        for x in center.0 - MOD_WORLD_REACH..=center.0 + MOD_WORLD_REACH {
            for z in center.1 - MOD_WORLD_REACH..=center.1 + MOD_WORLD_REACH {
                if let Some(chunk) = session.terrain.chunks.get(&(x, z)) {
                    chunks.insert((x, z), Arc::clone(chunk));
                }
            }
        }
        let world = mod_events::WorldView {
            chunks,
            rain,
            thunder,
        };
        self.mod_draw.world = Some((Arc::new(world), Instant::now(), center));
    }

    /// The mods' atlas tiles and block models, when they have changed: the atlas is
    /// painted again, the mesher told, and the terrain drawn again.
    pub(super) fn sync_mod_terrain(&mut self) {
        let _counting = stage(Stage::Looks);
        let tiles = self.mods.take_tiles();
        let models = self.mods.take_models();
        let lights = self.mods.take_light_colors();
        let looks = self.mods.take_looks();
        // The blocks, items, recipes and dimensions the mods add, before anything is
        // drawn or dug by them.
        let content = self.mods.take_content();
        let added = content.is_some();
        if let Some(content) = content {
            crate::content::install(content);
        }
        if let Some(tiles) = self.mods.take_item_tiles() {
            self.mod_draw.unpaint_items(&mut self.atlas);
            self.mod_draw.set_item_tiles(tiles);
            self.mod_draw.paint_items(&mut self.atlas);
            if let Some(renderer) = &mut self.renderer {
                renderer.reload_assets(&self.atlas);
            }
        }
        crate::lighting::set_shading(self.mods.shading());
        let mut remesh = tiles.is_some() || models.is_some() || lights.is_some() || added;
        if let Some(looked) = looks {
            remesh |= mesh::set_looks(looked.looks);
            self.set_glows(looked.glows);
        }
        self.update_glow();
        if !remesh {
            return;
        }
        if let Some(lights) = lights {
            mesh::set_light_colors((!lights.is_empty()).then(|| {
                mesh::LightColors::new(
                    lights
                        .into_iter()
                        .map(|(block, color)| (block, crate::biome::rgb(color))),
                )
            }));
        }
        if let Some(models) = models {
            mesh::set_block_models((!models.is_empty()).then(|| mesh::BlockModels::new(models)));
        }
        if let Some(tiles) = tiles {
            self.mod_draw.unpaint(&mut self.atlas);
            self.mod_draw.set_tiles(tiles);
            let pack = PathBuf::from(&self.gui.options.texture_pack);
            let pack = (!self.gui.options.texture_pack.is_empty()).then_some(pack.as_path());
            self.mod_draw.paint(&mut self.atlas, pack);
            if let Some(renderer) = &mut self.renderer {
                renderer.reload_assets(&self.atlas);
            }
            self.mod_atlas_changed();
            // Set before the remesh below, which sorts faces by these tiles.
            mesh::set_opaque_tiles(self.atlas.opaque_tiles());
        }
        if let Some(session) = &mut self.remote {
            for key in session.terrain.chunks.keys().copied() {
                if let Some(stream) = &mut self.chunk_stream {
                    stream.invalidate(&session.terrain, key);
                } else {
                    session.dirty.insert(key);
                }
            }
        }
        if let (Some(terrain), Some(renderer)) = (&self.offline, &mut self.renderer) {
            for key in terrain.chunks.keys().copied() {
                renderer.rebuild_column(terrain, key);
            }
        }
    }

    /// Starts the coloured light over with these colours, or ends it when there are none.
    fn set_glows(&mut self, glows: Vec<((u8, Option<u8>), [f32; 3])>) {
        self.mod_draw.glow_look = None;
        if glows.is_empty() {
            self.mod_draw.glow = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.set_glow(None, &self.atlas);
            }
            return;
        }
        let mut blocks: Vec<u8> = glows.iter().map(|((id, _), _)| *id).collect();
        blocks.dedup();
        let lamps = crate::glow::Lamps::new(glows);
        self.mod_draw.glow_look = Some(crate::renderer::GlowLook {
            // Most light out there is a torch's.
            lamp: lamps.color(block::TORCH, 5),
            lamps: blocks,
            halo: None,
        });
        match &mut self.mod_draw.glow {
            Some(worker) => worker.restart(lamps),
            None => match crate::glow::Worker::new(lamps) {
                Ok(worker) => self.mod_draw.glow = Some(worker),
                Err(error) => eprintln!("Light stays without colour: {error}"),
            },
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_glow();
        }
        self.feed_glow();
    }

    /// Tells the light of every chunk there is.
    fn feed_glow(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.take_glow_cleared();
        }
        let terrain =
            (self.remote.as_ref().map(|session| &session.terrain)).or(self.offline.as_ref());
        if let (Some(worker), Some(terrain)) = (&self.mod_draw.glow, terrain) {
            for (&key, chunk) in &terrain.chunks {
                worker.chunk(key, Some(Arc::clone(chunk)));
            }
        }
    }

    /// Takes what light has been worked out, and has the light nearest the eye done first.
    fn update_glow(&mut self) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let Some(look) = &mut self.mod_draw.glow_look else {
            return;
        };
        look.halo = self.mods.halo();
        renderer.set_glow(Some(look.clone()), &self.atlas);
        // The world was left: its light goes with it.
        if renderer.take_glow_cleared() {
            if let Some(worker) = &mut self.mod_draw.glow {
                worker.forget();
            }
            self.feed_glow();
        }
        let (Some(worker), Some(renderer)) = (&mut self.mod_draw.glow, &mut self.renderer) else {
            return;
        };
        let eye = self.camera.position.floor().as_ivec3();
        worker.centre((eye.x >> 4, eye.z >> 4));
        if let Some(section) = renderer.glow_wanted() {
            worker.redo(section);
        }
        let terrain =
            (self.remote.as_ref().map(|session| &session.terrain)).or(self.offline.as_ref());
        let mut sections = 0;
        while sections < GLOW_SECTIONS
            && let Some(done) = worker.next_done()
        {
            for (key, brick) in done.sections {
                // Of a chunk that went meanwhile: nothing is to be kept for it.
                if terrain.is_some_and(|terrain| terrain.chunks.contains_key(&key.0)) {
                    renderer.set_glow_section(key, brick.as_ref());
                    sections += usize::from(brick.is_some());
                }
            }
        }
    }

    /// Whether a mod's weather stands in for the game's: its own rain and storm are then
    /// not drawn.
    pub(super) fn mod_weather_on(&self) -> bool {
        self.mod_draw.weather.is_some()
    }

    /// Where a mod's weather rains, column by column, if one is set: the game splashes
    /// only there.
    pub(super) fn mod_rain(&self) -> Option<impl Fn(i32, i32) -> bool + use<>> {
        let field = self.mod_draw.weather_field.clone()?;
        Some(move |x, z| field.raining_over(x, z))
    }

    /// Has rain heard from as far as a mod's weather draws it, and from no further.
    pub(super) fn look_for_rain(&mut self) {
        let eye = self.camera.precise_position();
        let field = self.mod_draw.weather_field.as_ref();
        let falls = field.zip(self.remote.as_ref()).map(|(field, session)| {
            let height = eye.y.floor() as i32;
            move |x, z| field.rain_seen(&session.terrain, x, z, height)
        });
        let reach = crate::modding::mod_weather::WeatherField::rain_reach(self.gui.options.fancy);
        self.effects.look_for_rain(eye, f64::from(reach), falls);
    }

    /// The weather a mod has put in the game's place, for the frame drawn from `camera`:
    /// its clouds as their builder has them, its rain where it falls, and the sky and the
    /// fog dimmed under it.
    fn update_mod_weather(&mut self, camera: &Camera) {
        let _counting = stage(Stage::Looks);
        use crate::modding::mod_weather::{CloudVolume, WeatherField, precipitation};
        // A change that leaves the clouds what they were (the sunset's colour switched on
        // or off, say) keeps them as they are built.
        let changed =
            self.mods
                .take_weather()
                .filter(|spec| match (&mut self.mod_draw.weather, spec) {
                    (Some(volume), Some(spec)) if volume.spec().same_clouds(spec) => {
                        volume.restyle(spec.clone());
                        false
                    }
                    _ => true,
                });
        if let Some(spec) = changed {
            self.mod_draw.weather = spec.map(CloudVolume::new);
            self.mod_draw.weather_here = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.set_cloud_volume(
                    self.mod_draw
                        .weather
                        .as_ref()
                        .map(|volume| volume.spec().cloud_tile),
                );
                renderer.set_mod_weather(None);
            }
        }
        let (Some(volume), Some(session)) = (&mut self.mod_draw.weather, &self.remote) else {
            self.mod_draw.weather_here = None;
            self.mod_draw.weather_field = None;
            return;
        };
        let eye = camera.precise_position();
        let time = session.visual_time_exact();
        // The world's own rain brings a front over everything: the mod's weather shows
        // when the game's says it rains, and where is the clouds' doing.
        // How strong a front, and so how much of the sky it closes, is the mod's to say.
        let storm = volume.spec().front_of(session.visual_rain_strength());
        // The clouds' floor: the mod's, or else the player's own Cloud Height setting.
        let height = volume
            .spec()
            .cloud_height
            .unwrap_or(i32::from(self.gui.options.cloud_height));
        let changes = volume.update(eye, time, storm, height);
        let field = WeatherField {
            spec: volume.spec().clone(),
            time,
            storm,
            height,
        };
        self.mod_draw.weather_field = Some(field.clone());
        let terrain = &session.terrain;
        // What a mod reads of it, and the fog: twenty times a second is often enough.
        if self
            .mod_draw
            .weather_here
            .is_none_or(|(_, checked, _)| checked.elapsed() >= MOD_WORLD_AGE)
        {
            let block = eye.floor().as_ivec3();
            let here = mod_events::WeatherHere {
                rain: field.rain_density(terrain, eye, false),
                roof: field
                    .rain_height(terrain, block.x, block.z)
                    .is_some_and(|height| eye.y < f64::from(height)),
                cloud: field.in_cloud(terrain, eye),
            };
            let dim = field.rain_density(terrain, eye, true);
            self.mod_draw.weather_here = Some((here, Instant::now(), dim));
        }
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        renderer.update_cloud_volume(changes);
        let (dim, cloud) = self
            .mod_draw
            .weather_here
            .map_or((0., 0.), |(here, _, dim)| (dim, here.cloud));
        renderer.set_mod_weather(Some(crate::renderer::ModWeather {
            rain: precipitation(
                &field,
                terrain,
                eye,
                self.gui.options.fancy,
                &mut self.mod_draw.rain_columns,
            ),
            dim,
            cloud,
            fog: field.spec.rain_fog,
            darkness: field.spec.rain_darkness,
            glow: field.spec.sunset_glow,
        }));
    }

    /// How dark a mod's sky makes the land under it, as Beta counts the sky's darkening:
    /// from 0 to 11.
    pub(super) fn mod_sky_darkness(&self) -> u8 {
        (self.mod_draw.sky_darkness.clamp(0., 1.) * 11.) as u8
    }

    /// The sky a mod draws: the stars and lines it fixed, when they change, and what it
    /// has in the sky for this frame.
    fn update_mod_sky(&mut self) {
        let _counting = stage(Stage::Looks);
        let fixed = self.mods.take_sky();
        let frame = self.mods.sky_frame();
        self.mod_draw.sky_darkness = frame.as_ref().map_or(0., |frame| frame.darkness);
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        if let Some(sky) = fixed {
            let mesh = sky.as_ref().map(|sky| sky.mesh()).unwrap_or_default();
            renderer.set_mod_stars(&mesh, sky.is_some_and(|sky| sky.stars.is_some()));
        }
        renderer.set_mod_sky(frame.map(|frame| frame.for_renderer()));
        renderer.set_mod_fog(self.mods.fog());
    }

    /// The mods' tiles painted into a texture pack's atlas as it is loaded.
    pub(super) fn paint_mod_tiles(
        &mut self,
        atlas: &mut assets::Atlas,
        pack: Option<&std::path::Path>,
    ) {
        self.mod_draw.paint(atlas, pack);
        self.mod_draw.paint_items(atlas);
    }

    /// The atlas has other pictures: the mods' maps, whose blocks have their tiles' colours,
    /// are drawn in the old ones.
    pub(super) fn mod_atlas_changed(&mut self) {
        self.mod_draw.tile_colors = None;
        self.mods.colours_changed();
    }

    /// Before the player's tick: the mods' timers, the session's events and the ticks owed.
    pub(super) fn update_mods(&mut self, paused: bool) {
        let _counting = stage(Stage::Host);
        let chat = self
            .remote
            .as_mut()
            .map(|session| std::mem::take(&mut session.mod_chat))
            .unwrap_or_default();
        // With no mods installed the game does nothing more for them, and what the world
        // would tell them is let go.
        if let Some(session) = &mut self.remote {
            session.set_local_mod_ticks(!self.mods.idle() && self.mods.wants_world_ticks());
            if self.mods.idle() {
                session.take_local_mod_events();
            }
        }
        if self.mods.idle() {
            self.ambient.watch_blocks(None);
            self.mod_draw.world = None;
            return;
        }
        if self.remote.is_none() {
            // The world is gone, and the maps being drawn of it with it.
            for texture in self.mod_draw.maps.cancel() {
                self.mods.map_drawn(texture, None);
            }
        }
        self.sync_mod_screen();
        self.refresh_mod_world();
        self.refresh_mod_emotes();
        // What happened to the mods' blocks and items in a singleplayer world.
        if let Some(session) = &mut self.remote {
            self.mods.world_events(session.take_local_mod_events());
        }
        let due = (self.mods).due(self.remote.is_some(), paused, !chat.is_empty());
        // The world's tick may be under way, cut into parts for some frames to share. A turn
        // would have what is left of it done at once: it waits a little for it to end.
        let waits = due
            && chat.is_empty()
            && self.remote.as_ref().is_some_and(|s| s.local_mid_tick())
            && (self.mod_draw.turn_due.get_or_insert_with(Instant::now)).elapsed() < TURN_WAIT;
        if due && !waits {
            self.mod_draw.turn_due = None;
            // The frames since had nothing for the mods to do, and left the entities as they were.
            if self.mods.view_old() {
                self.refresh_mod_entities();
            }
            let view = self.mod_view(None);
            let taken = taken_keys(&self.gui.options);
            // A singleplayer world is lent to them for their turn: what they ask of it is done at
            // once (`mod_live`).
            let mods = &mut self.mods;
            let lending = stage(Stage::Lend);
            let lent = self.remote.as_mut().and_then(|session| {
                session.with_local(|world, inventory| {
                    let _counting = stage(Stage::Host);
                    let mut live = crate::local_world::Live::new(world, inventory);
                    let _lent = crate::modding::mod_live::lend(&mut live);
                    mods.update(view.clone(), paused, chat.clone(), &taken);
                })
            });
            drop(lending);
            if lent.is_none() {
                self.mods.update(view, paused, chat, &taken);
            }
        }
        // And what they ask of it in return.
        let orders = self.mods.take_world_orders();
        if let Some(session) = &mut self.remote {
            let _counting = stage(Stage::Lend);
            session.order_local(orders);
        }
        // The display ticks Beta gave the blocks the mods listen for since the last turn.
        let hits = self.ambient.take_display_hits();
        if self.remote.is_some() && !paused && !hits.is_empty() {
            self.freshen_mods();
            self.mods.display_ticks(&hits);
        }
        self.ambient.watch_blocks(self.mods.watched_blocks());
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// The mods' new textures to the renderer, and those they are done with taken from it.
    fn hand_mod_textures(&mut self) {
        let (uploads, dropped) = self.mods.take_textures();
        if let Some(renderer) = &mut self.renderer {
            for upload in uploads {
                renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
            }
            for id in dropped {
                renderer.drop_mod_texture(id);
            }
        }
    }

    /// The maps that have been drawn since the last frame. Their textures are there: a map
    /// starts out clear.
    fn take_mod_maps(&mut self) {
        let _counting = stage(Stage::Maps);
        for picture in self.mod_draw.maps.finished() {
            let drawn = !picture.rgba.is_empty();
            // A mod that stopped meanwhile has no use for the picture.
            if self
                .mods
                .map_drawn(picture.texture, drawn.then_some(picture.center))
                && drawn
                && let Some(renderer) = &mut self.renderer
            {
                renderer.upload_mod_texture(
                    picture.texture,
                    picture.side,
                    picture.side,
                    &picture.rgba,
                );
            }
        }
    }

    /// What decides whether what the mods drew last still stands.
    fn mod_look(&self, camera: &Camera) -> mod_host::HudLook {
        let window = if self.window.is_some() {
            self.window_size
        } else {
            (0, 0)
        };
        let (gui_scale, gui) = hud::gui_size(window);
        mod_host::HudLook {
            camera: Some(mod_events::CameraView {
                matrix: camera.relative_matrix(window.0 as f32 / window.1.max(1) as f32),
                eye: camera.precise_position(),
            }),
            gui,
            gui_scale,
            window,
            screen: self.mod_screen(),
            debug_shown: self.show_performance,
            dimension: self.remote.as_ref().map_or(0, |s| s.dimension),
            in_world: self.remote.is_some(),
        }
    }

    pub(super) fn mods_draw_heads(&self) -> bool {
        self.mods.wants_heads()
    }

    /// Before a script is run between a turn or a frame and the next, for a key or a click: it
    /// reads the game as it is now, where the last frames had nothing for the mods to do.
    fn freshen_mods(&mut self) {
        if self.mods.view_old() {
            self.refresh_mod_entities();
            let view = self.mod_view(None);
            self.mods.show(view);
        }
    }

    /// A frame begins: the mods' `frame` event, their HUD layers where the game's HUD shows,
    /// and the open screen are drawn, beside what the game does until `mods_frame`. `camera` is
    /// the one the frame is drawn from.
    pub(super) fn begin_mods_frame(&mut self, camera: &Camera, seconds: f64) {
        let _counting = stage(Stage::Host);
        // A map's new picture and where its middle is must be of the same frame: they are taken
        // before the mods draw, not between that and the frame.
        self.hand_mod_textures();
        self.take_mod_maps();
        if !self.mods.idle() {
            self.sync_mod_screen();
            let hud = self.hud_visible
                && self.remote.is_some()
                && self.gui.shows_world()
                && self.emote_editor.is_none();
            let look = self.mod_look(camera);
            if self.mods.draws_frame(&look, hud) {
                self.refresh_mod_entities();
                let view = self.mod_view(Some(camera));
                self.mod_draw.perspective = self.mod_perspective();
                self.mods.draw(view, seconds, hud);
            } else {
                self.mods.pass_by(look);
            }
        }
    }

    /// The mods' drawing is there: what they asked for meanwhile is done, and their drawing
    /// and textures go to the renderer.
    pub(super) fn mods_frame(&mut self, camera: &Camera) {
        // Of the drawing that is still to be done, what the mods have no part in goes first.
        if let Some(renderer) = &mut self.renderer {
            renderer.look_ahead(camera);
        }
        let _counting = stage(Stage::Host);
        if !self.mods.idle() {
            self.apply_mods();
            self.sync_mod_screen();
        }
        // A mod that stopped leaves tiles and models to take back and textures to forget,
        // even if it was the last one.
        self.sync_mod_terrain();
        self.update_mod_weather(camera);
        self.update_mod_sky();
        // The game's pictures that mods' models may wear, from the texture pack in use.
        let worn = (self.mods.game_pictures_pack())
            .and_then(|pack| pack.strip_prefix(&*self.atlas.source))
            .and_then(|pack| pack.strip_prefix('|'));
        if worn != Some(self.gui.options.texture_pack.as_str()) {
            let pack = format!("{}|{}", self.atlas.source, self.gui.options.texture_pack);
            let pictures = assets::SKIN_FILES
                .iter()
                .zip(&self.atlas.skins)
                .map(|(path, picture)| ((*path).to_owned(), picture.clone()))
                .collect();
            self.mods
                .set_game_pictures(&pack, std::sync::Arc::new(pictures));
        }
        let _counting = stage(Stage::Upload);
        self.hand_mod_textures();
        self.mods.finish_drawing();
        if let Some(session) = &self.remote
            && self.ambient.has_pictures()
        {
            let mut particles = mod_world::WorldList::default();
            particles.begin(Some(mod_events::CameraView {
                matrix: camera
                    .relative_matrix(self.window_size.0 as f32 / self.window_size.1.max(1) as f32),
                eye: camera.precise_position(),
            }));
            self.ambient.draw_pictures(&session.terrain, &mut particles);
            self.mods.drawn().scene.append(&particles);
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.replace_mod_world(&self.mods.drawn().scene);
        }
    }

    /// Hands the renderer what the mods drew this frame. `split` is how much of the UI's
    /// mesh, in indices, their HUD layers are drawn over: the game's HUD and chat.
    pub(super) fn draw_mods(&mut self, split: u32) {
        let _counting = stage(Stage::Upload);
        if let Some(renderer) = &mut self.renderer {
            renderer.replace_mod_draw(self.mods.drawn(), split);
        }
    }

    /// Keeps the game's screen and the mods' in step: a screen a mod opened is shown, one
    /// it closed gives way to the game, and one the game replaced is closed for the mod.
    fn sync_mod_screen(&mut self) {
        let wanted = self.mods.screen_open();
        let showing = self.gui.screen == gui::Screen::Mod;
        if self.mod_draw.shown && !showing {
            // The game put another screen in its place, or left the world.
            self.mod_draw.shown = false;
            if wanted {
                self.mods.close_screen("game");
                self.apply_mods();
            }
            return;
        }
        if wanted && !showing {
            if self.gui.screen == gui::Screen::Game && self.remote.is_some() {
                self.gui.screen = gui::Screen::Mod;
                self.mod_draw.shown = true;
                self.capture(false);
            } else {
                self.mods.close_screen("game");
                self.apply_mods();
            }
        } else if !wanted && showing {
            self.gui.screen = gui::Screen::Game;
            self.mod_draw.shown = false;
            self.capture(true);
        }
    }

    /// The pointer, in the GUI units a mod's screen is told of it in.
    fn mod_pointer(&self) -> (f32, f32) {
        let size = if self.window.is_some() {
            self.window_size
        } else {
            (0, 0)
        };
        let scale = hud::gui_size(size).0;
        (self.cursor[0] / scale, self.cursor[1] / scale)
    }

    /// A mouse button over a mod's screen: 0 the left, 1 the right, 2 the middle.
    pub(super) fn mod_screen_button(&mut self, button: u8, pressed: bool) {
        let pointer = if pressed {
            mod_api::Pointer::Pressed(button)
        } else {
            mod_api::Pointer::Released(button)
        };
        self.freshen_mods();
        let at = self.mod_pointer();
        self.mods.screen_pointer(pointer, at);
        self.apply_mods();
        self.sync_mod_screen();
    }

    pub(super) fn mod_screen_wheel(&mut self, notches: f32) {
        self.freshen_mods();
        let at = self.mod_pointer();
        self.mods
            .screen_pointer(mod_api::Pointer::Scrolled(notches), at);
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// A key pressed or repeating while a mod's screen is open.
    pub(super) fn mod_screen_key(&mut self, key: KeyCode, text: Option<&str>) {
        let shift =
            self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        self.freshen_mods();
        self.mods.screen_key(key, text, shift);
        self.apply_mods();
        self.sync_mod_screen();
    }

    /// A key pressed while the player has control: the mods bound to it hear of it.
    pub(super) fn mods_key(&mut self, key: KeyCode) {
        self.freshen_mods();
        if self.mods.key_pressed(key) {
            self.apply_mods();
        }
    }

    /// What a mod holds the sneak control at, if one does.
    pub(super) fn mod_sneak(&self) -> Option<bool> {
        self.mods.sneak_override()
    }

    /// What the mods make of the player's movement, and whether they have them sprint.
    pub(super) fn mod_movement(&self) -> player::Movement {
        self.mods.movement()
    }

    pub(super) fn mod_sprint(&self) -> bool {
        self.mods.sprint_held()
    }

    /// Creative flight a mod started (true) or ended, since this was last asked.
    pub(super) fn take_mod_flight(&mut self) -> Option<bool> {
        self.mods.take_flight()
    }

    /// The mods' keys as they are now, for the Controls screen's page of them.
    pub(super) fn sync_mod_keys(&mut self) {
        self.gui.mod_keys = self
            .mods
            .rows()
            .into_iter()
            .flat_map(|row| {
                let (owner, name) = (row.id, row.name);
                row.bindings
                    .into_iter()
                    .map(move |(id, label, key)| menus::ModKey {
                        label,
                        from: name.clone(),
                        owner: owner.clone(),
                        id,
                        key: key_names::name(key).to_owned(),
                    })
            })
            .collect();
    }

    /// Gives a key on that page another, or none. What keeps it from having it is said.
    pub(super) fn rebind_mod_key(&mut self, index: usize, key: Option<KeyCode>) {
        self.gui.settings_error.clear();
        let Some(chosen) = self.gui.mod_keys.get(index).cloned() else {
            return;
        };
        if let Err(problem) = self.mods.rebind(&chosen.owner, &chosen.id, key) {
            self.gui.settings_error = problem;
        }
        self.sync_mod_keys();
    }

    /// The title screen's Mods button: the folder is read again, so the list is as it is now.
    pub(super) fn open_mods_screen(&mut self) {
        self.mods.rescan();
        self.gui.list = Default::default();
        // Nothing is ticked when the screen opens.
        self.gui.mods.clear();
        self.gui.mods_notice = if self.mods.active() {
            String::new()
        } else {
            "Mods are off in this run.".into()
        };
        self.sync_mods_screen();
        self.gui.screen = gui::Screen::Mods;
        self.last_pack_scan = Instant::now();
    }

    /// While the Mods screen is open: mods added to the folder or taken from it, and what
    /// has become of the ones running.
    pub(super) fn refresh_mods_screen(&mut self) {
        self.mods.rescan();
        self.sync_mods_screen();
    }

    /// The Mods screen's rows from the host's, with the same mods still ticked.
    fn sync_mods_screen(&mut self) {
        let ticked: Vec<String> = self
            .gui
            .mods
            .iter()
            .filter(|row| row.checked)
            .map(|row| row.id.clone())
            .collect();
        self.gui.mods = self
            .mods
            .rows()
            .into_iter()
            .map(|row| {
                let from = match row.source {
                    mod_host::Source::Local => row.id.clone(),
                    mod_host::Source::Dev => format!("{} (--mod-dev)", row.id),
                    mod_host::Source::Session => format!("{} (from this world)", row.id),
                };
                let (detail, usable, failed) = match &row.status {
                    mod_host::Status::Enabled | mod_host::Status::Disabled => {
                        let detail = row.held.map_or(from, |why| format!("Locked: {why}"));
                        (detail, true, false)
                    }
                    mod_host::Status::Faulted(reason) => (format!("Stopped: {reason}"), true, true),
                    mod_host::Status::Rejected(reason) => {
                        (format!("Not loaded: {reason}"), false, true)
                    }
                };
                let usable = usable && row.held.is_none();
                menus::ModRow {
                    on: row.status == mod_host::Status::Enabled,
                    usable,
                    failed,
                    checked: usable && ticked.contains(&row.id),
                    detail,
                    id: row.id,
                    name: row.name,
                    version: row.version,
                    description: row.description,
                }
            })
            .collect();
    }

    /// The Mods screen's Enable or Disable: every ticked mod that is not already so is
    /// switched, and the choices kept. The boxes stay ticked, to switch them back.
    pub(super) fn switch_checked_mods(&mut self, enable: bool) {
        let ids: Vec<String> = self
            .gui
            .mods
            .iter()
            .filter(|row| row.usable && row.checked && row.on != enable)
            .map(|row| row.id.clone())
            .collect();
        let mut problems = Vec::new();
        for id in ids {
            if let Err(problem) = self.mods.set_enabled(&id, enable) {
                problems.push(problem);
            }
        }
        self.gui.mods_notice = problems.join(" ");
        self.sync_mods_screen();
    }

    /// The folder players' mods go in, whether or not this run has mods.
    fn local_mods_folder(&self) -> std::path::PathBuf {
        if self.mods.active() {
            self.mods.folder()
        } else {
            settings::root().join("mods").join("local")
        }
    }

    /// The Mods screen's Get Mods...: the list as it was last read, read again if it is not
    /// there yet.
    pub(super) fn open_catalog(&mut self) {
        self.gui.list = Default::default();
        self.gui.catalog_selected = None;
        self.gui.screen = gui::Screen::ModCatalog;
        if self.catalog.list.is_none() && self.catalog.fetching.is_none() {
            self.fetch_catalog();
        } else {
            self.sync_catalog_rows();
        }
    }

    /// Reads the repository's list of mods again, on a thread of its own.
    pub(super) fn fetch_catalog(&mut self) {
        if self.catalog.fetching.is_some() || self.catalog.installing.is_some() {
            return;
        }
        if settings::offline() {
            self.gui.catalog_notice = ("Offline mode is on: mods are not downloaded".into(), true);
            return;
        }
        self.gui.catalog_notice = ("Reading the list of mods...".into(), false);
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let _ = tx.send(mod_catalog::fetch());
            let _ = wake.send_event(());
        });
        self.catalog.fetching = Some(rx);
        self.gui.catalog_busy = true;
    }

    /// The chosen mod of the list, downloaded on a thread of its own and checked there; it goes
    /// into the mods folder once it has come (`poll_catalog`).
    pub(super) fn install_from_catalog(&mut self) {
        if self.catalog.fetching.is_some() || self.catalog.installing.is_some() {
            return;
        }
        let Some(list) = &self.catalog.list else {
            return;
        };
        let Some(entry) = self
            .gui
            .catalog_selected
            .and_then(|row| list.entries.get(row))
            .cloned()
        else {
            return;
        };
        if self
            .gui
            .catalog
            .get(self.gui.catalog_selected.unwrap_or(usize::MAX))
            .is_some_and(|row| row.state == menus::CatalogState::Unusable)
        {
            return;
        }
        if settings::offline() {
            self.gui.catalog_notice = ("Offline mode is on: mods are not downloaded".into(), true);
            return;
        }
        let staging = mod_catalog::staging_root(&self.local_mods_folder());
        let commit = list.commit.clone();
        self.gui.catalog_notice = (format!("Downloading {}...", entry.name), false);
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = std::fs::create_dir_all(&staging)
                .map_err(anyhow::Error::from)
                .and_then(|()| mod_catalog::download(&commit, &entry, &staging));
            let _ = tx.send((entry, result));
            let _ = wake.send_event(());
        });
        self.catalog.installing = Some(rx);
        self.gui.catalog_busy = true;
    }

    /// Each frame: a list that has come is shown, and a mod that has come goes into the mods
    /// folder, in place of the copy installed before, and is loaded.
    pub(super) fn poll_catalog(&mut self) {
        if let Some(result) = self
            .catalog
            .fetching
            .as_ref()
            .and_then(|job| job.try_recv().ok())
        {
            self.catalog.fetching = None;
            match result {
                Ok(list) => {
                    self.gui.catalog_notice = (String::new(), false);
                    // The same mod stays chosen in the new list.
                    let chosen = self.chosen_catalog_folder();
                    self.gui.catalog_selected = chosen.and_then(|folder| {
                        list.entries.iter().position(|entry| entry.folder == folder)
                    });
                    self.catalog.list = Some(list);
                }
                Err(error) => {
                    eprintln!("Reading the mods' list failed: {error:#}");
                    self.gui.catalog_notice = (format!("Could not read the list: {error}"), true);
                }
            }
            self.sync_catalog_rows();
        }
        if let Some((entry, result)) = self
            .catalog
            .installing
            .as_ref()
            .and_then(|job| job.try_recv().ok())
        {
            self.catalog.installing = None;
            let installed = result.and_then(|staged| self.put_in_mods_folder(&entry, &staged));
            self.gui.catalog_notice = match installed {
                Ok(()) => (format!("Installed {} {}", entry.name, entry.version), false),
                Err(error) => {
                    eprintln!("Installing {} failed: {error:#}", entry.folder);
                    (format!("Could not install {}: {error}", entry.name), true)
                }
            };
            self.sync_catalog_rows();
        }
        self.gui.catalog_busy =
            self.catalog.fetching.is_some() || self.catalog.installing.is_some();
    }

    fn chosen_catalog_folder(&self) -> Option<String> {
        let list = self.catalog.list.as_ref()?;
        let entry = list.entries.get(self.gui.catalog_selected?)?;
        Some(entry.folder.clone())
    }

    /// A downloaded mod into the mods folder: the copy of it already there (by its id, under
    /// whatever name) is replaced, and the host loads the new one.
    fn put_in_mods_folder(
        &mut self,
        entry: &mod_catalog::Entry,
        staged: &std::path::Path,
    ) -> Result<()> {
        let local = self.local_mods_folder();
        let installed = self.mods.rows().into_iter().find(|row| row.id == entry.id);
        if installed
            .as_ref()
            .is_some_and(|row| row.source == mod_host::Source::Dev)
        {
            anyhow::bail!("it is loaded from the --mod-dev folder in this run");
        }
        let replacing = installed.map(|row| row.path);
        let staging = mod_catalog::staging_root(&local);
        let mods = &mut self.mods;
        mod_catalog::swap_in(
            staged,
            &local,
            &entry.folder,
            replacing.as_deref(),
            &staging,
            || {
                mods.rescan();
            },
        )?;
        Ok(())
    }

    /// The Get Mods screen's rows from the list, each with what is installed of it.
    fn sync_catalog_rows(&mut self) {
        use menus::CatalogState;
        let Some(list) = &self.catalog.list else {
            self.gui.catalog.clear();
            return;
        };
        let installed = self.mods.rows();
        self.gui.catalog = list
            .entries
            .iter()
            .map(|entry| {
                let have = installed.iter().find(|row| row.id == entry.id);
                let (state, detail) = match (&entry.problem, have) {
                    (Some(problem), _) => (CatalogState::Unusable, problem.clone()),
                    (None, Some(row)) if row.source == mod_host::Source::Dev => (
                        CatalogState::Unusable,
                        "Loaded from the --mod-dev folder in this run".into(),
                    ),
                    (None, Some(row)) => {
                        let theirs = mod_pack::Version::parse(&row.version).ok();
                        if theirs.is_some_and(|v| entry.parsed_version().is_some_and(|e| v < e)) {
                            (CatalogState::Update, format!("Installed: {}", row.version))
                        } else {
                            (
                                CatalogState::Installed,
                                format!("Installed: {}", row.version),
                            )
                        }
                    }
                    (None, None) => (CatalogState::New, entry.id.clone()),
                };
                menus::CatalogRow {
                    name: entry.name.clone(),
                    version: entry.version.clone(),
                    description: entry.description.clone(),
                    detail,
                    state,
                }
            })
            .collect();
        if self
            .gui
            .catalog_selected
            .is_some_and(|row| row >= self.gui.catalog.len())
        {
            self.gui.catalog_selected = None;
        }
    }

    /// Shows the folder mods are put in, making it first if it is not there.
    pub(super) fn open_mods_folder(&mut self) -> Result<()> {
        let path = if self.mods.active() {
            self.mods.folder()
        } else {
            settings::root().join("mods").join("local")
        };
        std::fs::create_dir_all(&path)?;
        super::menu::open_folder(&path)
    }

    /// `/mods ...` typed in chat: answered here, and true so that it is sent nowhere.
    pub(super) fn mods_command(&mut self, line: &str) -> bool {
        self.freshen_mods();
        let Some(lines) = self.mods.command(line) else {
            return false;
        };
        self.show_mod_lines(lines);
        self.apply_mods();
        true
    }

    fn show_mod_lines(&mut self, lines: Vec<String>) {
        let Some(session) = &mut self.remote else {
            return;
        };
        for line in lines {
            session.chat.push_back((line, Instant::now()));
        }
        while session.chat.len() > 100 {
            session.chat.pop_front();
        }
    }

    /// The one place the mods' requests reach the game: lines for the player's chat, and
    /// lines to send as the player.
    fn apply_mods(&mut self) {
        for request in self.mods.take_map_requests() {
            let tiles = request.pack.then(|| {
                self.mod_draw
                    .tile_colors
                    .get_or_insert_with(|| {
                        Arc::new(mod_map::TileColors::from_atlas(&self.atlas.pixels))
                    })
                    .clone()
            });
            match &self.remote {
                Some(session) => {
                    let _counting = stage(Stage::Maps);
                    self.mod_draw
                        .maps
                        .start(&session.terrain, session.seed, tiles, request)
                }
                None => {
                    self.mods.map_drawn(request.texture, None);
                }
            }
        }
        for command in self.mods.take_loop_commands() {
            match command {
                mod_events::LoopCommand::Start { id, clip } => {
                    if self.mods.loop_is_rain(id) {
                        self.effects.loop_rains(id);
                    }
                    self.effects.loop_start(id, clip);
                }
                mod_events::LoopCommand::Set { id, volume, pitch } => {
                    self.effects.loop_set(id, volume, pitch);
                }
                mod_events::LoopCommand::Stop { id } => self.effects.loop_stop(id),
            }
        }
        // Particles and sounds are for the world the player is in, and are not kept for
        // the next one.
        let particles = self.mods.take_particles();
        for picture in self.mods.take_pictures() {
            if self.remote.is_some() && self.gui.options.particles != 2 {
                self.ambient.spawn_picture(picture);
            }
        }
        let sounds = self.mods.take_sounds();
        if self.remote.is_some() {
            if self.gui.options.particles != 2 {
                for particle in particles {
                    self.ambient.spawn_mod(particle);
                }
            }
            let listener = self.camera.precise_position();
            for sound in sounds {
                let position = sound.position.map_or(listener, glam::DVec3::from_array);
                self.effects
                    .sound(&sound.name, sound.volume, sound.pitch, position, listener);
            }
        }
        for request in self.mods.take_clips() {
            if self.remote.is_some() {
                let listener = self.camera.precise_position();
                self.effects.play_clip(
                    &request.name,
                    &request.clip,
                    (request.volume, request.pitch),
                    (request.position).map_or(listener, glam::DVec3::from_array),
                    listener,
                );
            }
        }
        for request in self.mods.take_emotes() {
            match request {
                mod_events::EmoteRequest::Known(id) => {
                    if let Some(clip) = self.emotes.find(&id).cloned() {
                        self.play_emote(clip);
                    }
                }
                mod_events::EmoteRequest::Own(clip) => self.play_emote(clip),
                mod_events::EmoteRequest::Stop => self.stop_emote(),
            }
        }
        // Outside a world there is no chat to show them in: they wait for one.
        let lines = self.mods.take_chat();
        if !lines.is_empty() {
            self.show_mod_lines(lines);
        }
        for line in self.mods.take_sends() {
            if self.chat_is_command(&line) {
                // Singleplayer's chat is SinglePlayerCommands'.
                self.run_command(&line);
            } else if let Some(session) = &mut self.remote
                && let Err(error) = session.say(&line)
            {
                eprintln!("A mod's chat line was not sent: {error:#}");
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl App {
    pub(super) fn update_mods(&mut self, _paused: bool) {}
    pub(super) fn mods_draw_heads(&self) -> bool {
        false
    }
    pub(super) fn begin_mods_frame(&mut self, _camera: &Camera, _seconds: f64) {}
    pub(super) fn mods_frame(&mut self, _camera: &Camera) {}
    pub(super) fn draw_mods(&mut self, _split: u32) {}
    pub(super) fn mod_weather_on(&self) -> bool {
        false
    }
    pub(super) fn mod_sky_darkness(&self) -> u8 {
        0
    }
    pub(super) fn mod_rain(&self) -> Option<fn(i32, i32) -> bool> {
        None
    }
    pub(super) fn paint_mod_tiles(
        &mut self,
        _atlas: &mut assets::Atlas,
        _pack: Option<&std::path::Path>,
    ) {
    }
    pub(super) fn mod_screen_button(&mut self, _button: u8, _pressed: bool) {}
    pub(super) fn mod_screen_wheel(&mut self, _notches: f32) {}
    pub(super) fn mod_screen_key(&mut self, _key: KeyCode, _text: Option<&str>) {}
    pub(super) fn mods_key(&mut self, _key: KeyCode) {}
    pub(super) fn mod_sneak(&self) -> Option<bool> {
        None
    }
    pub(super) fn mod_movement(&self) -> player::Movement {
        player::Movement::default()
    }
    pub(super) fn mod_camera(&mut self, _view: &mut Camera, _seconds: f32) {}
    pub(super) fn mod_perspective(&self) -> Option<camera::Perspective> {
        None
    }
    pub(super) fn mod_sprint(&self) -> bool {
        false
    }
    pub(super) fn take_mod_flight(&mut self) -> Option<bool> {
        None
    }
    pub(super) fn mods_command(&mut self, _line: &str) -> bool {
        false
    }
    pub(super) fn open_mods_screen(&mut self) {}
    pub(super) fn open_catalog(&mut self) {}
    pub(super) fn fetch_catalog(&mut self) {}
    pub(super) fn install_from_catalog(&mut self) {}
    pub(super) fn poll_catalog(&mut self) {}
    pub(super) fn sync_mod_keys(&mut self) {}
    pub(super) fn rebind_mod_key(&mut self, _index: usize, _key: Option<KeyCode>) {}
    pub(super) fn refresh_mods_screen(&mut self) {}
    pub(super) fn switch_checked_mods(&mut self, _enable: bool) {}
    pub(super) fn open_mods_folder(&mut self) -> Result<()> {
        Ok(())
    }
}
