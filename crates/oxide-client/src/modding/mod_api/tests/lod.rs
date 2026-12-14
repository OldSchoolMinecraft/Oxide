//! `oxide.lod`.

use super::*;
use crate::modding::mod_lod::LodSpec;

#[test]
fn a_mods_far_land_is_held_until_it_gives_it_up() {
    let (vm, state, _) = running(
        r#"
        oxide.lod.set({})
        oxide.events.on("tick", function()
            oxide.lod.set({ distance = 100000, detail = 0.1 })
            print(pcall(oxide.lod.set, { distance = 0 / 0 }))
            print(pcall(oxide.lod.set, { detail = "fine" }))
            print(oxide.lod.progress())
        end)
        oxide.events.on("frame", function() oxide.lod.set({ distance = 2000, detail = 1.5 }) end)
        oxide.events.on("leave", function() oxide.lod.set() end)
        "#,
    );
    let spec = |distance, detail| Some(LodSpec { distance, detail });
    assert_eq!(state.borrow().lod, spec(1024., 1.));
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    // What is past the most or the least allowed is the most or the least; what is wrong
    // is said, and changes nothing.
    assert_eq!(state.borrow().lod, spec(4096., 0.5));
    let log = log_of(&state);
    assert_eq!(log.len(), 3);
    assert!(log[0].contains("the far land's distance"), "{log:?}");
    assert!(log[1].starts_with("false"), "{log:?}");
    assert!(log[2].starts_with('0'), "{log:?}");
    vm.emit(&Event::Frame(0.05), &mut budget(), &mut errors);
    assert_eq!(state.borrow().lod, spec(2000., 1.5));
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(state.borrow().lod, None);
}
