use super::*;
use crate::pet::{Coat, parrot::Plumage, rabbit::Fur};

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// The most variants a kind has: a rabbit's furs.
fn most_variants() -> usize {
    Pet::kinds()
        .into_iter()
        .map(|kind| Layout::variants(kind).len())
        .max()
        .unwrap()
}

/// Every part of the screen that is drawn or clicked, by name.
fn parts(layout: &Layout) -> Vec<(String, [f32; 4])> {
    let [x, y] = layout.field();
    let mut parts = vec![
        ("the picture".to_owned(), layout.preview()),
        // A text field is 200 by 20 with an edge a pixel wide about it.
        ("the name".to_owned(), [x - 1., y - 1., 202., 22.]),
        ("the age".to_owned(), layout.age()),
        ("Done".to_owned(), layout.done()),
    ];
    for index in 0..Pet::kinds().len() {
        parts.push((format!("kind {index}"), layout.tile(index)));
    }
    for index in 0..most_variants() {
        parts.push((format!("variant {index}"), layout.variant(index)));
    }
    for index in 0..COLORS.len() {
        parts.push((format!("color {index}"), layout.swatch(index)));
    }
    parts
}

#[test]
fn everything_fits_the_smallest_screen_and_nothing_overlaps() {
    // The smallest a GUI is, and a few it is at other scales and windows.
    for (w, h) in [
        (320., 240.),
        (427., 240.),
        (640., 360.),
        (854., 480.),
        (341., 256.),
    ] {
        let layout = Layout::new(w, h);
        let parts = parts(&layout);
        let [middle, title] = layout.title();
        assert!(title >= 2. && (middle - w / 2.).abs() < 1., "{w} by {h}");
        for (i, (name, rect)) in parts.iter().enumerate() {
            let [x, y, width, height] = *rect;
            assert!(
                x >= 0. && y >= title + 10. && x + width <= w && y + height <= h,
                "{name} is off a screen {w} by {h}: {rect:?}"
            );
            for (other, second) in &parts[i + 1..] {
                assert!(!overlap(*rect, *second), "{name} and {other} on {w} by {h}");
            }
        }
        // The grid with its variants and the picture are side by side and as tall as one
        // another.
        let row = layout.variant(0);
        let picture = layout.preview();
        assert_eq!(layout.tile(0)[1], picture[1]);
        assert_eq!(row[1] + row[3], picture[1] + picture[3]);
    }
}

#[test]
fn kinds_are_one_of_each_animal_and_variants_its_coats() {
    let kinds = Pet::kinds();
    assert_eq!(kinds[0], Pet::None);
    // No kind twice, and every choice is a variant of one of them.
    for (index, kind) in kinds.iter().enumerate() {
        assert!(!kinds[..index].iter().any(|other| other.same_kind(*kind)));
        assert!(kind.variants().contains(kind));
        assert!(!kind.kind_label().is_empty());
    }
    let all: usize = kinds.iter().map(|kind| kind.variants().len()).sum();
    assert_eq!(all, Pet::choices().len());
    assert_eq!(Pet::Cat(Coat::Siamese).variants().len(), 4);
    assert_eq!(Pet::Rabbit(Fur::Toast).variants().len(), 8);
    assert_eq!(Pet::Parrot(Plumage::Grey).variants().len(), 5);
    assert_eq!(Pet::Parrot(Plumage::Grey).kind_label(), "Parrot");
    assert_eq!(Pet::Pig.kind_label(), "Pig");
    // The row under the grid is for a kind that has more than itself.
    assert!(Layout::variants(Pet::Pig).is_empty());
    assert!(Layout::variants(Pet::None).is_empty());
    assert_eq!(Layout::variants(Pet::Cat(Coat::Tabby)).len(), 4);
}

#[test]
fn pointer_finds_the_pet_and_the_color_under_it() {
    let layout = Layout::new(427., 240.);
    let middle = |[x, y, w, h]: [f32; 4]| [x + w / 2., y + h / 2.];
    let gold = Pet::Rabbit(Fur::Gold);
    for (index, kind) in Pet::kinds().into_iter().enumerate() {
        let [x, y, w, h] = layout.tile(index);
        // A kind's square picks the kind, and keeps the variant of it there already is.
        assert_eq!(
            layout.pet_at(middle(layout.tile(index)), Pet::None),
            Some(kind)
        );
        assert_eq!(layout.pet_at([x, y], Pet::Pig), Some(kind));
        let kept = if kind.same_kind(gold) { gold } else { kind };
        assert_eq!(layout.pet_at(middle(layout.tile(index)), gold), Some(kept));
        // Between two squares there is none.
        assert_eq!(layout.pet_at([x + w + 0.5, y + h + 0.5], Pet::None), None);
        assert_eq!(layout.color_at(middle(layout.tile(index))), None);
    }
    // The row under the grid picks among the chosen kind's variants, and is empty for a
    // kind that has none.
    for (index, fur) in Fur::ALL.into_iter().enumerate() {
        let at = middle(layout.variant(index));
        assert_eq!(layout.pet_at(at, gold), Some(Pet::Rabbit(fur)));
        assert_eq!(layout.pet_at(at, Pet::Cow), None);
        assert_eq!(layout.pet_at(at, Pet::None), None);
    }
    let fifth = middle(layout.variant(4));
    assert_eq!(layout.pet_at(fifth, Pet::Cat(Coat::Tabby)), None);
    assert_eq!(
        layout.pet_at(fifth, Pet::Parrot(Plumage::Red)),
        Some(Pet::Parrot(Plumage::Grey))
    );
    for (index, (code, ..)) in COLORS.iter().enumerate() {
        assert_eq!(layout.color_at(middle(layout.swatch(index))), Some(*code));
        assert_eq!(layout.pet_at(middle(layout.swatch(index)), gold), None);
    }
    assert_eq!(layout.pet_at(middle(layout.preview()), gold), None);
    assert_eq!(layout.color_at([0., 0.]), None);
}

#[test]
fn colors_are_the_ones_a_name_is_drawn_in() {
    // FontRenderer's sixteen, in its order, and each is a code `name_text` reads.
    let codes: String = COLORS.iter().map(|color| color.0).collect();
    assert_eq!(codes, "0123456789abcdef");
    for (code, [r, g, b], name) in COLORS {
        assert_eq!(
            crate::pet::name_text(&format!("&{code}Tom")),
            format!("\u{a7}{code}Tom")
        );
        // Each channel is off, two thirds on or full, and a bright color a third brighter.
        let digit = code.to_digit(16).unwrap();
        let bright = if digit >= 8 { 85 } else { 0 };
        let channel = |bit: u32| (if digit & bit != 0 { 170 } else { 0 }) + bright;
        let expected = if digit == 6 {
            [255, 170, 0]
        } else {
            [channel(4), channel(2), channel(1)]
        };
        assert_eq!([r, g, b].map(u32::from), expected, "{name}");
        assert!(!name.is_empty());
    }
}

#[test]
fn every_pet_has_a_model_to_show_grown_and_young() {
    let showcase = Showcase::default();
    let now = Instant::now();
    let side = Quat::from_rotation_y(-0.65);
    showcase.with(now, |entities, open| {
        assert_eq!(open, 0.);
        assert!(model(entities, Pet::None, false, side, now).is_none());
        for pet in &Pet::choices()[1..] {
            let grown = model(entities, *pet, false, side, now)
                .unwrap_or_else(|| panic!("{pet:?} has no model"));
            let young = model(entities, *pet, true, side, now)
                .unwrap_or_else(|| panic!("a young {pet:?} has no model"));
            // Every face is drawn, the ones turned away too, and nothing nearer before
            // something further: a face turned away is behind the one that faces the viewer.
            let point = |i: u32| Vec3::from_array(grown.vertices[i as usize].position);
            let mut last = f32::MIN;
            let (mut toward, mut away) = (0, 0);
            for q in grown.indices.as_chunks::<6>().0 {
                let normal = (point(q[1]) - point(q[0])).cross(point(q[2]) - point(q[0]));
                toward += usize::from(normal.z > 0.);
                away += usize::from(normal.z < 0.);
                let depth = q.iter().map(|&i| point(i).z).sum::<f32>() / 6.;
                assert!(depth >= last, "{pet:?}");
                last = depth;
            }
            assert_eq!(grown.indices.len(), grown.vertices.len() / 4 * 6, "{pet:?}");
            assert!(
                toward > 0 && away > 0,
                "{pet:?}: {toward} toward, {away} away"
            );
            // A young one is the smaller: none is taller than its elder.
            let height = |mesh: &Mesh| {
                let (least, most) = extent(mesh);
                most[1] - least[1]
            };
            assert!(height(&young) < height(&grown), "{pet:?}");
        }
    });
    // It turns as the screen stays open, and opens anew when it is opened again.
    let later = now + std::time::Duration::from_secs(2);
    showcase.with(later, |_, open| assert!((open - 2.).abs() < 1e-3));
    showcase.reset();
    showcase.with(later, |_, open| assert_eq!(open, 0.));
}

#[test]
fn model_fills_its_square_and_stands_on_its_feet() {
    let widths = [8; 256];
    let showcase = Showcase::default();
    let now = Instant::now();
    for scale in [1., 3.] {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: &widths,
        };
        let rect = [40., 60., 22., 22.];
        showcase.with(now, |entities, _| {
            for pet in [Pet::Cat(Coat::Tuxedo), Pet::Cow, Pet::Ghast, Pet::RedDragon] {
                let start = b.mesh.vertices.len();
                let mesh = model(entities, pet, false, Quat::IDENTITY, now).unwrap();
                fit(&mut b, mesh, rect);
                let drawn = &b.mesh.vertices[start..];
                let reach = |axis: usize| {
                    let at = drawn.iter().map(|v| v.position[axis] / scale);
                    (
                        at.clone().fold(f32::MAX, f32::min),
                        at.fold(f32::MIN, f32::max),
                    )
                };
                let ((left, right), (top, bottom)) = (reach(0), reach(1));
                // Inside the square, and touching two of its sides.
                assert!(
                    left >= 39.9 && right <= 62.1 && top >= 59.9 && bottom <= 82.1,
                    "{pet:?}"
                );
                let filled = (right - left).max(bottom - top);
                assert!((filled - 22.).abs() < 0.5, "{pet:?} fills {filled}");
                assert!(drawn.iter().all(|v| v.position[2] == 0.));
            }
            // At a set size, a block is that many pixels and its feet are where they are put.
            let start = b.mesh.vertices.len();
            let mesh = model(entities, Pet::Pig, false, Quat::IDENTITY, now).unwrap();
            let (least, most) = extent(&mesh);
            add(&mut b, mesh, [100., 200.], 40.);
            let lowest = b.mesh.vertices[start..]
                .iter()
                .map(|v| v.position[1] / scale)
                .fold(f32::MIN, f32::max);
            assert!((lowest - (200. - least[1] * 40.)).abs() < 0.01);
            let across = b.mesh.vertices[start..]
                .iter()
                .map(|v| v.position[0] / scale)
                .fold(f32::MIN, f32::max);
            assert!((across - (100. + most[0] * 40.)).abs() < 0.01);
        });
    }
}

#[test]
fn screen_draws_the_chosen_pet_under_its_name() {
    let widths = [8; 256];
    let showcase = Showcase::default();
    let layout = Layout::new(427., 240.);
    let models = |pet, name: &str| {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        draw(&mut b, &layout, &showcase, (pet, false), name, [0.; 2]);
        // A model's faces are a mob's skin (mode 3) or a texture layer of its own (15).
        let [x, y, w, h] = layout.preview().map(|v| v * 2.);
        b.mesh
            .vertices
            .iter()
            .filter(|v| matches!(v.mode, 3. | 15.))
            .filter(|v| {
                let [px, py, _] = v.position;
                px >= x && px <= x + w && py >= y && py <= y + h
            })
            .count()
    };
    // With no pet the picture is empty; with one, it is in it.
    assert_eq!(models(Pet::None, "Tom"), 0);
    for pet in [Pet::Cat(Coat::Siamese), Pet::Sheep, Pet::EnderDragon] {
        assert!(models(pet, "") > 20, "{pet:?}");
    }
    // The note names what the pointer is on, and says nothing elsewhere.
    let note = |mouse: [f32; 2]| {
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: 2.,
            glyph_widths: &widths,
        };
        draw_note(&mut b, &layout, Pet::Rabbit(Fur::Gold), mouse, [427., 240.]);
        b.mesh.vertices.len()
    };
    let [x, y, ..] = layout.tile(3);
    assert!(note([x + 5., y + 5.]) > 0);
    let [x, y, ..] = layout.swatch(6);
    assert!(note([x + 5., y + 5.]) > 0);
    // A variant of the chosen kind has a note of its own.
    let [x, y, ..] = layout.variant(2);
    assert!(note([x + 5., y + 5.]) > 0);
    assert_eq!(note([1., 1.]), 0);
}

/// The chicken as the screen shows it: its wings beat, as the parrots' and the dragons' do,
/// and its feet are under it. A foot is the underside of the box a leg is, seen through the
/// box's clear top, so it is there only if the faces turned away are drawn.
#[test]
fn the_chicken_beats_its_wings_and_shows_its_feet() {
    let showcase = Showcase::default();
    let start = Instant::now();
    // As the screen looks at it: from the side, and a little from above.
    let view = Quat::from_rotation_x(12_f32.to_radians()) * Quat::from_rotation_y(-0.65);
    let at = |seconds: f32| start + std::time::Duration::from_secs_f32(seconds);
    // The screen opens, and its pets are made: their wings beat from then.
    showcase.with(start, |_, _| ());
    // Ten beats on, and then a quarter and three quarters of a beat after that: the wings
    // are half spread, spread wide and folded.
    let beat = std::f32::consts::TAU / 40.;
    let frames: Vec<Mesh> = [10. * beat, 10.25 * beat, 10.75 * beat]
        .into_iter()
        .map(|seconds| {
            let now = at(seconds);
            showcase.with(now, |entities, _| {
                model(entities, Pet::Chicken, false, view, now).expect("a chicken")
            })
        })
        .collect();
    // ModelChicken's eight boxes, every face of each.
    for frame in &frames {
        assert_eq!(frame.vertices.len(), 8 * 24);
        assert_eq!(frame.indices.len(), 8 * 36);
    }
    // The wings are its last two boxes; the rest of it stands still.
    let moved = |a: &Mesh, b: &Mesh, vertices: std::ops::Range<usize>| {
        vertices
            .map(|i| {
                (Vec3::from_array(a.vertices[i].position)
                    - Vec3::from_array(b.vertices[i].position))
                .length()
            })
            .fold(0., f32::max)
    };
    let wings = 6 * 24..8 * 24;
    assert!(moved(&frames[0], &frames[1], wings.clone()) > 0.1);
    assert!(moved(&frames[0], &frames[2], wings.clone()) > 0.1);
    assert!(moved(&frames[1], &frames[2], wings.clone()) > 0.2);
    assert!(moved(&frames[0], &frames[2], 0..4 * 24) < 1e-4);

    // Its feet: the undersides of the two legs (the fifth and sixth boxes), the lowest faces
    // of it as it stands. They are drawn, though they are turned away from the viewer.
    let now = at(10. * beat);
    let level = showcase.with(now, |entities, _| {
        model(entities, Pet::Chicken, false, Quat::IDENTITY, now).expect("a chicken")
    });
    let lowest = level
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MAX, f32::min);
    let mut feet: Vec<[u32; 6]> = level
        .indices
        .as_chunks::<6>()
        .0
        .iter()
        .filter(|q| {
            q.iter()
                .all(|&i| (level.vertices[i as usize].position[1] - lowest).abs() < 1e-3)
        })
        .copied()
        .collect();
    assert_eq!(feet.len(), 2, "one foot under each leg");
    let frame = &frames[0];
    let point = |i: u32| Vec3::from_array(frame.vertices[i as usize].position);
    for foot in &mut feet {
        assert!(
            foot.iter()
                .all(|&i| (4 * 24..6 * 24).contains(&(i as usize)))
        );
        // The same face in the screen's view.
        let drawn = frame
            .indices
            .as_chunks::<6>()
            .0
            .iter()
            .find(|q| *q == foot)
            .expect("the foot is drawn");
        let normal = (point(drawn[1]) - point(drawn[0])).cross(point(drawn[2]) - point(drawn[0]));
        assert!(normal.z < 0., "a foot faces down, away from the viewer");
    }
}
