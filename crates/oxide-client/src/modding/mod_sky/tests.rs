use super::*;

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

/// The centre of the quad a mesh's `index`th sprite is, as a direction.
fn centre(mesh: &Mesh, index: usize) -> Vec3 {
    let corners = &mesh.vertices[index * 4..index * 4 + 4];
    (corners
        .iter()
        .map(|vertex| Vec3::from_array(vertex.position))
        .sum::<Vec3>()
        / 4.)
        .normalize()
}

fn sprite(place: Place) -> Sprite {
    Sprite {
        place,
        width: 10.,
        height: 10.,
        rotation: 0.,
        toward: None,
        texture: Texture::Dot,
        color: [1.; 4],
        solid: false,
        phase: None,
        dark: 0.,
        round: false,
        mask: None,
    }
}

#[test]
fn without_a_latitude_the_stars_turn_as_the_games_sun_does() {
    // RenderGlobal.renderSky: the sun starts overhead and is turned about X by the
    // celestial angle. A place on the equator at right ascension 0 goes with it.
    for degrees in [0., 37., 90., 180., 282.4] {
        let angle = f32::to_radians(degrees);
        let sun = Vec3::new(0., angle.cos(), angle.sin());
        assert!(
            close(rotation(0., degrees) * equatorial(0., 0.), sun),
            "{degrees}"
        );
    }
    // The pole lies on the horizon at -X, and nothing moves it.
    assert!(close(rotation(0., 123.) * Vec3::Z, Vec3::NEG_X));
    // It is a turn and nothing else.
    let turn = rotation(41., 200.);
    assert!((turn.determinant() - 1.).abs() < 1e-5);
    assert!(close(turn * turn.transpose() * Vec3::ONE, Vec3::ONE));
}

#[test]
fn a_latitude_raises_the_pole_and_lowers_the_noon_sun() {
    let turn = rotation(35., 80.);
    let pole = turn * Vec3::Z;
    assert!((pole.y.asin().to_degrees() - 35.).abs() < 1e-3 && pole.x < 0. && pole.z.abs() < 1e-5);
    // On the meridian (its right ascension is the sidereal time) a star of declination 10
    // stands 90 - 35 + 10 degrees up, due south: +X.
    let star = turn * equatorial(80., 10.);
    assert!((star.y.asin().to_degrees() - 65.).abs() < 1e-3 && star.x > 0. && star.z.abs() < 1e-5);
    // A quarter of a turn earlier it is in the east, where the game's sun rises: -Z.
    let rising = rotation(35., 80. - 90.) * equatorial(80., 0.);
    assert!(close(rising, Vec3::NEG_Z), "{rising}");
}

#[test]
fn fixed_stars_and_lines_are_built_in_their_own_frame() {
    let sky = SkySpec {
        stars: Some(vec![
            Star {
                ra: 101.29,
                dec: -16.72,
                size: 1.4,
                color: [0.8, 0.9, 1.],
            },
            Star {
                ra: 0.,
                dec: 90.,
                size: 0.4,
                color: [1.; 3],
            },
        ]),
        haze: Vec::new(),
        lines: vec![[10., 0., 30., 0.], [5., 5., 5., 5.]],
    };
    let mesh = sky.mesh();
    // One line (the other has no length) and two stars, four corners each.
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (12, 18));
    assert!(mesh.vertices[..4].iter().all(|v| v.tile == LINE | FIXED));
    assert!(mesh.vertices[4..].iter().all(|v| v.tile == 7 | FIXED));
    // The line stops short of both its ends, on the equator.
    let (start, end) = (
        Vec3::from_array(mesh.vertices[0].position).normalize(),
        Vec3::from_array(mesh.vertices[2].position).normalize(),
    );
    let along = |place: Vec3| place.y.atan2(place.x).to_degrees();
    assert!((along(start) - 10.7).abs() < 0.05 && (along(end) - 29.3).abs() < 0.05);
    // Sirius where it is, as wide as it was asked to be, and each star with its own seed.
    assert!(close(centre(&mesh, 1), equatorial(101.29, -16.72)));
    let width = Vec3::from_array(mesh.vertices[4].position)
        .angle_between(Vec3::from_array(mesh.vertices[5].position))
        .to_degrees();
    assert!((width - 1.4).abs() < 0.01, "{width}");
    assert_eq!(mesh.vertices[4].tint, [0.8, 0.9, 1.]);
    assert_ne!(
        mesh.vertices[4].position_low[0],
        mesh.vertices[8].position_low[0]
    );
    // A star at the pole has a basis all the same.
    assert!(
        mesh.vertices[8..]
            .iter()
            .all(|v| v.position.iter().all(|p| p.is_finite()))
    );
    // No stars of the mod's own: the game's stay, and only the lines are built.
    let lines = SkySpec {
        stars: None,
        haze: vec![Star {
            ra: 266.4,
            dec: -28.9,
            size: 12.,
            color: [0.05; 3],
        }],
        lines: vec![[10., 0., 30., 0.]],
    };
    let mesh = lines.mesh();
    assert_eq!(mesh.vertices.len(), 8);
    assert!(
        mesh.vertices[4..]
            .iter()
            .all(|v| v.tile == 7 | FIXED && v.position_low[0] < 0.)
    );
}

#[test]
fn sprites_are_placed_turned_and_masked() {
    let turn = rotation(30., 50.);
    let mut frame = SkyFrame {
        latitude: 30.,
        sidereal: Some(50.),
        ..SkyFrame::default()
    };
    assert_eq!(frame.rotation(999.), turn);
    assert_eq!(SkyFrame::default().rotation(77.), rotation(0., 77.));
    // Among the stars, and by the world's axes.
    let star = sprite(Place::Equatorial(120., 20.));
    let zenith = sprite(Place::Horizon(Vec3::new(0., 5., 0.)));
    // A trail that points east along the equator: its head is at its place.
    let trail = Sprite {
        texture: Texture::Streak,
        toward: Some(Place::Equatorial(130., 0.)),
        ..sprite(Place::Equatorial(120., 0.))
    };
    // The sun with the moon half across it, and a waning moon.
    let sun = Sprite {
        texture: Texture::Game(7),
        mask: Some(Mask {
            place: Place::Equatorial(202.5, 0.),
            size: 5.,
            round: true,
        }),
        ..sprite(Place::Equatorial(200., 0.))
    };
    let moon = Sprite {
        texture: Texture::Tile(137),
        phase: Some((1.6, 0.25)),
        dark: 0.2,
        solid: true,
        round: true,
        ..sprite(Place::Equatorial(20., 0.))
    };
    // Nothing across is nothing drawn.
    let none = Sprite {
        width: 0.,
        ..sprite(Place::Equatorial(0., 0.))
    };
    frame.sprites = vec![star, zenith, trail, sun, moon, none];
    let mesh = frame.mesh(turn);
    assert_eq!((mesh.vertices.len(), mesh.indices.len()), (20, 30));
    assert!(close(centre(&mesh, 0), turn * equatorial(120., 20.)));
    assert!(close(centre(&mesh, 1), Vec3::Y));
    // A sprite among the stars has its top toward their pole.
    let up =
        Vec3::from_array(mesh.vertices[3].position) - Vec3::from_array(mesh.vertices[0].position);
    let pole = turn * Vec3::Z;
    let north = pole - centre(&mesh, 0) * pole.dot(centre(&mesh, 0));
    assert!(up.normalize().dot(north.normalize()) > 0.999);
    // The trail's leading edge is at its place and the rest lies behind, to the west.
    let head = (Vec3::from_array(mesh.vertices[9].position)
        + Vec3::from_array(mesh.vertices[10].position))
    .normalize();
    assert!(close(head, turn * equatorial(120., 0.)), "{head}");
    assert!(close(centre(&mesh, 2), turn * equatorial(115., 0.)));
    assert_eq!(mesh.vertices[8].tile & 15, 3);
    // The mask, in the sun's own measure: to its left as the eye sees it (right ascension
    // grows eastward, which is leftward looking south), half its width across.
    let masked = &mesh.vertices[12];
    assert_eq!(masked.tile, 4 | 7 << 8 | MASK_ROUND);
    let [x, y, half_width] = masked.position_low;
    assert!((x + 0.5).abs() < 0.01 && y.abs() < 1e-4, "{x} {y}");
    assert!((half_width - 0.5).abs() < 0.01, "{half_width}");
    // The moon: a tile, solid, round, a quarter of its sprite, waning.
    let waning = &mesh.vertices[16];
    assert_eq!(
        waning.tile,
        5 | 137 << 8 | SOLID | ROUND | 64 << 16 | 51 << 24
    );
    assert_eq!(waning.mode, 1.6);
    // A tile of the rows below Beta's leaves the moon's own bits alone.
    assert_eq!(Texture::Tile(511).bits(), LOW_TILE | 255 << 8);
    assert_eq!(mesh.vertices[0].mode, -1.);
}
