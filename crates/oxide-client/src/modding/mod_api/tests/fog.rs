//! `oxide.fog`.

use super::*;

#[test]
fn a_mods_fog_is_held_until_it_gives_the_games_back() {
    let (vm, state, _) = running(
        r#"
        oxide.fog.set(0, 1000)
        oxide.events.on("tick", function()
            -- What is wrong is said, and changes nothing.
            print(pcall(oxide.fog.set, 0.5, 0.5))
            print(pcall(oxide.fog.set, -1))
            print(pcall(oxide.fog.set, 0, 0 / 0))
        end)
        oxide.events.on("frame", function() oxide.fog.set(nil, 5000) end)
        oxide.events.on("leave", function() oxide.fog.set() end)
        "#,
    );
    assert_eq!(state.borrow().fog, Some((0., 1000.)));
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(state.borrow().fog, Some((0., 1000.)));
    let log = log_of(&state);
    assert_eq!(log.len(), 3);
    assert!(log[0].contains("far is past its near"), "{log:?}");
    assert!(log[1].contains("the fog's near"), "{log:?}");
    assert!(log[2].contains("the fog's far"), "{log:?}");
    // One left out is the game's own, and a share past the most allowed is the most.
    vm.emit(&Event::Frame(0.05), &mut budget(), &mut errors);
    assert_eq!(state.borrow().fog, Some((0.25, 1000.)));
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(state.borrow().fog, None);
}
