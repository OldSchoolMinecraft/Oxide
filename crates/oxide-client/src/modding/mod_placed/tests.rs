use super::*;
use crate::modding::mod_events::PlayerView;
use crate::modding::mod_ui::Filter;

const QUAD: Quad = [
    ([0., 0., 0.], [0., 0.]),
    ([1., 0., 0.], [1., 0.]),
    ([1., 1., 0.], [1., 1.]),
    ([0., 1., 0.], [0., 1.]),
];

fn part(image: Option<u32>) -> Part {
    Part {
        image: image.map(|texture| Image {
            texture,
            filter: Filter::Nearest,
        }),
        quads: vec![QUAD],
        goals: Vec::new(),
        shown: [f32::MIN, f32::MAX],
        track: Vec::new(),
    }
}

fn view(feet: [f64; 3], now: f64) -> HostView {
    HostView {
        in_world: true,
        now,
        player: PlayerView {
            position: feet,
            ..PlayerView::default()
        },
        ..HostView::default()
    }
}

fn stand(things: &mut Things, shape: &Arc<Shape>, x: f64) -> Name {
    let mut placed = Placed::new(What::Shape(shape.clone()), [x, 0., 0., x, 0., 0.]);
    placed.reach = Some(24.);
    things.place(placed).unwrap()
}

#[test]
fn things_are_sent_again_only_when_one_changed() {
    let mut things = Things::default();
    let shape = things.shape(&[part(Some(1)), part(Some(1)), part(None)]);
    let shape = shape.unwrap();
    assert_eq!(shape.parts.len(), 2, "parts on one image are one draw");
    let names: Vec<Name> = (0..3)
        .map(|n| stand(&mut things, &shape, f64::from(n)))
        .collect();
    let look = |things: &mut Things, x: f64, now: f64| {
        let view = view([x, 0., 0.], now);
        things.look(&view, DVec3::new(x, 1.62, 0.));
        things.standing.version
    };
    let first = look(&mut things, 0., 1.);
    assert_eq!(things.standing.groups.len(), 1);
    assert_eq!(things.standing.groups[0].instances, 0..3);
    // Frames go by and the player walks: nothing to send.
    for frame in 0..100 {
        assert_eq!(
            look(&mut things, f64::from(frame) * 0.1, 1. + f64::from(frame)),
            first
        );
    }
    // One out of reach, one hidden, one taken away.
    assert_ne!(look(&mut things, 25.5, 101.), first);
    assert_eq!(things.standing.instances.len(), 1);
    look(&mut things, 0., 101.);
    assert!(things.change(names[0], |placed| placed.shown = false));
    assert!(things.remove(names[1]));
    look(&mut things, 0., 101.);
    assert_eq!(things.standing.instances.len(), 1);
    // What was taken away is gone, though another thing has its slot.
    let again = stand(&mut things, &shape, 5.);
    assert_eq!(again.slot, names[1].slot);
    assert!(!things.change(names[1], |_| {}) && !things.remove(names[1]));
    assert!(things.get(names[1]).is_none() && things.get(again).is_some());
    // Far off, and late: the numbers the card is given stay small.
    look(&mut things, 0., 5_000.);
    let mut placed = Placed::new(What::Shape(shape.clone()), [1e7, 0., 0., 1e7, 0., 0.]);
    placed.moved = (5_000., 0.05);
    things.place(placed);
    look(&mut things, 1e7, 5_000.);
    let seen = things.seen(DVec3::new(1e7, 1.62, 0.), 5_000.02).unwrap();
    assert_eq!(seen.standing.instances.len(), 1);
    assert!(seen.anchor.iter().all(|n| n.abs() < 2.) && (seen.clock - 0.02).abs() < 1e-4);
    assert_eq!(seen.standing.instances[0].to[3], 20.);
}

#[test]
fn a_mods_shapes_have_only_so_many_quads_at_once() {
    let things = Things::default();
    let many = Part {
        quads: vec![QUAD; MAX_QUADS / 2],
        ..part(None)
    };
    let one = things.shape(std::slice::from_ref(&many)).unwrap();
    let _two = things.shape(std::slice::from_ref(&many)).unwrap();
    assert!(things.shape(&[part(None)]).is_none());
    drop(one);
    assert!(things.shape(&[part(None)]).is_some());
}

#[test]
fn a_part_follows_its_track_and_a_thing_glides() {
    let mut moving = part(None);
    moving.track = vec![[0., 0., 0., 0.], [0.5, 0., 1., 0.], [1., 0., 0., 0.]];
    let things = Things::default();
    let shape = things.shape(&[moving]).unwrap();
    let track = &shape.vertices[0].track;
    for (phase, height) in [
        (-1., 0.),
        (0., 0.),
        (0.25, 0.5),
        (0.5, 1.),
        (0.75, 0.5),
        (1., 0.),
        (9., 0.),
    ] {
        assert_eq!(along(track, phase), Vec3::Y * height, "{phase}");
    }
    let mut goal = QUAD;
    goal[2] = ([1., 3., 0.], [1., 0.5]);
    let filling = Part {
        goals: vec![goal],
        ..part(None)
    };
    let shape = things.shape(&[filling]).unwrap();
    assert_eq!(along(&shape.vertices[2].track, 0.25), Vec3::Y * 0.5);
    assert_eq!(along(&shape.vertices[0].track, 0.25), Vec3::ZERO);
    assert_eq!(shape.vertices[2].uv_goal, [1., 0.5]);

    let mut placed = Placed::new(What::Line, [0., 0., 0., 1., 0., 0.]);
    placed.to = [2., 0., 0., 1., 4., 0.];
    placed.moved = (10., 0.05);
    assert_eq!(placed.at(9.), placed.from);
    assert!((placed.at(10.025)[0] - 1.).abs() < 1e-9 && (placed.at(10.025)[4] - 2.).abs() < 1e-9);
    assert_eq!(placed.at(11.), placed.to);
}

#[test]
fn a_light_is_dimmed_as_a_drawn_shapes_is() {
    assert_eq!(lit(0xFF8040, 1.), 0xFF8040);
    assert_eq!(lit(0xFF8040, 0.5), 0x7F4020);
}

#[test]
fn quads_are_free_once_taken_away_though_last_drawn() {
    let mut things = Things::default();
    let many = Part {
        quads: vec![QUAD; MAX_QUADS],
        ..part(None)
    };
    let shape = things.shape(std::slice::from_ref(&many)).unwrap();
    let name = stand(&mut things, &shape, 0.);
    drop(shape);
    things.look(&view([0.; 3], 1.), DVec3::ZERO);
    let seen = things.seen(DVec3::ZERO, 1.).unwrap();
    assert!(things.shape(&[part(None)]).is_none());
    things.remove(name);
    assert!(things.shape(&[many]).is_some());
    // The frame that has it can still draw it.
    assert_eq!(seen.standing.groups[0].shape.vertices.len(), MAX_QUADS * 4);
}

#[test]
fn a_box_is_drawn_whichever_way_its_corners_are_given() {
    let image = Image {
        texture: 1,
        filter: Filter::Nearest,
    };
    let drawn = |corners: [f64; 6]| {
        let mut things = Things::default();
        things.place(Placed::new(What::Box(Some(image)), corners));
        things.look(&view([0.; 3], 0.), DVec3::ZERO);
        let mut list = WorldList::default();
        list.begin(Some(crate::modding::mod_events::CameraView {
            matrix: glam::Mat4::perspective_rh(1.2, 1.5, 0.05, 100.),
            eye: DVec3::ZERO,
        }));
        things.list(0., &mut list);
        list.vertices
    };
    let forth = drawn([0., 0., 0., 2.5, 0.5, 0.5]);
    assert_eq!(forth.len(), 3 * 24, "a piece a block and the rest");
    assert_eq!(forth, drawn([2.5, 0.5, 0.5, 0., 0., 0.]));
}
