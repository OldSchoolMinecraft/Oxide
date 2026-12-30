use super::*;
use crate::modding::{
    mod_api::CALLS,
    mod_events::CameraView,
    mod_host::HudLook,
    mod_pack::tests::{scratch, write_mod},
};
use glam::DVec3;

fn lane(name: &str, mods: &[(&str, &str)]) -> (std::path::PathBuf, Lane) {
    let root = scratch(name).join("mods");
    for (id, main) in mods {
        write_mod(&root.join("local"), id, "", main);
    }
    let host = ModHost::new(root.clone(), None, Vec::new());
    (root, Lane::new(host))
}

fn seen_from(x: f64) -> HostView {
    HostView {
        in_world: true,
        gui: (400., 200.),
        gui_scale: 2.,
        window: (800, 400),
        camera: Some(CameraView {
            matrix: glam::Mat4::IDENTITY,
            eye: DVec3::new(x, 0., 0.),
        }),
        ..HostView::default()
    }
}

fn look(view: &HostView) -> HudLook {
    HudLook {
        camera: view.camera,
        gui: view.gui,
        gui_scale: view.gui_scale,
        window: view.window,
        screen: view.screen,
        debug_shown: view.debug_shown,
        dimension: view.player.dimension,
        in_world: view.in_world,
    }
}

const DRAWS: &str = r#"
local frames, ticks = 0, 0
oxide.events.on("tick", function() ticks += 1 end)
oxide.events.on("frame", function() frames += 1 end)
oxide.render.world("line", function(w)
    w:line(frames, 1, 0, 2, ticks, 0, { width = 0.1 })
end)
oxide.ui.hud("box", function(d) d:rect(frames, ticks, 10, 10, 0xFF0000) end)
"#;

/// What scripts draw beside the game's thread is what they draw on it, frame by frame, with
/// their turns between; and the host is home whenever it is asked for.
#[test]
fn a_frame_is_drawn_the_same_on_either_thread() {
    let (root, mut beside) = lane("lane-beside", &[("a.mod", DRAWS), ("b.mod", DRAWS)]);
    let (other, mut here) = lane("lane-here", &[("a.mod", DRAWS), ("b.mod", DRAWS)]);
    here.tried = true;
    for frame in 0..40 {
        let view = seen_from(f64::from(frame));
        for lane in [&mut beside, &mut here] {
            if frame % 3 == 0 {
                lane.advance(view.clone(), false, Vec::new(), &[], 0.05);
            }
            let calls = CALLS.get();
            lane.draw(view.clone(), 0.01, true);
            if lane.worker.is_some() {
                assert_eq!(CALLS.get(), calls, "no script ran on this thread");
            }
        }
        // Asked for while it may still be away.
        assert_eq!(beside.rows().len(), 2);
        beside.finish_drawing();
        here.finish_drawing();
        let (a, b) = (beside.drawn(), here.drawn());
        assert!(!a.hud.is_empty() && a.hud == b.hud, "frame {frame}");
        assert!(!a.scene.vertices.is_empty());
        assert_eq!(a.scene.vertices, b.scene.vertices);
        assert_eq!(a.scene.indices, b.scene.indices);
        assert_eq!(a.scene.batches, b.scene.batches);
    }
    drop((beside, here));
    for root in [root, other] {
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }
}

/// A frame in which no script is due calls none and needs no thread, however many mods there
/// are; and what the HUD showed stays, the same drawing to the renderer.
#[test]
fn a_frame_with_nothing_due_is_passed_by() {
    let hud = r#"
        oxide.ui.hud("box", function(d) d:rect(1, 2, 10, 10, 0xFF0000) end)
        oxide.events.on("tick", function() end)
        oxide.timer.every(5, function() end)
    "#;
    let mods: Vec<(String, &str)> = (0..20).map(|n| (format!("m{n}.mod"), hud)).collect();
    let mods: Vec<(&str, &str)> = mods.iter().map(|(id, main)| (id.as_str(), *main)).collect();
    let (root, mut lane) = lane("lane-idle", &mods);
    let view = seen_from(0.);
    lane.advance(view.clone(), false, Vec::new(), &[], 0.001);
    assert!(lane.draws_frame(&look(&view), true));
    lane.draw(view.clone(), 0.001, true);
    lane.finish_drawing();
    let version = lane.drawn().hud_version;
    // The clock moves on by less than a drawing stands for.
    lane.advance(view.clone(), false, Vec::new(), &[], 0.001);
    let calls = CALLS.get();
    for step in 0..100 {
        // The camera moves, which none of them asked after.
        let view = seen_from(f64::from(step));
        assert!(!lane.draws_frame(&look(&view), true));
        lane.pass_by(look(&view));
        lane.finish_drawing();
    }
    assert_eq!(CALLS.get(), calls);
    assert!(!lane.drawn().hud.is_empty());
    assert_eq!(lane.drawn().hud_version, version);
    // Hidden, it is taken away, once.
    assert!(lane.view_old() && lane.draws_frame(&look(&view), false));
    lane.draw(view.clone(), 0.001, false);
    lane.finish_drawing();
    assert!(lane.drawn().hud.is_empty() && !lane.view_old());
    assert_ne!(lane.drawn().hud_version, version);
    assert!(!lane.draws_frame(&look(&view), false));
    // Drawn again the same as before, it is another drawing than the empty one.
    assert!(lane.draws_frame(&look(&view), true));
    drop(lane);
    let _ = std::fs::remove_dir_all(root.parent().unwrap());
}

/// A mod that is stopped by what it did in a frame, on the mods' thread, gives its atlas tiles
/// back to the game's.
#[test]
fn tiles_are_the_same_store_on_both_threads() {
    let mut mine = crate::modding::mod_events::TileClaims::default();
    let first = mine.claim().unwrap();
    let taken = TilesTaken::here();
    let (second, theirs) = std::thread::spawn(move || {
        taken.share();
        let mut claims = crate::modding::mod_events::TileClaims::default();
        (claims.claim().unwrap(), claims)
    })
    .join()
    .unwrap();
    assert_ne!(first, second);
    drop(theirs);
    assert_eq!(mine.claim(), Some(second));
}
