use super::*;
use crate::mesh::Mesh;

/// Breeds made for these tests: twenty of them, the fourth with five skins and a long name.
fn breeds() -> Vec<Breed> {
    let names = [
        "Afghan Hound",
        "Basset",
        "Beagle",
        "Cavelier King Charles Spaniel",
        "Corgi",
        "Dachshund",
        "Dalmatian",
        "Doberman",
        "German Shepherd",
        "Great Dane",
        "Husky",
        "Komondor",
        "Lab",
        "Poodle",
        "Pug",
        "Samoyed",
        "Shiba Inu",
        "St Bernard",
        "Wolf",
        "Other",
    ];
    let mut next = 0;
    names
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let count = if index == 3 { 5 } else { 1 + index % 3 };
            let skins = (0..count)
                .map(|_| {
                    next += 1;
                    next
                })
                .collect();
            Breed { name, skins }
        })
        .collect()
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn middle([x, y, w, h]: [f32; 4]) -> [f32; 2] {
    [x + w / 2., y + h / 2.]
}

/// Everything is on the screen, down to the smallest, and no part lies on another.
#[test]
fn everything_fits_the_screen_and_nothing_overlaps() {
    for (w, h) in [(320., 240.), (427., 240.), (640., 480.), (854., 480.)] {
        let layout = Layout::new(w, h);
        assert!((ROWS.0..=ROWS.1).contains(&layout.rows), "{w} by {h}");
        let mut parts: Vec<(String, [f32; 4])> = vec![
            ("the preview".into(), layout.preview()),
            ("Done".into(), layout.done()),
            ("the arrow up".into(), layout.arrow(true)),
            ("the arrow down".into(), layout.arrow(false)),
        ];
        parts.extend((0..layout.rows).map(|row| (format!("line {row}"), layout.row(row))));
        parts.extend((0..layout.skins()).map(|i| (format!("skin {i}"), layout.skin(i))));
        for (index, (name, rect)) in parts.iter().enumerate() {
            let [x, y, width, height] = *rect;
            assert!(
                x >= 0. && y >= 10. && x + width <= w && y + height <= h,
                "{name} leaves a screen {w} by {h}: {rect:?}"
            );
            for (other, other_rect) in &parts[index + 1..] {
                assert!(
                    !overlap(*rect, *other_rect),
                    "{name} is on {other} at {w} by {h}"
                );
            }
        }
        // A breed's most skins have room in the row: a dalmatian's six, and more.
        assert!(layout.skins() >= 8);
    }
    // A larger screen shows more of the list.
    assert!(Layout::new(640., 480.).rows > Layout::new(427., 240.).rows);
}

/// The list goes no further than its last line at its foot, and is moved as little as
/// shows a breed.
#[test]
fn the_list_scrolls_within_its_breeds() {
    let layout = Layout::new(427., 240.);
    let rows = layout.rows;
    assert_eq!(layout.most(20), 20 - rows);
    assert_eq!(layout.most(rows), 0);
    assert_eq!(layout.most(3), 0);
    // One in view already moves nothing; one under the foot comes to the foot, and one
    // over the head to the head.
    assert_eq!(layout.showing(2, 5, 20), 2);
    assert_eq!(layout.showing(0, rows + 3, 20), 4);
    assert_eq!(layout.showing(8, 1, 20), 1);
    assert_eq!(layout.showing(0, 19, 20), 20 - rows);
    assert_eq!(layout.showing(99, 19, 20), 20 - rows);
}

/// A click on a breed's line chooses its first skin, or keeps the chosen dog where that is
/// of the breed already; a click on a square under the list chooses that skin of the
/// chosen breed. The lines are the ones the list is scrolled to.
#[test]
fn the_pointer_finds_the_breed_and_the_skin_under_it() {
    let breeds = breeds();
    let layout = Layout::new(427., 240.);
    let first = |breed: usize| Pet::Dog(breeds[breed].skins[0]);
    // The fourth breed's skins are 7 to 11.
    assert_eq!(breeds[3].skins, [7, 8, 9, 10, 11]);
    let chosen = Pet::Dog(9);
    assert_eq!(breed_of(&breeds, chosen), Some(3));
    assert_eq!(breed_of(&breeds, Pet::Pig), None);
    assert_eq!(breed_of(&breeds, Pet::Dog(200)), None);
    for row in 0..layout.rows {
        let at = middle(layout.row(row));
        let expected = if row == 3 { chosen } else { first(row) };
        assert_eq!(pet_at(&layout, &breeds, chosen, 0, at), Some(expected));
        // Scrolled, the same line is a later breed's.
        let expected = if row + 2 == 3 { chosen } else { first(row + 2) };
        assert_eq!(pet_at(&layout, &breeds, chosen, 2, at), Some(expected));
        // With no dog chosen yet, a line chooses all the same.
        assert_eq!(pet_at(&layout, &breeds, Pet::None, 0, at), Some(first(row)));
    }
    // Scrolled past its end, the list is as far as it goes.
    let last = middle(layout.row(layout.rows - 1));
    assert_eq!(pet_at(&layout, &breeds, chosen, 99, last), Some(first(19)));
    // The chosen breed's skins, and nothing beside the last of them.
    for (index, skin) in [7, 8, 9, 10, 11].into_iter().enumerate() {
        let at = middle(layout.skin(index));
        assert_eq!(
            pet_at(&layout, &breeds, chosen, 0, at),
            Some(Pet::Dog(skin))
        );
        assert_eq!(pet_at(&layout, &breeds, Pet::None, 0, at), None);
    }
    assert_eq!(
        pet_at(&layout, &breeds, chosen, 0, middle(layout.skin(5))),
        None
    );
    assert_eq!(
        pet_at(&layout, &breeds, chosen, 0, middle(layout.preview())),
        None
    );
    // The arrows are no line's.
    assert_eq!(layout.arrow_at(middle(layout.arrow(true))), Some(true));
    assert_eq!(layout.arrow_at(middle(layout.arrow(false))), Some(false));
    assert_eq!(layout.arrow_at(middle(layout.row(0))), None);
    // A list shorter than the screen has room for has nothing under its last line.
    let few = &breeds[..2];
    assert_eq!(
        pet_at(&layout, few, Pet::None, 0, middle(layout.row(4))),
        None
    );
    assert!(pet_at(&layout, &[], Pet::None, 0, middle(layout.row(0))).is_none());
}

/// The screen draws its list and its chosen breed without a pack to draw the dogs from:
/// the lines, the arrows, the squares' numbers and the name. A name too long for its line
/// is cut short, and said in full beside the pointer.
#[test]
fn the_screen_draws_its_list_and_names_what_the_pointer_is_on() {
    let widths = [6; 256];
    let breeds = breeds();
    let layout = Layout::new(427., 240.);
    let showcase = Showcase::default();
    let drawn = |pet: Pet, scroll: usize, mouse: [f32; 2]| {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        draw(
            &mut b,
            &layout,
            &showcase,
            &breeds,
            (pet, false),
            scroll,
            mouse,
        );
        b.mesh.vertices.len()
    };
    let nowhere = [1., 1.];
    // A chosen dog lights its line and has its breed's squares; the pointer lights a line.
    let none = drawn(Pet::None, 0, nowhere);
    assert!(none > 0);
    assert!(drawn(Pet::Dog(7), 0, nowhere) > none);
    assert!(drawn(Pet::None, 0, middle(layout.row(1))) > none);
    let b = Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &widths,
    };
    assert_eq!(fitted(&b, "Corgi", 100.), "Corgi");
    let cut = fitted(&b, "Cavelier King Charles Spaniel", 100.);
    assert!(cut.ends_with("..") && b.width(&cut) <= 100., "{cut}");
    assert!(cut.starts_with("Cavelier King"));
    // The note: a long breed's name in full, and nothing for a short one or for no line.
    let note = |mouse: [f32; 2]| {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        draw_note(
            &mut b,
            &layout,
            &breeds,
            Pet::Dog(7),
            0,
            mouse,
            [427., 240.],
        );
        b.mesh.vertices.len()
    };
    assert!(note(middle(layout.row(3))) > 0);
    assert_eq!(note(middle(layout.row(4))), 0);
    assert_eq!(note(nowhere), 0);
    // And a skin's own name on its square.
    assert!(note(middle(layout.skin(2))) > 0);
}
