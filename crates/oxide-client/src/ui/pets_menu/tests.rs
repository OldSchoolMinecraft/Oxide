use super::*;
use crate::pet::{Coat, parrot::Plumage, rabbit::Fur};
use glam::Vec3;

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
    assert_eq!(Pet::Cat(Coat::Siamese).variants().len(), 5);
    assert_eq!(Pet::Rabbit(Fur::Toast).variants().len(), 8);
    assert_eq!(Pet::Parrot(Plumage::Grey).variants().len(), 5);
    assert_eq!(Pet::Parrot(Plumage::Grey).kind_label(), "Parrot");
    assert_eq!(Pet::Pig.kind_label(), "Pig");
    // The row under the grid is for a kind that has more than itself.
    assert!(Layout::variants(Pet::Pig).is_empty());
    assert!(Layout::variants(Pet::None).is_empty());
    assert_eq!(Layout::variants(Pet::Cat(Coat::Tabby)).len(), 5);
}

/// The dogs have no row under the grid, however many there are: they are chosen on a
/// screen of their own (`dogs`).
#[test]
fn a_dog_has_no_row_of_variants() {
    assert!(Layout::variants(Pet::Dog(1)).is_empty());
    assert!(Layout::variants(Pet::Dog(77)).is_empty());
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
    // The cats' fifth is Mr Chonks; they have no sixth.
    let fifth = middle(layout.variant(4));
    assert_eq!(
        layout.pet_at(fifth, Pet::Cat(Coat::Tabby)),
        Some(Pet::Cat(Coat::Chonks))
    );
    assert_eq!(
        layout.pet_at(middle(layout.variant(5)), Pet::Cat(Coat::Tabby)),
        None
    );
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
            // Faces turned toward the viewer are drawn, and ones turned away too. The mesh's
            // own corners come first, and after them those of the faces that were cut.
            let point = |i: u32| Vec3::from_array(grown.vertices[i as usize].position);
            let (mut toward, mut away) = (0, 0);
            assert_eq!(grown.indices.len() % 3, 0, "{pet:?}");
            for triangle in grown.indices.as_chunks::<3>().0 {
                let [a, b, c] = triangle.map(point);
                let normal = (b - a).cross(c - a);
                toward += usize::from(normal.z > 0.);
                away += usize::from(normal.z < 0.);
            }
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

/// The chicken as the screen shows it: it stands with its wings folded, and its feet are
/// under it. A foot is the underside of the box a leg is, seen through the box's clear top,
/// so it is there only if the faces turned away are drawn.
#[test]
fn the_chicken_stands_with_folded_wings_and_shows_its_feet() {
    let showcase = Showcase::default();
    let start = Instant::now();
    // As the screen looks at it: from the side, and a little from above.
    let view = Quat::from_rotation_x(12_f32.to_radians()) * Quat::from_rotation_y(-0.65);
    let at = |seconds: f32| start + std::time::Duration::from_secs_f32(seconds);
    showcase.with(start, |_, _| ());
    let frames: Vec<Mesh> = [0.02, 0.61, 1.37, 2.]
        .into_iter()
        .map(|seconds| {
            let now = at(seconds);
            showcase.with(now, |entities, _| {
                model(entities, Pet::Chicken, false, view, now).expect("a chicken")
            })
        })
        .collect();
    // ModelChicken's eight boxes are the mesh's own corners, before those of the faces that
    // were cut, and none of them moves: the wings, its last two boxes, lie against its sides.
    for frame in &frames {
        assert!(frame.vertices.len() >= 8 * 24);
        for (a, b) in frame.vertices[..8 * 24].iter().zip(&frames[0].vertices) {
            assert_eq!(a.position, b.position);
        }
    }
    // Folded, a wing is a box an inch thick against the body: no wider across than that,
    // where spread it would stand out four.
    let now = at(0.5);
    let level = showcase.with(now, |entities, _| {
        model(entities, Pet::Chicken, false, Quat::IDENTITY, now).expect("a chicken")
    });
    for wing in [6, 7] {
        let across = level.vertices[wing * 24..wing * 24 + 24]
            .iter()
            .map(|v| v.position[0]);
        let width = across.clone().fold(f32::MIN, f32::max) - across.fold(f32::MAX, f32::min);
        assert!((width - 1. / 16.).abs() < 1e-4, "a wing is {width} across");
    }

    // Its feet: the undersides of the two legs (the fifth and sixth boxes), three pixels
    // square each, the lowest of it as it stands. All of each is drawn, in however many
    // parts, though it is turned away from the viewer.
    let lowest = level.vertices[..8 * 24]
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MAX, f32::min);
    let frame = &frames[0];
    let point = |i: u32| Vec3::from_array(frame.vertices[i as usize].position);
    for leg in [4, 5] {
        // The leg's corners that are on the ground, as the screen's view has them.
        let ground: Vec<Vec3> = (leg * 24..leg * 24 + 24)
            .filter(|&i| (level.vertices[i].position[1] - lowest).abs() < 1e-4)
            .map(|i| point(i as u32))
            .collect();
        assert_eq!(ground.len(), 12, "four corners, each of three faces");
        let least = ground.iter().copied().fold(Vec3::MAX, Vec3::min) - 1e-4;
        let most = ground.iter().copied().fold(Vec3::MIN, Vec3::max) + 1e-4;
        // The plane the foot is in: the ground, turned as the view turns it.
        let down = view * Vec3::NEG_Y;
        let height = down.dot(ground[0]);
        let mut drawn = 0.;
        for triangle in frame.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(point);
            let on_foot = [a, b, c].iter().all(|p| {
                (down.dot(*p) - height).abs() < 1e-4 && p.cmpge(least).all() && p.cmple(most).all()
            });
            let normal = (b - a).cross(c - a);
            if on_foot {
                assert!(normal.z < 0., "a foot faces down, away from the viewer");
                drawn += normal.length() / 2.;
            }
        }
        let foot = (3_f32 / 16.).powi(2);
        assert!((drawn - foot).abs() < 1e-4, "{drawn} of a foot of {foot}");
    }
}

/// Of a grid of places across a model's picture, how many it covers and at how many of those
/// the face drawn last is not the nearest there: what a depth buffer would show otherwise.
fn wrong_places(mesh: &Mesh) -> (usize, usize) {
    use glam::Vec2;
    const GRID: usize = 96;
    let point = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position);
    let triangles: Vec<[Vec3; 3]> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(point))
        .collect();
    let (least, most) = extent(mesh);
    let (mut covered, mut wrong) = (0, 0);
    for row in 0..GRID {
        for column in 0..GRID {
            let along = |axis: usize, step: usize| {
                least[axis] + (most[axis] - least[axis]) * (step as f32 + 0.5) / GRID as f32
            };
            let at = Vec2::new(along(0, column), along(1, row));
            let (mut nearest, mut last) = (f32::MIN, None);
            for [a, b, c] in &triangles {
                let (ab, ac) = ((*b - *a).truncate(), (*c - *a).truncate());
                let twice = ab.perp_dot(ac);
                if twice.abs() < 1e-9 {
                    continue;
                }
                let from = at - a.truncate();
                let (u, v) = (from.perp_dot(ac) / twice, ab.perp_dot(from) / twice);
                // Inside it, and not on an edge it shares with its neighbor.
                if u < 1e-3 || v < 1e-3 || u + v > 1. - 1e-3 {
                    continue;
                }
                let depth = a.z + u * (b.z - a.z) + v * (c.z - a.z);
                nearest = nearest.max(depth);
                last = Some(depth);
            }
            if let Some(depth) = last {
                covered += 1;
                wrong += usize::from(nearest - depth > 2e-3);
            }
        }
    }
    (covered, wrong)
}

/// Every pet, grown and young, from the side the grid shows it and all the way round as the
/// chosen one turns: at every place the face drawn last is the nearest one there, as a depth
/// buffer would have it. Sorting the faces by their middles, as the screen once did, gets
/// places wrong on every one of them.
#[test]
fn every_pet_is_drawn_nearest_face_last_from_every_side() {
    let showcase = Showcase::default();
    let now = Instant::now();
    let mut views = vec![Quat::from_rotation_x(14_f32.to_radians()) * Quat::from_rotation_y(-0.65)];
    views.extend((0..16).map(|step| {
        Quat::from_rotation_x(12_f32.to_radians())
            * Quat::from_rotation_y(step as f32 * std::f32::consts::TAU / 16. + 0.1)
    }));
    let mut most_parts = 0;
    showcase.with(now, |entities, _| {
        for (index, pet) in Pet::choices().iter().enumerate().skip(1) {
            for young in [false, true] {
                let mut by_middles = 0;
                for view in &views {
                    let mesh = model(entities, *pet, young, *view, now).expect("a model");
                    let (places, wrong) = wrong_places(&mesh);
                    assert!(places > 200, "{pet:?} covers {places} places");
                    assert_eq!(wrong, 0, "{pet:?} (young: {young}) of {places} places");
                    most_parts = most_parts.max(mesh.indices.len() / 3);
                    // What sorting the faces by their middles draws.
                    let entity = &entities.tracked[&id(index, young)];
                    let raw = crate::entity_mesh::showcase(entity, now, *view);
                    let depth = |i: u32| raw.vertices[i as usize].position[2];
                    let mut quads: Vec<[u32; 6]> = raw.indices.as_chunks::<6>().0.to_vec();
                    quads.sort_by(|a, b| {
                        let middle = |q: &[u32; 6]| q.iter().map(|&i| depth(i)).sum::<f32>();
                        middle(a).total_cmp(&middle(b))
                    });
                    let sorted = Mesh {
                        indices: quads.into_iter().flatten().collect(),
                        ..raw
                    };
                    by_middles += wrong_places(&sorted).1;
                }
                assert!(by_middles > 0, "{pet:?} (young: {young})");
            }
        }
    });
    // Cutting the faces where they cross leaves a model a few times its triangles, no more.
    assert!(most_parts < 6000, "{most_parts} triangles");
    println!("the most triangles a model is drawn in: {most_parts}");
}

/// A whole screen's models are put in order in a small part of a frame.
#[test]
fn ordering_every_model_is_quick() {
    let showcase = Showcase::default();
    let now = Instant::now();
    let view = Quat::from_rotation_x(14_f32.to_radians()) * Quat::from_rotation_y(-0.65);
    showcase.with(now, |entities, _| {
        let started = Instant::now();
        let mut triangles = 0;
        for pet in &Pet::choices()[1..] {
            triangles += model(entities, *pet, false, view, now)
                .unwrap()
                .indices
                .len()
                / 3;
        }
        let took = started.elapsed();
        println!("{triangles} triangles of every pet in {took:?}");
        // Every choice at once is more than the screen ever shows. A debug build is slow.
        assert!(took.as_millis() < 250, "{took:?}");
    });
}
