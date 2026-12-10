//! The order a model's faces are drawn in on a screen with no depth to test against.
//!
//! The world draws a model with a depth buffer: whichever face is nearest at a pixel is the
//! one seen there. A menu has none, so what is drawn last is what is seen, and the faces must
//! be drawn so that at every pixel the nearest comes last. Sorting them by how far their
//! middles are does not do that: a cow's long flank has its middle further off than the far
//! legs' near sides, and is drawn before them, though it hides them. And no order of whole
//! faces does it where two pass through one another, as a rabbit's haunches pass through its
//! body: each is in front of the other somewhere.
//!
//! So the faces are parted as a BSP tree parts them (`paint_order`). One face's plane is
//! taken; every other face is on the one side of it, on the other, or cut in two along it.
//! Whatever is on the side away from the viewer is drawn first, then the faces in the plane,
//! then the side toward the viewer, and each side is parted again the same way. Nothing on
//! the far side of a plane can hide anything on the near side, so at every pixel the nearest
//! face is the last drawn, exactly, however the boxes cross.
//!
//! Every face is drawn, the ones turned away from the viewer too: RenderLiving draws them,
//! and they are seen through whatever is clear in front of them.

use crate::mesh::{Mesh, Vertex};
use glam::{Vec2, Vec3};

/// Corners nearer than this to a plane, in blocks, are in it: a six hundredth of a model's
/// pixel, and far more than the arithmetic is out by.
const IN_PLANE: f32 = 1e-4;
/// How many faces are tried for the plane to part the rest by: the one that cuts the fewest.
const CANDIDATES: usize = 6;

/// A face, or a part of one cut off by a plane: its corners in order round it.
#[derive(Clone)]
struct Piece {
    corners: Vec<Vertex>,
    /// Which of the mesh's faces it is of, in the order they were made.
    face: usize,
    /// The face's own six indices, while it is whole.
    whole: Option<[u32; 6]>,
    normal: Vec3,
    /// How far its plane is from the origin along `normal`.
    offset: f32,
}

fn at(vertex: &Vertex) -> Vec3 {
    Vec3::from_array(vertex.position)
}

/// The plane through corners in order: its unit normal, by Newell's sum, and its offset.
/// `None` for corners that enclose nothing.
fn plane(corners: &[Vertex]) -> Option<(Vec3, f32)> {
    let mut normal = Vec3::ZERO;
    for (i, corner) in corners.iter().enumerate() {
        let (p, q) = (at(corner), at(&corners[(i + 1) % corners.len()]));
        normal += Vec3::new(
            (p.y - q.y) * (p.z + q.z),
            (p.z - q.z) * (p.x + q.x),
            (p.x - q.x) * (p.y + q.y),
        );
    }
    let length = normal.length();
    if length < 1e-10 {
        return None;
    }
    let normal = normal / length;
    let middle = corners.iter().map(at).sum::<Vec3>() / corners.len() as f32;
    Some((normal, normal.dot(middle)))
}

impl Piece {
    /// The face of six indices, two triangles with an edge in common. `None` for one with no
    /// area, which draws nothing.
    fn new(mesh: &Mesh, face: usize, quad: &[u32; 6]) -> Option<Self> {
        let [a, b, c] = [quad[0], quad[1], quad[2]];
        let first = [a, b, c];
        let fourth = quad[3..].iter().copied().find(|i| !first.contains(i));
        let shared = |i: u32| quad[3..].contains(&i);
        // The fourth corner goes between the two the triangles share.
        let corners: Vec<u32> = match fourth {
            None => vec![a, b, c],
            Some(d) if shared(a) && shared(b) && !shared(c) => vec![a, d, b, c],
            Some(d) if shared(b) && shared(c) && !shared(a) => vec![a, b, d, c],
            Some(d) => vec![a, b, c, d],
        };
        let corners: Vec<Vertex> = corners
            .into_iter()
            .map(|i| mesh.vertices[i as usize])
            .collect();
        let (normal, offset) = plane(&corners)?;
        Some(Self {
            corners,
            face,
            whole: Some(*quad),
            normal,
            offset,
        })
    }

    /// The part of this piece made of `corners`, in its plane.
    fn part(&self, corners: Vec<Vertex>) -> Option<Self> {
        (corners.len() >= 3 && plane(&corners).is_some()).then_some(Self {
            corners,
            face: self.face,
            whole: None,
            normal: self.normal,
            offset: self.offset,
        })
    }

    /// It is turned toward the viewer, who looks along -Z.
    fn toward(&self) -> bool {
        self.normal.z > 0.
    }
}

/// Where a piece is against a plane.
enum Side {
    In,
    Front,
    Back,
    /// Cut by it: the part in front and the part behind.
    Both(Option<Piece>, Option<Piece>),
}

/// The point of an edge where it crosses a plane, `along` of the way from `a` to `b`: the
/// face's flat color and light are `a`'s, and its place and its texture's run evenly.
fn between(a: &Vertex, b: &Vertex, along: f32) -> Vertex {
    let mut vertex = *a;
    vertex.position = at(a).lerp(at(b), along).to_array();
    vertex.uv = Vec2::from_array(a.uv)
        .lerp(Vec2::from_array(b.uv), along)
        .to_array();
    vertex
}

fn side(piece: &Piece, normal: Vec3, offset: f32) -> Side {
    let heights: Vec<f32> = piece
        .corners
        .iter()
        .map(|corner| normal.dot(at(corner)) - offset)
        .collect();
    let front = heights.iter().any(|&h| h > IN_PLANE);
    let back = heights.iter().any(|&h| h < -IN_PLANE);
    match (front, back) {
        (false, false) => Side::In,
        (true, false) => Side::Front,
        (false, true) => Side::Back,
        (true, true) => {
            let (mut ahead, mut behind) = (Vec::new(), Vec::new());
            for (i, corner) in piece.corners.iter().enumerate() {
                let next = (i + 1) % piece.corners.len();
                let (here, there) = (heights[i], heights[next]);
                if here >= -IN_PLANE {
                    ahead.push(*corner);
                }
                if here <= IN_PLANE {
                    behind.push(*corner);
                }
                if (here > IN_PLANE && there < -IN_PLANE) || (here < -IN_PLANE && there > IN_PLANE)
                {
                    let cut = between(corner, &piece.corners[next], here / (here - there));
                    ahead.push(cut);
                    behind.push(cut);
                }
            }
            Side::Both(piece.part(ahead), piece.part(behind))
        }
    }
}

/// How many of `pieces` the plane of the `candidate`th would cut, and how unevenly it would
/// part the rest: the less of both the better.
fn cost(pieces: &[Piece], candidate: usize) -> usize {
    let (normal, offset) = (pieces[candidate].normal, pieces[candidate].offset);
    let (mut cut, mut front, mut back) = (0_usize, 0_usize, 0_usize);
    for piece in pieces {
        let (mut ahead, mut behind) = (false, false);
        for corner in &piece.corners {
            let height = normal.dot(at(corner)) - offset;
            ahead |= height > IN_PLANE;
            behind |= height < -IN_PLANE;
        }
        cut += usize::from(ahead && behind);
        front += usize::from(ahead && !behind);
        back += usize::from(behind && !ahead);
    }
    cut * 8 + front.abs_diff(back)
}

/// Adds a piece's triangles: a whole face's own, or a cut one's corners anew.
fn emit(piece: &Piece, vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    if let Some(whole) = piece.whole {
        indices.extend_from_slice(&whole);
        return;
    }
    let first = vertices.len() as u32;
    vertices.extend_from_slice(&piece.corners);
    for corner in 1..piece.corners.len() as u32 - 1 {
        indices.extend_from_slice(&[first, first + corner, first + corner + 1]);
    }
}

/// Draws `pieces` in order: see the module.
fn paint(mut pieces: Vec<Piece>, vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    // Each turn of the loop parts the pieces by one plane, draws the far side by calling
    // itself, draws what is in the plane, and goes round again with the near side.
    while !pieces.is_empty() {
        let step = (pieces.len() / CANDIDATES).max(1);
        let chosen = (0..pieces.len())
            .step_by(step)
            .min_by_key(|&candidate| cost(&pieces, candidate))
            .expect("there is a piece");
        let (normal, offset) = (pieces[chosen].normal, pieces[chosen].offset);
        let (mut within, mut front, mut back) = (Vec::new(), Vec::new(), Vec::new());
        for piece in pieces {
            match side(&piece, normal, offset) {
                Side::In => within.push(piece),
                Side::Front => front.push(piece),
                Side::Back => back.push(piece),
                Side::Both(ahead, behind) => {
                    front.extend(ahead);
                    back.extend(behind);
                }
            }
        }
        // The viewer looks along -Z, from the side the normal points to when it points at
        // them. A plane seen edge on has nothing on one side over anything on the other.
        let (far, near) = if normal.z > 0. {
            (back, front)
        } else {
            (front, back)
        };
        paint(far, vertices, indices);
        // In one plane: a sheet's far side before its near one, and a face drawn twice, as a
        // glow over what it glows on, in the order it was made.
        within.sort_by_key(|piece| (piece.toward(), piece.face));
        for piece in &within {
            emit(piece, vertices, indices);
        }
        pieces = near;
    }
}

/// The mesh with its faces in the order to draw them, the nearest last at every place: a
/// face no plane cut keeps its own corners, and the parts of one that was cut have new ones
/// after the mesh's own. See the module.
pub(super) fn paint_order(mesh: Mesh) -> Mesh {
    let pieces: Vec<Piece> = mesh
        .indices
        .as_chunks::<6>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(face, quad)| Piece::new(&mesh, face, quad))
        .collect();
    let mut vertices = mesh.vertices.clone();
    let mut indices = Vec::with_capacity(mesh.indices.len() * 2);
    paint(pieces, &mut vertices, &mut indices);
    Mesh { vertices, indices }
}
