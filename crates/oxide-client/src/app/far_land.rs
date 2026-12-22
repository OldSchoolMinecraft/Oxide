//! The land past the full-detail chunks, in a world being played: when there is any, what the
//! builder (`far_land::Lod`) is told of the world, and what the renderer gets of it.

use super::*;

/// A cell of the land is to be about this many pixels wide on the screen, wherever it is.
const PIXELS: f32 = 2.5;
/// The most detail there is: cells of one block reach 2048 blocks, which is all of the
/// longest view.
const MOST_DETAIL: f32 = 4.;

/// How far each level of detail reaches (`LodSpec::detail`) for a window so many pixels high
/// with a field of view of so many radians. Never less than 1, at which all of a view of 32
/// chunks is drawn block by block; and by quarters, for the window to be dragged about.
///
/// `times` is the player's own choice (Land Detail): how many times as far as that.
fn detail(height: u32, field_of_view: f32, times: f32) -> f32 {
    let a_block_off = height as f32 / 2. / (field_of_view / 2.).tan();
    let auto = (a_block_off / PIXELS / 256. * 4.).round().clamp(4., 8.) / 4.;
    (auto * times).min(MOST_DETAIL)
}

/// The builder, while there is land to draw.
#[derive(Default)]
pub(crate) struct FarLand {
    #[cfg(not(target_arch = "wasm32"))]
    lod: Option<crate::far_land::Lod>,
}

#[cfg(target_arch = "wasm32")]
impl App {
    pub(super) fn far_land_wanted(&self) -> Option<(f32, i32)> {
        None
    }
    pub(super) fn update_far_land(&mut self, _camera: &Camera) {}
}

#[cfg(not(target_arch = "wasm32"))]
impl FarLand {
    /// Notes the chunks whose blocks or light changed, came or went.
    pub(super) fn note_changed(&mut self, dirty: &terrain::Dirty) {
        if let Some(lod) = &mut self.lod {
            lod.note_changed(dirty.keys().copied());
        }
    }

    /// Tiles and squares of chunks still to be built.
    pub(super) fn backlog(&self) -> usize {
        self.lod.as_ref().map_or(0, |lod| {
            let progress = lod.progress();
            progress.wanted - progress.built + progress.generating
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// How far the land goes, in blocks, and how many chunks of it are drawn in full, where
    /// it goes on past them: in a singleplayer Overworld, whose seed says what the land is.
    /// A debug shader pack draws chunks only.
    pub(super) fn far_land_wanted(&self) -> Option<(f32, i32)> {
        let session = self.remote.as_ref()?;
        #[cfg(debug_assertions)]
        if self
            .renderer
            .as_ref()
            .is_some_and(|renderer| renderer.debug_shaders_active())
        {
            return None;
        }
        self.gui
            .options
            .far_land()
            .filter(|_| session.is_local() && session.dimension == 0 && session.seed.is_some())
    }

    /// Brings the land up to date for the frame drawn from `camera`.
    pub(super) fn update_far_land(&mut self, camera: &Camera) {
        use crate::far_land::{Lod, LodSpec, World, Zoom};
        let wanted = self.far_land_wanted();
        let world = self
            .remote
            .as_ref()
            .and_then(|session| Some((session.seed?, session.rules(), &session.terrain)));
        let (Some((distance, full)), Some((seed, rules, terrain))) = (wanted, world) else {
            if self.far_land.lod.take().is_some() {
                self.camera.set_far(0.);
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_lod(None);
                }
            }
            return;
        };
        let started = Instant::now();
        let (width, height) = self.window_size();
        let across = {
            let up = (camera.field_of_view() / 2.).tan() / f32::from(camera.zoom_times());
            let side = up * width as f32 / height.max(1) as f32;
            2. * up.hypot(side).atan()
        };
        let times = f64::from(camera.zoom_times());
        let zoom = Zoom::new(times, camera.forward(), f64::from(across));
        let spec = LodSpec {
            distance,
            detail: detail(
                height,
                camera.field_of_view(),
                self.gui.options.land_detail_times(),
            ),
            loaded: self.gui.options.local_view(true).0,
        };
        let lod = self.far_land.lod.get_or_insert_with(|| Lod::new(spec));
        lod.set_spec(spec);
        let world = World {
            seed,
            rules: rules.worldgen.clone(),
            colors: terrain.lighting.colors.clone(),
            folder: self.playing_lod.clone(),
            level: self.playing_level.clone(),
            fancy: self.gui.options.fancy,
            smooth: self.gui.options.smooth_lighting,
        };
        let changes = lod.update(camera.precise_position(), zoom, &world, terrain);
        // The far plane is past the land's edge as seen from high above it.
        self.camera.set_far(distance * 1.5 + 512.);
        if let Some(renderer) = &mut self.renderer {
            renderer.set_lod(Some((distance, full)));
            renderer.update_lod(changes);
            renderer.stats.far_land_ms = started.elapsed().as_secs_f64() * 1000.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MOST_DETAIL;

    #[test]
    fn detail_follows_the_size_of_a_block_on_the_screen() {
        let degrees = |fov: f32| fov.to_radians();
        let chosen = |height, fov, times| super::detail(height, fov, times);
        let detail = |height, fov| chosen(height, fov, 1.);
        // A view of 32 chunks is drawn block by block on any screen.
        assert_eq!(detail(480, degrees(110.)), 1.);
        assert_eq!(detail(720, degrees(70.)), 1.);
        // A larger one, or a narrower view, shows more of the land farther off.
        assert_eq!(detail(1080, degrees(70.)), 1.25);
        assert_eq!(detail(1440, degrees(70.)), 1.5);
        assert!(detail(1080, degrees(50.)) > detail(1080, degrees(70.)));
        assert_eq!(detail(4320, degrees(30.)), 2.);
        // The player's choice is beside that, and never past the most there is.
        assert_eq!(chosen(1080, degrees(70.), 0.5), 0.625);
        assert_eq!(chosen(1080, degrees(70.), 2.), 2.5);
        assert_eq!(chosen(4320, degrees(30.), 4.), MOST_DETAIL);
    }
}
