//! `oxide.lod`, which does nothing since the game draws the far land itself.

use super::*;

/// The calls the Distant Lands mod made, from a copy a player still has installed.
#[test]
fn a_mod_written_for_the_far_land_still_runs_and_changes_nothing() {
    let (vm, state, _) = running(
        r#"
        oxide.lod.set({ distance = 1024, detail = 1 })
        oxide.events.on("tick", function()
            oxide.lod.set({})
            oxide.lod.set()
            print(oxide.lod.progress())
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(log_of(&state), ["0 0 0"]);
}
