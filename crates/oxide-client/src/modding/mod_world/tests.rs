use super::*;
use crate::modding::mod_ui::Filter;

fn camera() -> CameraView {
    // Looking along +X from far from the origin, where a float holds no part of a block.
    let eye = DVec3::new(20_000_000.25, 70., -5.5);
    CameraView {
        matrix: glam::Mat4::perspective_rh(1.2, 1.5, 1000., 0.05)
            * glam::Mat4::look_to_rh(Vec3::ZERO, Vec3::X, Vec3::Y),
        eye,
    }
}

fn plain(alpha: f32, through: bool) -> Look {
    Look {
        rgb: 0x804020,
        alpha,
        through,
    }
}

#[test]
fn places_are_kept_about_the_eye() {
    let mut list = WorldList::default();
    list.begin(Some(camera()));
    let at = camera().eye + DVec3::new(10., 0.125, 0.);
    list.cuboid(at, at + DVec3::ONE, None, plain(1., false));
    assert_eq!(list.vertices.len(), 6 * 4);
    let low = list
        .vertices
        .iter()
        .map(|v| Vec3::from(v.position))
        .reduce(Vec3::min);
    assert_eq!(low, Some(Vec3::new(10., 0.125, 0.)));
    assert!(
        list.vertices
            .iter()
            .all(|v| v.color == [0x80, 0x40, 0x20, 255])
    );
    // The next frame starts empty.
    list.begin(Some(camera()));
    assert!(list.vertices.is_empty() && list.batches.is_empty());
}

#[test]
fn lines_and_pictures_face_the_camera() {
    let mut list = WorldList::default();
    list.begin(Some(camera()));
    let eye = camera().eye;
    list.line(
        eye + DVec3::new(10., -1., 0.),
        eye + DVec3::new(10., 1., 0.),
        0.5,
        plain(1., false),
    );
    // Upright and ahead: as wide as was asked, across the sight.
    let z: Vec<f32> = list.vertices.iter().map(|v| v.position[2]).collect();
    assert!(z.iter().all(|z| (z.abs() - 0.25).abs() < 1e-5), "{z:?}");
    list.begin(Some(camera()));
    list.billboard(
        Image {
            texture: 5,
            filter: Filter::Nearest,
        },
        eye + DVec3::new(10., 0., 0.),
        [2., 4.],
        [0., 0., 1., 1.],
        plain(1., false),
    );
    // Looking east, the right of the screen is south.
    let bottom_left = &list.vertices[0];
    assert!(Vec3::from(bottom_left.position).abs_diff_eq(Vec3::new(10., -2., -1.), 1e-4));
    assert_eq!(bottom_left.uv, [0., 1.]);
    // An edge of a box is a line: twelve of them.
    list.begin(Some(camera()));
    list.cuboid(eye, eye + DVec3::ONE, Some(0.1), plain(1., false));
    assert_eq!(list.vertices.len(), 12 * 4);
}

#[test]
fn what_is_solid_clear_or_seen_through_walls_is_drawn_in_its_own_turn() {
    let (mut one, mut two) = (WorldList::default(), WorldList::default());
    let eye = camera().eye;
    for list in [&mut one, &mut two] {
        list.begin(Some(camera()));
        for look in [plain(1., true), plain(0.5, false), plain(1., false)] {
            list.line(eye + DVec3::X, eye + DVec3::Y, 0.1, look);
        }
    }
    let mut whole = WorldComposite::default();
    whole.append(&one);
    whole.append(&two);
    let passes: Vec<Pass> = whole.batches.iter().map(|batch| batch.pass).collect();
    assert_eq!(
        passes,
        [
            Pass::Solid,
            Pass::Solid,
            Pass::Clear,
            Pass::Clear,
            Pass::Through,
            Pass::Through
        ]
    );
    // Every index is of a vertex there is, and each batch has its own.
    assert_eq!(whole.indices.len(), 6 * 6);
    assert!(
        whole
            .indices
            .iter()
            .all(|at| (*at as usize) < whole.vertices.len())
    );
    let mut covered: Vec<u32> = whole
        .batches
        .iter()
        .flat_map(|batch| batch.indices.clone())
        .collect();
    covered.sort_unstable();
    assert!(covered.into_iter().eq(0..36));
}

#[test]
fn nothing_endless_or_out_of_reach_is_drawn() {
    let mut list = WorldList::default();
    list.begin(Some(camera()));
    let eye = camera().eye;
    for far in [f64::NAN, f64::INFINITY, 1e300, 5000.] {
        list.line(eye, eye + DVec3::X * far, 0.1, plain(1., false));
    }
    list.line(eye, eye + DVec3::X, f32::NAN, plain(1., false));
    list.line(eye, eye + DVec3::X, 0.1, plain(f32::NAN, false));
    assert!(list.vertices.is_empty());
    for _ in 0..MAX_WORLD_VERTICES {
        list.line(eye, eye + DVec3::X, 0.1, plain(1., false));
    }
    assert!(list.overflowed && list.vertices.len() <= MAX_WORLD_VERTICES);
}
