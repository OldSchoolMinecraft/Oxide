use super::*;

fn layout(ids: &[&str]) -> Layout {
    Layout::from_saved(&ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>())
}

const LETTERS: [&str; 11] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];

fn pointed(dx: f64, dy: f64) -> Wheel {
    let mut wheel = Wheel::default();
    wheel.open(Instant::now());
    wheel.moved(dx, dy, 1.);
    wheel
}

/// Moves the pointer to a slot of the page, counted clockwise from the top.
fn point_at(wheel: &mut Wheel, slot: usize) {
    let angle = slot as f32 / SLOTS as f32 * TAU;
    wheel.pointer = Vec2::new(angle.sin(), -angle.cos()) * 50.;
}

#[test]
fn pointer_picks_slots_clockwise_from_the_top() {
    let slots = layout(&["a", "b", "c", "d", "e", "f", "", "h"]);
    // In the middle nothing is picked, so letting go cancels.
    assert_eq!(pointed(0., 0.).selected(&slots), None);
    for (dx, dy, id) in [
        (0., -40., "a"),
        (40., -40., "b"),
        (40., 0., "c"),
        (40., 40., "d"),
        (0., 40., "e"),
        (-40., 40., "f"),
        (-40., -40., "h"),
    ] {
        assert_eq!(pointed(dx, dy).selected(&slots), Some(id));
    }
    // An empty slot plays nothing.
    assert_eq!(pointed(-40., 0.).selected(&slots), None);
}

#[test]
fn pointer_stays_within_reach_and_scales_with_the_gui() {
    let slots = layout(&LETTERS[..8]);
    let mut wheel = Wheel::default();
    wheel.open(Instant::now());
    wheel.moved(30., 0., 3.);
    // Ten GUI pixels at scale 3 are inside the dead zone.
    assert_eq!(wheel.selected(&slots), None);
    wheel.moved(9000., 0., 3.);
    assert!((wheel.pointer - Vec2::new(REACH, 0.)).length() < 1e-3);
    wheel.moved(f64::from(-2. * REACH * 3.), 0., 3.);
    assert_eq!(wheel.selected(&slots), Some("g"));
}

#[test]
fn scrolling_turns_the_pages_round() {
    let slots = layout(&LETTERS);
    let mut wheel = pointed(0., -40.);
    assert_eq!(wheel.selected(&slots), Some("a"));
    // Down goes on a page, and from the last round to the first; up goes back.
    wheel.scroll(-1, &slots);
    assert_eq!(wheel.selected(&slots), Some("i"));
    wheel.scroll(-1, &slots);
    assert_eq!(wheel.selected(&slots), Some("a"));
    wheel.scroll(1, &slots);
    assert_eq!(wheel.selected(&slots), Some("i"));
    // With fewer emotes than the page it was left on, the wheel shows its last page.
    assert_eq!(wheel.selected(&layout(&["a", "b"])), Some("a"));
    // The wheel opens on its first page each time.
    wheel.open(Instant::now());
    wheel.moved(0., -40., 1.);
    assert_eq!(wheel.selected(&slots), Some("a"));
}

#[test]
fn clicking_plays_and_dragging_rearranges_a_page() {
    let mut slots = layout(&["a", "b", "c"]);
    let mut wheel = pointed(0., -40.);
    wheel.press(&slots);
    assert!(wheel.dragging());
    assert_eq!(wheel.release(&mut slots), Released::Play("a".into()));
    assert!(!wheel.dragging());
    // Dragged a quarter turn round to slot 2, the two emotes change places.
    wheel.press(&slots);
    point_at(&mut wheel, 2);
    assert_eq!(wheel.release(&mut slots), Released::Moved);
    assert_eq!(slots, layout(&["c", "b", "a"]));
    // Dropped on an empty slot, it leaves its own empty.
    wheel.press(&slots);
    point_at(&mut wheel, 4);
    assert_eq!(wheel.release(&mut slots), Released::Moved);
    assert_eq!(slots, layout(&["c", "b", "", "", "a"]));
    // Let go in the middle, it stays where it was; an empty slot cannot be picked up.
    wheel.press(&slots);
    wheel.pointer = Vec2::ZERO;
    assert_eq!(wheel.release(&mut slots), Released::Nothing);
    assert_eq!(slots, layout(&["c", "b", "", "", "a"]));
    point_at(&mut wheel, 3);
    assert_eq!(wheel.selected(&slots), None);
    wheel.press(&slots);
    assert!(!wheel.dragging());
    assert_eq!(wheel.release(&mut slots), Released::Nothing);
}

#[test]
fn an_emote_is_dragged_from_one_page_onto_another() {
    // Two pages: a to h, then i, j and k.
    let mut slots = layout(&LETTERS);
    let mut wheel = pointed(0., -40.);
    // "b" is picked up on the first page, the page is turned, and it is dropped on "j": the
    // two change places.
    point_at(&mut wheel, 1);
    wheel.press(&slots);
    wheel.scroll(-1, &slots);
    assert_eq!(wheel.selected(&slots), Some("j"));
    assert_eq!(wheel.release(&mut slots), Released::Moved);
    assert_eq!(slots.get(1), Some("j"));
    assert_eq!(slots.get(SLOTS + 1), Some("b"));
    // The wheel stays on the page the emote was dropped on.
    assert_eq!(wheel.selected(&slots), Some("b"));
    // And back the other way, onto an empty slot of the second page's.
    wheel.scroll(1, &slots);
    point_at(&mut wheel, 0);
    wheel.press(&slots);
    wheel.scroll(-1, &slots);
    point_at(&mut wheel, 5);
    assert_eq!(wheel.release(&mut slots), Released::Moved);
    assert_eq!(slots.get(0), None);
    assert_eq!(slots.get(SLOTS + 5), Some("a"));
    // While an emote is held there is one empty page past the last, to start a new one:
    // from the second page, one turn on.
    point_at(&mut wheel, 5);
    wheel.press(&slots);
    wheel.scroll(-1, &slots);
    point_at(&mut wheel, 2);
    assert_eq!(wheel.release(&mut slots), Released::Moved);
    assert_eq!(slots.get(2 * SLOTS + 2), Some("a"));
    assert_eq!(wheel.selected(&slots), Some("a"));
    // Not held, there are only the pages that have emotes: three now.
    wheel.scroll(-1, &slots);
    point_at(&mut wheel, 1);
    assert_eq!(wheel.selected(&slots), Some("j"), "round to the first page");
}

#[test]
fn a_new_wheel_has_the_default_page_and_every_other_emote_after_it() {
    let built_in = Library::built_in();
    let mut slots = Layout::default();
    slots.sync(&built_in);
    let saved = slots.saved();
    assert_eq!(&saved[..SLOTS], DEFAULT_WHEEL);
    // The rest follow in the library's order: the two older ones, then the others by name.
    assert_eq!(&saved[SLOTS..SLOTS + 2], ["tip_hat", "scuba_dance"]);
    assert_eq!(saved.len(), built_in.clips.len());
    assert!(saved[SLOTS + 2..].is_sorted());
    assert!(DEFAULT_WHEEL.iter().all(|id| built_in.find(id).is_some()));
    // An arranged wheel keeps its first page as it is, gap and all; emotes new to it go to
    // the pages after, into the first free slot there.
    let mut slots = layout(&["sit", "", "mine", "wave"]);
    slots.sync(&built_in);
    let saved = slots.saved();
    assert_eq!(&saved[..SLOTS], ["sit", "", "mine", "wave", "", "", "", ""]);
    assert_eq!(saved.len(), SLOTS + built_in.clips.len() - 2);
    for clip in &built_in.clips {
        assert_eq!(
            saved.iter().filter(|id| **id == clip.id).count(),
            1,
            "{}",
            clip.id
        );
    }
    assert_eq!(Layout::from_saved(&saved), slots);
    // Synced again nothing moves.
    let again = {
        let mut again = slots.clone();
        again.sync(&built_in);
        again
    };
    assert_eq!(again, slots);
}

#[test]
fn the_rat_dance_takes_the_hat_tips_place_on_an_older_wheel() {
    let built_in = Library::built_in();
    // A wheel from before the rat dance: the hat tip on the first page, the dance appended
    // after it. They change places.
    let mut old = layout(&[
        "wave", "clap", "dance", "sit", "facepalm", "shrug", "bow", "tip_hat",
    ]);
    old.sync(&built_in);
    assert_eq!(old.get(SLOTS), Some("rat_dance"));
    old.replace("tip_hat", "rat_dance");
    assert_eq!(old.get(7), Some("rat_dance"));
    assert_eq!(old.get(SLOTS), Some("tip_hat"));
    // Done again, or on a wheel that already has the dance on its first page, or one whose
    // hat tip was already moved off it, nothing changes.
    let settled = old.clone();
    old.replace("tip_hat", "rat_dance");
    assert_eq!(old, settled);
    let mut both = layout(&["rat_dance", "tip_hat"]);
    both.replace("tip_hat", "rat_dance");
    assert_eq!(both, layout(&["rat_dance", "tip_hat"]));
    let mut neither = layout(&["wave"]);
    neither.replace("tip_hat", "rat_dance");
    assert_eq!(neither, layout(&["wave"]));
}

#[test]
fn the_wheel_draws_its_emotes_and_says_which_page_it_is_on() {
    let widths = [6; 256];
    let library = Library::built_in();
    let mut slots = Layout::default();
    slots.sync(&library);
    let mut marks = Vec::new();
    for page in 0..2 {
        let mut b = Builder {
            mesh: Default::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        let mut wheel = pointed(0., 0.);
        wheel.scroll(-page, &slots);
        wheel.build(&mut b, (427., 240.), &slots, &library, None, Instant::now());
        let slices: Vec<_> = b.mesh.vertices.iter().filter(|v| v.mode == 12.).collect();
        assert_eq!(slices.len(), SLOTS * 6 * 4);
        // Every slice lies within the wheel's ring about the middle of the screen.
        let center = Vec2::new(213., 120.) * 2.;
        for vertex in slices {
            let radius = (Vec2::new(vertex.position[0], vertex.position[1]) - center).length() / 2.;
            assert!((INNER - 0.01..=OUTER + 0.01).contains(&radius), "{radius}");
        }
        // Each emote of the page is drawn as a player in its skin (mode 3 without a look).
        let emotes = if page == 0 {
            SLOTS
        } else {
            library.clips.len() - SLOTS
        };
        let players = b.mesh.vertices.iter().filter(|v| v.mode == 3.).count();
        assert!(players >= emotes * 6 * 4, "page {page}: {players}");
        // The page marks in the middle: one a page, the page shown in yellow. Solid quads
        // (mode 8) are those and the pointer.
        let yellow: Vec<f32> = b
            .mesh
            .vertices
            .iter()
            .filter(|v| v.mode == 8. && v.tint == [1., 1., 0.63])
            .map(|v| v.position[0])
            .collect();
        assert_eq!(yellow.len(), 4, "one mark is lit");
        marks.push(yellow.iter().copied().fold(f32::MAX, f32::min));
    }
    assert!(marks[1] > marks[0], "the lit mark moves on with the page");
}

#[test]
fn a_name_cut_short_is_written_in_full_when_pointed_at() {
    let widths = [6; 256];
    let long = "A Very Long Name For An Emote";
    let text = format!(
        r#"{{"format": 1, "name": "{long}", "length": 10, "bones": {{"head": {{"rot": [{{"t": 0, "v": [10, 0, 0]}}]}}}}}}"#
    );
    let mut library = Library::built_in();
    library.clips.push(std::sync::Arc::new(
        crate::emote::Clip::parse("long", &text).unwrap(),
    ));
    // The long one to the right (slot 2), a short one at the top.
    let slots = layout(&["wave", "", "long"]);
    let glyphs = |wheel: &Wheel| {
        let mut b = Builder {
            mesh: Default::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        wheel.build(&mut b, (427., 240.), &slots, &library, None, Instant::now());
        let plates = b.mesh.vertices.iter().filter(|v| v.mode == 12.).count() / 4 - SLOTS * 6;
        (b.mesh.vertices.len(), plates)
    };
    // Pointing at the short name, which fits, the long one is cut to its slot; pointed at,
    // all of it is there on a plate.
    let (away, no_plate) = glyphs(&pointed(0., -60.));
    let (over, plate) = glyphs(&pointed(60., 0.));
    assert_eq!((no_plate, plate), (0, 1));
    assert!(over > away, "{over} {away}");
}

#[test]
fn mouse_notches_are_preserved_and_trackpad_momentum_turns_once() {
    use winit::{dpi::PhysicalPosition, event::MouseScrollDelta};
    let ids: Vec<_> = (0..40).map(|i| i.to_string()).collect();
    let slots = Layout::from_saved(&ids);
    let mut wheel = pointed(0., -40.);
    let now = Instant::now();
    wheel.wheel_input(MouseScrollDelta::LineDelta(0., -2.), &slots, now);
    assert_eq!(wheel.page(&slots), 2, "mouse keeps multiple notches");
    wheel.wheel_input(MouseScrollDelta::LineDelta(0., 0.5), &slots, now);
    assert_eq!(wheel.page(&slots), 2);
    wheel.wheel_input(MouseScrollDelta::LineDelta(0., 0.5), &slots, now);
    assert_eq!(wheel.page(&slots), 1);
    wheel.open(now);
    for i in 0..40 {
        wheel.wheel_input(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -10.)),
            &slots,
            now + std::time::Duration::from_millis(i * 20),
        );
        assert_eq!(wheel.page(&slots), usize::from(i >= 3), "pixel event {i}");
    }
    wheel.wheel_input(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(-45., 0.)),
        &slots,
        now + std::time::Duration::from_millis(1200),
    );
    assert_eq!(wheel.page(&slots), 2, "a new horizontal swipe advances");
    wheel.open(now);
    wheel.wheel_input(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        &slots,
        now,
    );
    assert_eq!(wheel.page(&slots), 0, "opening resets the gesture");
}

#[test]
fn center_controls_navigate_without_playing_and_manage_stays_separate() {
    let mut slots = layout(&LETTERS);
    let mut wheel = pointed(22., 0.);
    wheel.press(&slots);
    assert_eq!(wheel.page(&slots), 1);
    assert_eq!(wheel.selected(&slots), None);
    assert_eq!(wheel.release(&mut slots), Released::Nothing);
    wheel.pointer = Vec2::new(-22., 0.);
    wheel.press(&slots);
    assert_eq!(wheel.page(&slots), 0);
    wheel.pointer = Vec2::new(0., 20.);
    wheel.press(&slots);
    assert!(wheel.organizing());
    assert!(!wheel.dragging());
    assert_eq!(wheel.selected(&slots), None);
}

#[test]
fn page_moves_preserve_empty_slots_and_partial_pages() {
    let mut ids: Vec<_> = (0..19).map(|i| i.to_string()).collect();
    ids[3].clear();
    let original = Layout::from_saved(&ids);
    let mut slots = original.clone();
    slots.move_page(2, 0);
    assert_eq!(slots.get(0), Some("16"));
    assert_eq!(slots.get(3), None);
    assert_eq!(slots.get(8), Some("0"));
    assert_eq!(slots.get(11), None);
    assert_eq!(slots.get(16), Some("8"));
    slots.move_page(0, 2);
    assert_eq!(slots, original);
    slots.move_page(100, 0);
    assert_eq!(slots, original);
    assert_eq!(Layout::from_saved(&slots.saved()), original);
}

#[test]
fn organizer_moves_across_pages_without_dragging_and_can_undo() {
    let mut slots = layout(&LETTERS);
    let original = slots.clone();
    let library = Library::built_in();
    let settings = crate::settings::Settings::default();
    let mut wheel = pointed(0., 0.);
    wheel.organize();
    let click = |wheel: &mut Wheel, slots: &mut Layout, x, y| {
        wheel.pointer = Vec2::new(x, y);
        wheel.organizer_press(slots, &library, &settings)
    };
    assert!(!click(&mut wheel, &mut slots, -100., -40.)); // first slot
    assert!(!wheel.dragging());
    assert!(!click(&mut wheel, &mut slots, 120., -80.)); // next page
    assert!(click(&mut wheel, &mut slots, -100., -25.)); // swap with j
    assert_eq!(slots.get(0), Some("j"));
    assert_eq!(slots.get(9), Some("a"));
    assert!(click(&mut wheel, &mut slots, -120., 100.)); // undo
    assert_eq!(slots, original);
    assert!(click(&mut wheel, &mut slots, 0., -58.)); // make current page first
    assert_eq!(slots.get(0), Some("i"));
    assert!(click(&mut wheel, &mut slots, -120., 100.));
    assert_eq!(slots, original);
    // Move a slot onto the extra blank page, then undo the entire change.
    click(&mut wheel, &mut slots, -100., -40.);
    click(&mut wheel, &mut slots, 120., -80.);
    assert_eq!(wheel.page(&slots), 2);
    assert!(click(&mut wheel, &mut slots, -100., -40.));
    assert_eq!(slots.get(16), Some("i"));
    assert!(click(&mut wheel, &mut slots, -120., 100.));
    assert_eq!(slots, original);
}

#[test]
fn organizer_key_capture_handles_conflicts_clear_and_cancel() {
    use winit::keyboard::KeyCode;
    let slots = layout(&["wave", "clap"]);
    let library = Library::built_in();
    let mut settings = crate::settings::Settings::default();
    let mut wheel = pointed(0., 0.);
    wheel.organize();
    wheel.pointer = Vec2::new(90., -40.);
    wheel.organizer_press(&mut slots.clone(), &library, &settings);
    assert!(!wheel.organizer_key(KeyCode::KeyW, &slots, &mut settings, None));
    assert!(settings.emote_keys.is_empty());
    assert!(wheel.organizer.as_ref().unwrap().status.contains("Forward"));
    assert!(!wheel.organizer_key(
        KeyCode::KeyK,
        &slots,
        &mut settings,
        Some("Used by a mod".into())
    ));
    assert!(wheel.organizer_key(KeyCode::KeyK, &slots, &mut settings, None));
    assert_eq!(settings.emote_for_key(KeyCode::KeyK), Some("wave"));
    wheel.pointer = Vec2::new(90., -25.);
    wheel.organizer_press(&mut slots.clone(), &library, &settings);
    assert!(!wheel.organizer_key(KeyCode::KeyK, &slots, &mut settings, None));
    assert!(wheel.organizer.as_ref().unwrap().binding.is_some());
    wheel.organizer_key(KeyCode::Escape, &slots, &mut settings, None);
    assert!(wheel.open && wheel.organizing());
    assert!(wheel.organizer.as_ref().unwrap().binding.is_none());
    wheel.pointer = Vec2::new(90., -40.);
    wheel.organizer_press(&mut slots.clone(), &library, &settings);
    assert!(wheel.organizer_key(KeyCode::Delete, &slots, &mut settings, None));
    assert!(settings.emote_keys.is_empty());
    wheel.organizer_key(KeyCode::Escape, &slots, &mut settings, None);
    assert!(!wheel.open);
}
