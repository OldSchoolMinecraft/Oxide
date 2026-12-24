//! BuildCraft's engines in the scene of `--benchmark-engines`, run by the real mod host
//! against a world without a renderer: what they cost a frame and a tick.
use super::*;
use crate::{
    content::Installing,
    modding::{
        mod_events::{CameraView, HostView, WorldView},
        mod_host::ModHost,
    },
};

pub(crate) struct Scene {
    pub host: ModHost,
    pub world: LocalWorld,
    pub inventory: Inventory,
    _installed: Installing,
    root: std::path::PathBuf,
}

impl Scene {
    /// The scene of `count` engines, `ticks` ticks on. The mod is the repository's, or the
    /// folder `OXIDE_BUILDCRAFT` names.
    pub fn new(count: usize, idle: bool, ticks: usize) -> Result<Self> {
        let pack = std::env::var_os("OXIDE_BUILDCRAFT").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/buildcraft"),
            Into::into,
        );
        let root = std::env::temp_dir().join(format!(
            "oxide-engines-{}-{count}-{idle}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut host = ModHost::new(root.join("mods"), Some(pack), Vec::new());
        let content = host
            .take_content()
            .unwrap_or_else(|| panic!("BuildCraft added nothing: {:#?}", host.log(40)));
        let installed = Installing::new(content);
        let cancel = AtomicBool::new(false);
        let mut world = LocalWorld::open(&root.join("world"), "Test", "173", 0, &cancel)?;
        world.mod_ticks = true;
        assert_eq!(world.build_benchmark_engines(count, idle), count);
        let mut scene = Self {
            host,
            world,
            inventory: Inventory::default(),
            _installed: installed,
            root,
        };
        for _ in 0..ticks {
            scene.tick()?;
        }
        Ok(scene)
    }

    /// The game as the mods read it, drawn from over the player.
    pub fn view(&self) -> HostView {
        let feet = self.world.player.feet;
        HostView {
            in_world: true,
            singleplayer: true,
            camera: Some(CameraView {
                matrix: glam::Mat4::perspective_rh(1.2, 1.78, 0.05, 512.),
                eye: feet + DVec3::Y * 13.62,
            }),
            blocks: Some(std::sync::Arc::new(WorldView {
                chunks: self.world.terrain.chunks.clone(),
                ..WorldView::default()
            })),
            player: crate::modding::mod_events::PlayerView {
                position: feet.to_array(),
                health: 20,
                ..Default::default()
            },
            ..HostView::default()
        }
    }

    /// A tick of the world, and the mods' turn after it.
    pub fn tick(&mut self) -> Result<()> {
        self.world.tick()?;
        self.turn();
        Ok(())
    }

    /// The mods' turn: the world's news, with the world lent, and what they ask of it.
    pub fn turn(&mut self) {
        let view = HostView {
            camera: None,
            ..self.view()
        };
        self.host
            .world_events(std::mem::take(&mut self.world.mod_events));
        {
            let mut live = Live {
                world: &mut self.world,
                inventory: &mut self.inventory,
            };
            let _lent = crate::modding::mod_live::lend(&mut live);
            self.host.advance(view, false, Vec::new(), &[], 0.05);
        }
        for order in self.host.take_world_orders() {
            self.world.order(order, &mut self.inventory);
        }
    }

    pub fn healthy(&self) {
        let errors: Vec<_> = (self.host.log(200).into_iter())
            .filter(|line| line.contains("rror"))
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Engines that stand idle, and those at work between ticks, cost no call into the mod and
/// no memory: the game draws what BuildCraft has standing by itself. This is what drawing
/// them from a layer of `oxide.render.world` cost most of, 160 microseconds an engine.
#[test]
fn engines_cost_no_call_and_no_memory_a_frame() -> Result<()> {
    for idle in [true, false] {
        let mut scene = Scene::new(30, idle, 60)?;
        let mut composite = crate::modding::mod_world::WorldComposite::default();
        // The first frames make room for what the later ones reuse.
        let mut costs = Vec::new();
        for _ in 0..12 {
            let view = scene.view();
            let calls = crate::modding::mod_api::CALLS.with(std::cell::Cell::get);
            let asked = crate::alloc_report::asked();
            scene.host.frame(Some(view), 0.001, true);
            scene.host.compose_world(&mut composite);
            costs.push((
                crate::modding::mod_api::CALLS.with(std::cell::Cell::get) - calls,
                crate::alloc_report::asked() - asked,
            ));
        }
        scene.healthy();
        println!("idle {idle}: calls and allocations a frame {costs:?}");
        let standing = &composite.standing[0].standing;
        assert_eq!(standing.instances.len(), 30, "every engine is drawn");
        assert_eq!(costs[4..], [(0, 0); 8], "idle {idle}");
    }
    Ok(())
}

/// Writes what every machine and pipe keeps after thirty seconds at work to the file
/// `OXIDE_CAPTURE` names, to compare one version of the mod with another.
#[test]
#[ignore = "writes what BuildCraft's machines keep, for comparing two versions"]
fn engines_are_kept() -> Result<()> {
    let Some(target) = std::env::var_os("OXIDE_CAPTURE") else {
        return Ok(());
    };
    let mut scene = Scene::new(60, false, 600)?;
    scene.healthy();
    // Every engine is kept once in twenty ticks: once more for each.
    let mut kept = String::new();
    for _ in 0..20 {
        scene.tick()?;
        for (at, tile) in &scene.world.mod_tiles {
            kept += &format!("{at:?} {}\n", tile.data);
        }
    }
    std::fs::write(target, kept)?;
    Ok(())
}

/// cargo test --release -p oxide-client engine_costs -- --ignored --nocapture
#[test]
#[ignore = "timing: what BuildCraft's engines cost a frame and a tick"]
fn engine_costs() -> Result<()> {
    println!("engines        frame us (p50)  Lua bytes a frame  vertices   mods' turn us (p50)");
    for (count, idle) in [
        (0, true),
        (30, true),
        (30, false),
        (300, true),
        (300, false),
    ] {
        let mut scene = Scene::new(count, idle, 120)?;
        let mut composite = crate::modding::mod_world::WorldComposite::default();
        let (mut frames, mut turns, mut garbage) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..40 {
            scene.world.tick()?;
            let started = Instant::now();
            scene.turn();
            turns.push(started.elapsed().as_secs_f64() * 1e6);
            for _ in 0..25 {
                let view = scene.view();
                let held: usize = scene.host.rows().iter().map(|row| row.memory).sum();
                let started = Instant::now();
                scene.host.frame(Some(view), 0.001, true);
                scene.host.compose_world(&mut composite);
                frames.push(started.elapsed().as_secs_f64() * 1e6);
                let after: usize = scene.host.rows().iter().map(|row| row.memory).sum();
                // A frame in which the collector freed something tells nothing.
                garbage.extend(after.checked_sub(held));
            }
        }
        scene.healthy();
        frames.sort_by(f64::total_cmp);
        turns.sort_by(f64::total_cmp);
        garbage.sort_unstable();
        println!(
            "{count:>4} {:<8} {:>14.1} {:>18} {:>9} {:>21.1}",
            if idle { "idle" } else { "at work" },
            frames[frames.len() / 2],
            garbage.get(garbage.len() / 2).copied().unwrap_or(0),
            composite.vertices.len(),
            turns[turns.len() / 2],
        );
    }
    Ok(())
}
