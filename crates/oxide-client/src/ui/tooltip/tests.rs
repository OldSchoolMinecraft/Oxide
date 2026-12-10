use super::*;
use crate::mesh::Mesh;

const SIZE: [i32; 2] = [427, 240];
/// Every glyph six pixels wide, so "Stone" is 30.
const WIDTHS: [u8; 256] = [6; 256];

fn builder() -> Builder<'static> {
    Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: &WIDTHS,
    }
}

/// A quad's corner and size on the screen, from its four vertices.
fn rect(quad: &[crate::mesh::Vertex]) -> [i32; 4] {
    let (x, y) = (quad[3].position[0], quad[3].position[1]);
    let (w, h) = (quad[1].position[0] - x, quad[1].position[1] - y);
    [x, y, w, h].map(|c| c.round() as i32)
}

/// The box a tooltip is drawn on: Beta's is its first quad, release 1.6.4's filled middle its
/// third.
fn boxed(b: &Builder<'_>) -> [i32; 4] {
    match style() {
        Style::Classic => rect(&b.mesh.vertices[0..4]),
        Style::Modern => rect(&b.mesh.vertices[8..12]),
    }
}

#[test]
fn style_is_betas_until_the_other_is_chosen() {
    assert_eq!(style(), Style::Classic);
    set_modern(true);
    assert_eq!(style(), Style::Modern);
    set_modern(false);
    assert_eq!(style(), Style::Classic);
}

#[test]
fn classic_name_is_where_beta_draws_it() {
    set_modern(false);
    let mut b = builder();
    name(&mut b, "Stone", [100, 100], SIZE);
    // Twelve right of the pointer and twelve up, three around a line eight high.
    assert_eq!(boxed(&b), [109, 85, 36, 14]);
    // One box, black and three quarters opaque, and then the name's glyphs.
    let quad = &b.mesh.vertices[0..4];
    assert!(quad.iter().all(|v| v.tint == [0.; 3]));
    assert!(quad.iter().all(|v| (v.shade - 192. / 255.).abs() < 1e-6));
    assert_eq!(b.mesh.vertices.len(), 4 + "Stone".len() * 8);
    // Beta draws it off the screen's edge as readily as on it.
    let mut b = builder();
    name(&mut b, "Stone", [SIZE[0] - 10, 5], SIZE);
    assert_eq!(boxed(&b), [SIZE[0] - 10 + 9, 5 - 15, 36, 14]);
    // An item with no name has no tooltip.
    let mut b = builder();
    name(&mut b, "", [100, 100], SIZE);
    assert!(b.mesh.vertices.is_empty());
}

#[test]
fn modern_tooltip_is_releases_box_kept_on_the_screen() {
    set_modern(true);
    let draw = |lines: &[&str], mouse: [i32; 2]| {
        let mut b = builder();
        super::draw(&mut b, lines, mouse, SIZE);
        boxed(&b)
    };
    // "Stone" is 30 wide: twelve right of the pointer and twelve up, three around it.
    assert_eq!(draw(&["Stone"], [100, 100]), [109, 85, 36, 14]);
    // A second line is ten lower, after two more under the first.
    assert_eq!(draw(&["Stone", "§9Building Blocks"], [100, 100])[3], 26);
    // Near the right edge it goes to the pointer's left, and near the foot it is lifted.
    assert_eq!(
        draw(&["Stone"], [SIZE[0] - 10, 100])[0],
        SIZE[0] - 10 + 12 - 28 - 30 - 3
    );
    assert_eq!(draw(&["Stone"], [100, SIZE[1] - 2])[1], SIZE[1] - 8 - 6 - 3);
    // An item's name in a container is the same box.
    let mut b = builder();
    name(&mut b, "Stone", [100, 100], SIZE);
    assert_eq!(boxed(&b), [109, 85, 36, 14]);
    // Nine quads make the box: four to fill it and its cut corners, four for its edge.
    assert_eq!(b.mesh.vertices.len(), 9 * 4 + "Stone".len() * 8);
    let mut b = builder();
    super::draw::<&str>(&mut b, &[], [100, 100], SIZE);
    assert!(b.mesh.vertices.is_empty());
    set_modern(false);
}

#[test]
fn classic_lines_are_kept_on_the_screen_where_they_are_not_betas() {
    set_modern(false);
    let draw = |lines: &[&str], mouse: [i32; 2]| {
        let mut b = builder();
        super::draw(&mut b, lines, mouse, SIZE);
        boxed(&b)
    };
    // In the open it is where Beta's is.
    assert_eq!(draw(&["Stone"], [100, 100]), [109, 85, 36, 14]);
    // Each line more is ten pixels more.
    assert_eq!(
        draw(&["Stone", "§9Building Blocks"], [100, 100]),
        [109, 85, 96, 24]
    );
    // At the right, the top and the foot it stays whole on the screen.
    assert_eq!(draw(&["Stone"], [SIZE[0] - 10, 100])[0], SIZE[0] - 36);
    assert_eq!(draw(&["Stone"], [100, 2])[1], 0);
    assert_eq!(
        draw(&["Stone", "more"], [100, SIZE[1] + 20])[1],
        SIZE[1] - 24
    );
}

#[test]
fn gradient_runs_from_its_top_color_to_its_bottom_one() {
    let mut b = builder();
    gradient(
        &mut b,
        [10, 20, 30, 40],
        ([1., 0., 0.], 0.25),
        ([0., 0., 1.], 0.75),
    );
    assert_eq!(rect(&b.mesh.vertices), [10, 20, 30, 40]);
    for vertex in &b.mesh.vertices {
        let top = vertex.position[1] < 30.;
        assert_eq!(vertex.tint, if top { [1., 0., 0.] } else { [0., 0., 1.] });
        assert_eq!(vertex.shade, if top { 0.25 } else { 0.75 });
    }
}

#[test]
fn frame_is_the_box_alone_for_text_laid_out_elsewhere() {
    // Three pixels about the text in either style: Beta's one quad, release 1.6.4's nine.
    set_modern(false);
    let mut b = builder();
    frame(&mut b, [50., 60., 100., 28.]);
    assert_eq!(b.mesh.vertices.len(), 4);
    assert_eq!(boxed(&b), [47, 57, 106, 34]);
    set_modern(true);
    let mut b = builder();
    frame(&mut b, [50., 60., 100., 28.]);
    assert_eq!(b.mesh.vertices.len(), 9 * 4);
    assert_eq!(boxed(&b), [47, 57, 106, 34]);
    // It is the box `draw` puts about lines that take up as much.
    let mut drawn = builder();
    draw(&mut drawn, &["Stone"], [100, 100], SIZE);
    let mut framed = builder();
    frame(&mut framed, [112., 88., 30., 8.]);
    assert_eq!(boxed(&drawn), boxed(&framed));
    set_modern(false);
}
