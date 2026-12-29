//! The order a section's faces lie in on the card. They are kept by the way they look, so that
//! a draw can leave out those turned from the eye, which the card would otherwise go through
//! vertex by vertex to draw nothing of. In a forest that is half of a million leaves. Those
//! that look one way lie from the front to the back, whatever the eye that sees them: what a
//! nearer leaf hides is then hidden before it is shaded.
use super::{ATLAS_TILES, Mesh, Vertex};
use glam::{DVec3, Vec3};
use std::ops::Range;

/// What draws a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coat {
    /// No texel of it is see-through: no alpha test.
    Opaque,
    /// A plain face of the atlas with holes in it: leaves, for the most part.
    Holed,
    /// Anything else, by the shader that knows every kind of face.
    Other,
    /// Like `Opaque`, with whole leaves flat against it (`whole_leaves`): seen from inside
    /// those alone.
    Covered,
}
pub const COATS: usize = 4;

/// The ways a face can look, in the order they lie in: from most places those in view, one of
/// each pair, follow one another, and take one draw. `AWRY` is for what lies across the axes.
const WAYS: [Option<(usize, bool)>; 7] = [
    Some((0, false)),
    Some((2, false)),
    Some((1, true)),
    AWRY,
    Some((0, true)),
    Some((2, true)),
    Some((1, false)),
];
const AWRY: Option<(usize, bool)> = None;
const SLOTS: usize = WAYS.len();
const AWRY_SLOT: usize = 3;
/// The slots in view for the axes up which the eye is past something, a bit each, and those
/// down which it is, the three bits above.
const SEEN: [u8; 64] = {
    let mut seen = [1 << AWRY_SLOT; 64];
    let mut at = 0;
    while at < 64 {
        let mut slot = 0;
        while slot < SLOTS {
            if let Some((axis, up)) = WAYS[slot]
                && at >> (if up { axis } else { axis + 3 }) & 1 != 0
            {
                seen[at] |= 1 << slot;
            }
            slot += 1;
        }
        at += 1;
    }
    seen
};

/// The bit of what is `seen` beside the ways' for what whole leaves cover.
const COVERED: u8 = 1 << SLOTS;
/// What a coat of more triangles than `Faces` counts holds.
const ALL: u8 = u8::MAX;
/// So many indices of plain faces with holes are not worth a draw of their own.
const FEW: u32 = 6 * 256;
/// The blocks of a section one behind another.
const DEPTHS: usize = 16;
/// How far past a face's plane the eye may be taken to be, for what the card rounds.
const MARGIN: f64 = 1. / 8.;

/// Where each kind of a section's faces is among its indices. It is looked at for every
/// section in view each frame, so it is small.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Faces {
    /// Where the indices of each coat begin, and the end of them all.
    coats: [u32; COATS + 1],
    /// The ways there are faces of, for each coat: a bit each.
    held: [u8; COATS],
}
/// Where the faces of each way are among a coat's: looked at only where there are enough of
/// them to be worth telling apart, and so kept apart from `Faces`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ways {
    /// How many triangles into its coat those of each way end.
    ends: [[u16; SLOTS]; COATS],
}
impl Faces {
    pub fn count(&self) -> u32 {
        self.coats[COATS]
    }
    #[cfg(test)]
    pub fn of(&self, coat: Coat) -> Range<u32> {
        self.coats[coat as usize]..self.coats[coat as usize + 1]
    }
    /// What of a section within `low` and `high` can be seen from `eye`, which may be
    /// `in_leaves`: the ways, a bit each, all of them for no eye; and what leaves cover.
    pub fn seen(eye: Option<DVec3>, low: DVec3, high: DVec3, in_leaves: bool) -> u8 {
        let covered = if in_leaves { COVERED } else { 0 };
        let Some(eye) = eye else {
            return COVERED - 1 | covered;
        };
        // No face that looks up lies lower than `low`, and the eye is past none of them if not
        // past that; and the other way about.
        let ups = (eye - low).cmpgt(DVec3::splat(-MARGIN)).bitmask();
        let downs = (high - eye).cmpgt(DVec3::splat(-MARGIN)).bitmask();
        SEEN[(ups | downs << 3) as usize] | covered
    }
    /// The coats with anything to draw for what is `seen`, a bit each.
    pub fn coats(&self, seen: u8) -> u8 {
        let mut coats = 0;
        for (coat, held) in self.held.iter().enumerate() {
            coats |= u8::from(held & seen != 0) << coat;
        }
        if seen & COVERED == 0 {
            coats &= !(1 << Coat::Covered as u8);
        }
        // A few plain ones with holes go along with the others, which lie next to them: what
        // draws those knows them too, and it spares a draw.
        if self.few_holed() && coats & 1 << Coat::Holed as u8 != 0 {
            coats = coats & !(1 << Coat::Holed as u8) | 1 << Coat::Other as u8;
        }
        coats
    }
    fn few_holed(&self) -> bool {
        self.coats[Coat::Holed as usize + 1] - self.coats[Coat::Holed as usize] <= FEW
    }
    /// Gives `draw` the indices of `coat`, one of `coats`, to draw for what is `seen`: up to
    /// four runs of them. A draw costs something too: `gap` or fewer indices that need not be
    /// drawn are, rather than make two of one.
    pub fn runs(
        &self,
        ways: &Ways,
        coat: usize,
        seen: u8,
        gap: u32,
        mut draw: impl FnMut(Range<u32>),
    ) {
        if coat == Coat::Other as usize && self.few_holed() {
            return draw(self.coats[Coat::Holed as usize]..self.coats[coat + 1]);
        }
        let base = self.coats[coat];
        let held = self.held[coat];
        let all = base..self.coats[coat + 1];
        // Too few to look at more closely, or too many to tell apart.
        if all.end - all.start <= gap || held == ALL {
            return draw(all);
        }
        let ends = &ways.ends[coat];
        let mut ways = held & seen;
        let mut run = 0..0;
        while ways != 0 {
            // Those that follow one another, at once.
            let first = ways.trailing_zeros();
            let past = first + (ways >> first).trailing_ones();
            ways &= u8::MAX.checked_shl(past).unwrap_or(0);
            let start = match first {
                0 => 0,
                _ => ends[first as usize - 1],
            };
            let [start, end] = [start, ends[past as usize - 1]].map(|end| base + 3 * u32::from(end));
            if run.end == 0 {
                run = start..end;
            } else if start - run.end <= gap {
                run.end = end;
            } else {
                draw(std::mem::replace(&mut run, start..end));
            }
        }
        draw(run);
    }
    #[cfg(test)]
    fn drawn(&self, ways: &Ways, coat: usize, seen: u8) -> Vec<Range<u32>> {
        let mut runs = Vec::new();
        if self.coats(seen) & 1 << coat != 0 {
            self.runs(ways, coat, seen, 0, |run| runs.push(run));
        }
        runs
    }
}

/// The triangles of `mesh` in the order they are to lie in, as indices of its vertices.
/// `opaque` holds the tiles without a see-through texel, a bit each. Leaves cover the faces of
/// the vertices from `covered` on.
pub(super) fn ordered(mesh: &Mesh, covered: usize, opaque: &[u64; 8]) -> (Vec<u32>, Faces, Ways) {
    let triangles = mesh.indices.as_chunks::<3>().0;
    let (mut faces, mut ways) = (Faces::default(), Ways::default());
    // How many triangles there are of each coat and way, and of those at each depth; then
    // where they go. A triangle's bucket is noted for it to be put there.
    let mut counts = [0_u32; COATS * SLOTS * DEPTHS];
    let mut buckets: Vec<u16> = Vec::with_capacity(triangles.len());
    for &triangle in triangles {
        let vertices = triangle.map(|i| &mesh.vertices[i as usize]);
        let coat = match coat(vertices[0], opaque) {
            Coat::Opaque if triangle[0] as usize >= covered => Coat::Covered,
            coat => coat,
        };
        let (slot, depth) = slot(vertices);
        let bucket = (coat as usize * SLOTS + slot) * DEPTHS + depth;
        counts[bucket] += 1;
        buckets.push(bucket as u16);
    }
    let mut end = 0;
    for (bucket, count) in counts.iter_mut().enumerate() {
        let (coat, slot) = (bucket / DEPTHS / SLOTS, bucket / DEPTHS % SLOTS);
        if bucket % (DEPTHS * SLOTS) == 0 {
            faces.coats[coat] = 3 * end;
        }
        faces.held[coat] |= u8::from(*count > 0) << slot;
        (*count, end) = (end, end + *count);
        let into = end - faces.coats[coat] / 3;
        ways.ends[coat][slot] = into as u16;
        if into > u32::from(u16::MAX) {
            faces.held[coat] = ALL;
        }
    }
    faces.coats[COATS] = 3 * end;
    // In the order they come within a bucket: the triangles of a quad stay together.
    let mut indices = vec![[0; 3]; triangles.len()];
    for (&triangle, &bucket) in triangles.iter().zip(&buckets) {
        let place = &mut counts[usize::from(bucket)];
        indices[*place as usize] = triangle;
        *place += 1;
    }
    (indices.into_flattened(), faces, ways)
}

fn coat(vertex: &Vertex, opaque: &[u64; 8]) -> Coat {
    // Plain atlas faces (modes 0-2) on opaque tiles never discard a fragment.
    if vertex.mode == 2. {
        return Coat::Opaque;
    }
    let tile = vertex.atlas_tile();
    if tile >= ATLAS_TILES || vertex.mode != 0. && vertex.mode != 1. {
        Coat::Other
    } else if opaque[tile as usize / 64] >> (tile % 64) & 1 != 0 {
        Coat::Opaque
    } else if vertex.mode == 0. {
        Coat::Holed
    } else {
        Coat::Other
    }
}

/// Where in `WAYS` a triangle belongs, with those of an axis only if it lies square across it;
/// and how many blocks back it is among those that look its way.
fn slot([a, b, c]: [&Vertex; 3]) -> (usize, usize) {
    const NONE: [f32; 3] = [0.; 3];
    const AWRY: (usize, usize) = (AWRY_SLOT, 0);
    if [a, b, c].iter().any(|v| v.position_low != NONE) {
        return AWRY;
    }
    let [a, b, c] = [a, b, c].map(|v| Vec3::from_array(v.position));
    let across = a.cmpeq(b) & a.cmpeq(c);
    let axis = across.bitmask().trailing_zeros() as usize;
    if axis > 2 {
        return AWRY;
    }
    let up = (b - a).cross(c - a)[axis];
    // The block it is a face of: the front of those that look up is the highest.
    if up > 0. {
        let block = a[axis].ceil() as i32 - 1;
        ([4, 2, 5][axis], DEPTHS - 1 - block.rem_euclid(16) as usize)
    } else if up < 0. {
        let block = a[axis].floor() as i32;
        ([0, 6, 1][axis], block.rem_euclid(16) as usize)
    } else {
        AWRY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of side 1 at `at` across `axis`, looking up it or down it.
    fn square(mesh: &mut Mesh, axis: usize, positive: bool, at: DVec3, mode: f32, tile: u32) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let base = mesh.vertices.len() as u32;
        let mut turn = [(0., 0.), (1., 0.), (1., 1.), (0., 1.)];
        if !positive {
            turn.reverse();
        }
        for (du, dv) in turn {
            let mut p = at;
            p[u] += du;
            p[v] += dv;
            mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: p.as_vec3().to_array(),
                uv: [0.; 2],
                tint: [1.; 3],
                shade: 1.,
                mode,
                tile,
            });
        }
        mesh.indices
            .extend([0, 1, 2, 0, 2, 3].map(|corner| base + corner));
    }

    #[test]
    fn what_is_left_out_is_turned_from_the_eye() {
        let mut state = 7_u64;
        let mut roll = |n: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % n
        };
        for _ in 0..200 {
            let mut mesh = Mesh::default();
            for _ in 0..roll(300) {
                let at = DVec3::new(roll(17) as f64, roll(17) as f64, roll(17) as f64);
                let (mode, tile) = [(0., 1), (0., 52), (11., 3), (2., 0)][roll(4) as usize];
                square(&mut mesh, roll(3) as usize, roll(2) == 0, at, mode, tile);
            }
            let (indices, faces, ways) = ordered(&mesh, usize::MAX, &[0b10, 0, 0, 0, 0, 0, 0, 0]);
            // Every triangle is there once.
            let sorted = |indices: &[u32]| {
                let mut all = indices.as_chunks::<3>().0.to_vec();
                all.sort();
                all
            };
            assert_eq!(sorted(&indices), sorted(&mesh.indices));
            assert_eq!(faces.count() as usize, indices.len());
            for _ in 0..20 {
                let eye =
                    DVec3::new(roll(400) as f64, roll(400) as f64, roll(400) as f64) / 10. - 12.;
                let place = |v: &Vertex| Vec3::from_array(v.position).as_dvec3();
                let places = || mesh.vertices.iter().map(place);
                let low = places().reduce(DVec3::min).unwrap_or_default();
                let high = places().reduce(DVec3::max).unwrap_or_default();
                let seen = Faces::seen(Some(eye), low, high, false);
                let mut drawn = vec![false; indices.len() / 3];
                for coat in 0..COATS {
                    let mut last = 0;
                    for run in faces.drawn(&ways, coat, seen) {
                        assert!(run.start >= last && run.end > run.start);
                        last = run.end;
                        for i in run.step_by(3) {
                            assert!(!std::mem::replace(&mut drawn[i as usize / 3], true));
                        }
                    }
                }
                for (triangle, drawn) in indices.as_chunks::<3>().0.iter().zip(drawn) {
                    let [a, b, c] = triangle.map(|i| {
                        Vec3::from_array(mesh.vertices[i as usize].position).as_dvec3()
                    });
                    let faces_eye = (b - a).cross(c - a).dot(eye - a) > 0.;
                    assert!(drawn || !faces_eye, "a face in view was left out");
                }
            }
        }
    }

    #[test]
    fn slots_are_their_ways() {
        for axis in 0..3 {
            for up in [false, true] {
                let mut mesh = Mesh::default();
                square(&mut mesh, axis, up, DVec3::splat(3.), 0., 1);
                let at = |i: usize| &mesh.vertices[i];
                let (slot, _) = slot([at(0), at(1), at(2)]);
                assert_eq!(WAYS[slot], Some((axis, up)));
            }
        }
        assert_eq!(WAYS[AWRY_SLOT], None);
    }

    #[test]
    fn faces_that_look_one_way_lie_front_to_back() {
        let mut mesh = Mesh::default();
        for y in [3., 9., 5.] {
            square(&mut mesh, 1, true, DVec3::Y * y, 0., 52);
            square(&mut mesh, 1, false, DVec3::Y * y, 0., 52);
        }
        let (indices, faces, ways) = ordered(&mesh, usize::MAX, &[0; 8]);
        let heights: Vec<_> = indices
            .iter()
            .step_by(6)
            .map(|&i| mesh.vertices[i as usize].position[1])
            .collect();
        assert_eq!(heights, [9., 5., 3., 3., 5., 9.]);
        assert_eq!(faces.of(Coat::Holed), 0..36);
        // Few as they are, they are drawn whole and with the rest.
        assert_eq!(faces.coats(u8::MAX), 1 << Coat::Other as u8);
        assert_eq!(faces.drawn(&ways, Coat::Other as usize, u8::MAX), [0..36]);
        // With more, from between them: the lower ones' tops, the higher ones' undersides.
        mesh.indices = mesh.indices.repeat(FEW as usize / 36 + 1);
        let (indices, faces, ways) = ordered(&mesh, usize::MAX, &[0; 8]);
        let from = |y: f64| {
            let seen = Faces::seen(Some(DVec3::Y * y), DVec3::Y * 3., DVec3::Y * 9., false);
            let runs = faces.drawn(&ways, Coat::Holed as usize, seen);
            runs.iter().map(|run| run.len()).sum::<usize>()
        };
        let all = indices.len();
        assert_eq!((from(20.), from(-5.), from(4.)), (all / 2, all / 2, all));
    }

    #[test]
    fn more_than_can_be_counted_are_drawn_whole() {
        let mut mesh = Mesh::default();
        square(&mut mesh, 1, true, DVec3::ZERO, 0., 1);
        let triangles = mesh.indices.repeat(40_000);
        mesh.indices = triangles;
        square(&mut mesh, 1, true, DVec3::ZERO, 0., 52);
        let (_, faces, ways) = ordered(&mesh, usize::MAX, &[0b10, 0, 0, 0, 0, 0, 0, 0]);
        let runs = |coat| faces.drawn(&ways, coat as usize, 1 << 2);
        assert_eq!(runs(Coat::Opaque), [0..240_000]);
        assert_eq!(runs(Coat::Other), [240_000..240_006]);
    }

    #[test]
    fn what_leaves_cover_is_drawn_from_inside_them_alone() {
        let mut mesh = Mesh::default();
        square(&mut mesh, 1, true, DVec3::ZERO, 0., 1);
        square(&mut mesh, 1, true, DVec3::Y, 0., 1);
        let (_, faces, ways) = ordered(&mesh, 4, &[0b10, 0, 0, 0, 0, 0, 0, 0]);
        let drawn = |in_leaves| {
            let seen = Faces::seen(Some(DVec3::Y * 9.), DVec3::ZERO, DVec3::Y, in_leaves);
            (0..COATS)
                .flat_map(|coat| faces.drawn(&ways, coat, seen))
                .map(|run| run.len())
                .sum::<usize>()
        };
        assert_eq!((drawn(false), drawn(true)), (6, 12));
        assert_eq!(faces.of(Coat::Covered), 6..12);
    }
}
