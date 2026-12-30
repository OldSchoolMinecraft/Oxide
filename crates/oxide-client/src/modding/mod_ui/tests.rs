use super::*;

const WIDTHS: [u8; 256] = [6; 256];

fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
}

fn places(list: &DrawList) -> Vec<[f32; 2]> {
    list.vertices.iter().map(|vertex| vertex.position).collect()
}

#[test]
fn a_rectangle_is_four_corners_in_its_colour() {
    let mut list = DrawList::default();
    list.rect([2., 3., 10., 4.], 0x336699, 0.5);
    assert_eq!(places(&list), [[2., 7.], [12., 7.], [12., 3.], [2., 3.]]);
    assert!(
        list.vertices
            .iter()
            .all(|v| v.color == [0x33, 0x66, 0x99, 128] && v.flags == 0)
    );
    assert_eq!(list.indices, [0, 1, 2, 0, 2, 3]);
    assert_eq!(
        list.batches,
        [Batch {
            material: Material {
                source: Source::White,
                linear: false,
                mask: None
            },
            indices: 0..6
        }]
    );
    // What is not a number draws nothing.
    list.rect([f32::NAN, 0., 1., 1.], 0, 1.);
    list.rect([0., 0., f32::INFINITY, 1.], 0, 1.);
    list.quad(None, [[0., 0., 0., f32::NAN]; 4], 0, 1.);
    assert_eq!(list.vertices.len(), 4);
    assert!(!list.overflowed);
}

#[test]
fn transforms_are_opengls() {
    let mut list = DrawList::default();
    // glTranslatef(10, 10); glRotatef(90); glTranslatef(-10, -10): a quarter turn about
    // (10, 10), clockwise on a screen whose y runs down.
    assert!(list.push());
    list.translate(10., 10.);
    list.rotate(90.);
    list.translate(-10., -10.);
    list.rect([11., 10., 1., 0.], 0, 1.);
    // The corners (11, 10) and (12, 10) end up below the centre.
    assert!(close(list.vertices[3].position, [10., 11.]));
    assert!(close(list.vertices[2].position, [10., 12.]));
    assert!(list.pop());
    assert!(!list.pop());
    list.rect([1., 2., 1., 1.], 0, 1.);
    assert!(close(list.vertices[7].position, [1., 2.]));
    // The last transform given is applied to the shape first.
    list.scale(2., 3.);
    list.translate(1., 1.);
    list.rect([0., 0., 0., 0.], 0, 1.);
    assert!(close(list.vertices[11].position, [2., 3.]));
    // A transform that is not a number is not taken.
    list.scale(f32::NAN, 1.);
    list.rect([0., 0., 0., 0.], 0, 1.);
    assert!(close(list.vertices[15].position, [2., 3.]));
    for _ in 0..MAX_TRANSFORMS {
        assert!(list.push());
    }
    assert!(!list.push());
}

#[test]
fn a_mask_places_each_vertex_in_its_image() {
    let mut list = DrawList::default();
    list.set_mask(7, [10., 20., 8., 4.], false);
    list.rect([10., 20., 8., 4.], 0xFFFFFF, 1.);
    let masks: Vec<[f32; 2]> = list.vertices.iter().map(|v| v.mask).collect();
    assert!(close(masks[0], [0., 1.]) && close(masks[1], [1., 1.]));
    assert!(close(masks[2], [1., 0.]) && close(masks[3], [0., 0.]));
    assert!(list.vertices.iter().all(|v| v.flags == MASK_CLEAR));
    assert_eq!(list.batches[0].material.mask, Some(7));
    // The mask stays where it was put, whatever the transform becomes.
    list.translate(100., 0.);
    list.rect([-86., 22., 0., 0.], 0, 1.);
    assert!(close(list.vertices[7].mask, [0.5, 0.5]));
    // A mask placed under a transform turns with it.
    let mut turned = DrawList::default();
    turned.translate(14., 22.);
    turned.rotate(90.);
    turned.translate(-14., -22.);
    turned.set_mask(7, [10., 20., 8., 4.], true);
    turned.clear_transform_for_test();
    turned.rect([14., 22., 0., 0.], 0, 1.);
    turned.rect([16., 26., 0., 0.], 0, 1.);
    assert!(close(turned.vertices[0].mask, [0.5, 0.5]));
    // The image's right edge, turned a quarter, is below its centre.
    assert!(
        close(turned.vertices[4].mask, [1., 0.]),
        "{:?}",
        turned.vertices[4].mask
    );
    assert!(turned.vertices.iter().all(|v| v.flags == MASK_SOLID));
    // Without a mask a vertex carries none, in a batch of its own.
    list.clear_mask();
    list.rect([0., 0., 1., 1.], 0, 1.);
    assert_eq!(list.vertices[8].flags, 0);
    assert_eq!(list.batches.len(), 2);
    assert_eq!(list.batches[1].material.mask, None);
    // A mask of no size masks nothing.
    list.set_mask(7, [0., 0., 0., 4.], false);
    list.rect([0., 0., 1., 1.], 0, 1.);
    assert_eq!(list.vertices[12].flags, 0);
}

#[test]
fn images_and_text_are_batched_by_what_they_are_drawn_with() {
    let mut list = DrawList::default();
    let sharp = Image {
        texture: 3,
        filter: Filter::Nearest,
    };
    let soft = Image {
        texture: 3,
        filter: Filter::Linear,
    };
    list.image(
        sharp,
        [0., 0., 16., 8.],
        [0.25, 0.5, 0.75, 1.],
        0xFFFFFF,
        1.,
    );
    list.image(sharp, [16., 0., 16., 8.], [0., 0., 1., 1.], 0xFFFFFF, 1.);
    list.image(soft, [0., 0., 1., 1.], [0., 0., 1., 1.], 0xFFFFFF, 1.);
    list.text("§aHi", [5.7, 9.2], 0xFFFFFF, 0.5, true, &WIDTHS);
    list.text("Hi", [0., 0.], 0x102030, 1., false, &WIDTHS);
    // The image's left, top, right and bottom, at the corners they belong to.
    let uv: Vec<[f32; 2]> = list.vertices[..4].iter().map(|v| v.uv).collect();
    assert_eq!(uv, [[0.25, 1.], [0.75, 1.], [0.75, 0.5], [0.25, 0.5]]);
    let sources: Vec<(Source, bool, u32)> = list
        .batches
        .iter()
        .map(|batch| {
            (
                batch.material.source,
                batch.material.linear,
                batch.indices.end - batch.indices.start,
            )
        })
        .collect();
    assert_eq!(
        sources,
        [
            (Source::Texture(3), false, 12),
            (Source::Texture(3), true, 6),
            // Two letters and their shadows, then two letters alone.
            (Source::Font(FONT_LAYER), false, 6 * 6),
        ]
    );
    // Text starts on a whole unit, the shadow first: a quarter of the colour, at the alpha.
    let shadow = &list.vertices[12];
    assert_eq!(shadow.color[3], 128);
    assert!(shadow.color[1] < 0x60 && shadow.color[0] < shadow.color[1]);
    let letter = &list.vertices[12 + 8 + 3];
    assert_eq!(letter.position, [5., 9.]);
    assert_eq!(letter.color, [0x55, 0xFF, 0x55, 128]);
    assert_eq!(list.vertices.last().unwrap().color, [0x10, 0x20, 0x30, 255]);
    assert_eq!(measure("Hi", &WIDTHS), 12.);
}

#[test]
fn a_full_list_leaves_the_rest_out() {
    let mut list = DrawList::default();
    for _ in 0..MAX_VERTICES / 4 {
        list.rect([0., 0., 1., 1.], 0, 1.);
    }
    assert!(!list.overflowed);
    list.rect([0., 0., 1., 1.], 0, 1.);
    list.text("more", [0., 0.], 0, 1., true, &WIDTHS);
    assert!(list.overflowed);
    assert_eq!(list.vertices.len(), MAX_VERTICES);
    list.clear();
    assert!(list.is_empty() && !list.overflowed && list.batches.is_empty());
    // Every change of image is a batch, and there are only so many.
    for texture in 0..MAX_BATCHES as u32 + 5 {
        let image = Image {
            texture,
            filter: Filter::Nearest,
        };
        list.image(image, [0., 0., 1., 1.], [0., 0., 1., 1.], 0, 1.);
    }
    assert!(list.overflowed);
    assert_eq!(list.batches.len(), MAX_BATCHES);
    assert_eq!(list.vertices.len(), MAX_BATCHES * 4);
}

#[test]
fn lists_are_joined_in_order() {
    let mut first = DrawList::default();
    first.rect([0., 0., 1., 1.], 0xFF0000, 1.);
    let mut second = DrawList::default();
    second.rect([5., 5., 1., 1.], 0x00FF00, 1.);
    second.image(
        Image {
            texture: 9,
            filter: Filter::Linear,
        },
        [0., 0., 1., 1.],
        [0., 0., 1., 1.],
        0xFFFFFF,
        1.,
    );
    let mut all = Composite::default();
    all.append(&first);
    all.append(&second);
    assert_eq!(all.vertices.len(), 12);
    assert_eq!(all.indices[6..12], [4, 5, 6, 4, 6, 7]);
    // The two plain rectangles are one batch; the image is its own.
    let ranges: Vec<_> = all.batches.iter().map(|b| b.indices.clone()).collect();
    assert_eq!(ranges, [0..12, 12..18]);
    assert_eq!(all.batches[1].material.source, Source::Texture(9));
    all.clear();
    assert!(all.is_empty());
}

#[test]
fn a_head_is_a_face_with_its_hat_and_sharp_images_say_so() {
    let mut list = DrawList::default();
    list.set_mask(9, [0., 0., 20., 20.], true);
    list.head(PLAYER_SHEET + 4, [10., 10., 8.], 0.5);
    list.clear_mask();
    let image = Image {
        texture: 3,
        filter: Filter::Sharp,
    };
    list.image(image, [0., 0., 1., 1.], [0., 0., 1., 1.], 0xFFFFFF, 1.);
    list.rect([0., 0., 1., 1.], 0, 1.);
    let head = &list.vertices[..8];
    assert_eq!((head[3].position, head[1].position), ([6., 6.], [14., 14.]));
    assert_eq!((head[3].uv, head[1].uv), ([0.125, 0.125], [0.25, 0.25]));
    assert_eq!((head[7].uv, head[5].uv), ([0.625, 0.125], [0.75, 0.25]));
    assert!(head.iter().all(|v| v.color == [255, 255, 255, 128]));
    let flags: Vec<u32> = list.vertices.chunks(4).map(|quad| quad[0].flags).collect();
    assert_eq!(flags, [MASK_SOLID, MASK_SOLID, SHARP, 0]);
    let batch = &list.batches[0].material;
    assert_eq!(batch.source, Source::Texture(PLAYER_SHEET + 4));
    assert!(!batch.linear && list.batches[1].material.linear);
}
