//! Sparse octree over meshed sections for hierarchical view culling.
//!
//! Leaves are 16-block sections at section coordinates (x, section, z); each
//! node above covers 2³ of the level below, up to roots of 16³ sections. Node
//! bounds are the union of their children's mesh bounds, so a node rejected by
//! the view rejects every section under it, and a node wholly inside a frustum
//! plane or the render distance skips that test for its subtree. Sections are
//! inserted, refitted and removed as meshes arrive, so the tree is never rebuilt.
use super::{Bounds, Frustum, SectionPos};
use glam::{DVec3, IVec3, Vec3};
use std::collections::HashMap;

/// Levels below a root; a root covers 2⁴ = 16 sections along each axis.
const LEVELS: u8 = 4;
const NONE: u32 = u32::MAX;
/// Slack for decisions made on a parent's behalf, so a branch is only rejected
/// or trusted when every leaf under it would certainly agree.
const MARGIN: f32 = 0.05;

struct Node {
    bounds: Bounds,
    children: [u32; 8],
    parent: u32,
    level: u8,
    /// The section, for leaves.
    key: SectionPos,
}

/// What the camera sees: the frustum, when culling is on, and the horizontal
/// render distance around `camera`.
pub struct View<'a> {
    pub frustum: Option<&'a Frustum>,
    pub camera: DVec3,
    pub render_distance: f32,
}

/// Traversal work for one query, for the F3 panel and benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CullStats {
    /// Nodes whose bounds were tested, leaves included.
    pub nodes: u32,
    /// Branches rejected above the leaves, and the sections under them.
    pub branches_culled: u32,
    pub sections_skipped: u32,
    pub sections_visible: u32,
}

#[derive(Default)]
pub struct SectionOctree {
    nodes: Vec<Node>,
    free: Vec<u32>,
    roots: HashMap<IVec3, u32>,
    leaves: HashMap<SectionPos, u32>,
    /// Sections under each node, for the skipped-section count.
    counts: Vec<u32>,
}

fn coordinate(((cx, cz), section): SectionPos) -> IVec3 {
    IVec3::new(cx, i32::from(section), cz)
}

fn octant(at: IVec3, level: u8) -> usize {
    let bit = (at >> u32::from(level - 1)) & 1;
    (bit.x | bit.y << 1 | bit.z << 2) as usize
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    Bounds {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

impl SectionOctree {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.leaves.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn alloc(&mut self, key: SectionPos, bounds: Bounds, parent: u32, level: u8) -> u32 {
        let node = Node {
            bounds,
            children: [NONE; 8],
            parent,
            level,
            key,
        };
        if let Some(index) = self.free.pop() {
            self.nodes[index as usize] = node;
            self.counts[index as usize] = 0;
            index
        } else {
            self.nodes.push(node);
            self.counts.push(0);
            self.nodes.len() as u32 - 1
        }
    }

    /// Adds or moves `key` to `bounds`, refitting only its ancestors. Gives its leaf's number:
    /// its own until it is removed, and no greater than there have been nodes.
    pub fn insert(&mut self, key: SectionPos, bounds: Bounds) -> u32 {
        if let Some(&leaf) = self.leaves.get(&key) {
            self.nodes[leaf as usize].bounds = bounds;
            self.refit(self.nodes[leaf as usize].parent);
            return leaf;
        }
        let at = coordinate(key);
        let root_at = at >> u32::from(LEVELS);
        let mut node = match self.roots.get(&root_at) {
            Some(&root) => root,
            None => {
                let root = self.alloc(key, bounds, NONE, LEVELS);
                self.roots.insert(root_at, root);
                root
            }
        };
        // A new section only widens its ancestors, so grow them on the way down.
        while self.nodes[node as usize].level > 0 {
            self.counts[node as usize] += 1;
            let n = &mut self.nodes[node as usize];
            n.bounds = union(n.bounds, bounds);
            let level = self.nodes[node as usize].level;
            let slot = octant(at, level);
            let mut child = self.nodes[node as usize].children[slot];
            if child == NONE {
                child = self.alloc(key, bounds, node, level - 1);
                self.nodes[node as usize].children[slot] = child;
            }
            node = child;
        }
        self.counts[node as usize] = 1;
        self.nodes[node as usize].bounds = bounds;
        self.leaves.insert(key, node);
        node
    }

    /// Removes `key`, freeing branches left empty.
    pub fn remove(&mut self, key: SectionPos) {
        let Some(leaf) = self.leaves.remove(&key) else {
            return;
        };
        let at = coordinate(key);
        let mut ancestor = self.nodes[leaf as usize].parent;
        while ancestor != NONE {
            self.counts[ancestor as usize] -= 1;
            ancestor = self.nodes[ancestor as usize].parent;
        }
        let mut node = leaf;
        loop {
            let parent = self.nodes[node as usize].parent;
            self.free.push(node);
            if parent == NONE {
                self.roots.remove(&(at >> u32::from(LEVELS)));
                break;
            }
            let slot = octant(at, self.nodes[parent as usize].level);
            self.nodes[parent as usize].children[slot] = NONE;
            if self.counts[parent as usize] > 0 {
                self.refit(parent);
                break;
            }
            node = parent;
        }
    }

    /// Recomputes bounds from `node` up, stopping once an ancestor is
    /// unchanged: the bounds above it were already consistent.
    fn refit(&mut self, mut node: u32) {
        while node != NONE {
            let n = &self.nodes[node as usize];
            let bounds = n
                .children
                .iter()
                .filter(|&&c| c != NONE)
                .map(|&c| self.nodes[c as usize].bounds)
                .reduce(union)
                .expect("internal nodes keep a child");
            let same = bounds.min == n.bounds.min && bounds.max == n.bounds.max;
            let parent = n.parent;
            self.nodes[node as usize].bounds = bounds;
            if same {
                break;
            }
            node = parent;
        }
    }

    /// The bounds of a section's leaf.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bounds(&self, leaf: u32) -> Bounds {
        self.nodes[leaf as usize].bounds
    }

    /// Calls `visit` for every section in view with its leaf and its bounds. Leaves get exactly the test of
    /// [`section_visible`]; branches are skipped or trusted only with `MARGIN`.
    pub fn visit(&self, view: &View, mut visit: impl FnMut(SectionPos, u32, Bounds)) -> CullStats {
        let mut stats = CullStats::default();
        let all_planes = if view.frustum.is_some() { 0b11_1111 } else { 0 };
        // Depth-first; at most 8 pending children per level.
        let mut stack = [(0_u32, 0_u8, false); 8 * LEVELS as usize + 1];
        for &root in self.roots.values() {
            let mut len = 1;
            stack[0] = (root, all_planes, false);
            while len > 0 {
                len -= 1;
                let (index, planes, near) = stack[len];
                let node = &self.nodes[index as usize];
                stats.nodes += 1;
                let leaf = node.level == 0;
                let margin = if leaf { 0. } else { MARGIN };
                let Some((planes, near)) = classify(view, node.bounds, planes, near, margin) else {
                    if !leaf {
                        stats.branches_culled += 1;
                        stats.sections_skipped += self.counts[index as usize];
                    }
                    continue;
                };
                if leaf {
                    stats.sections_visible += 1;
                    visit(node.key, index, node.bounds);
                    continue;
                }
                for &child in node.children.iter().filter(|&&c| c != NONE) {
                    stack[len] = (child, planes, near);
                    len += 1;
                }
            }
        }
        stats
    }
}

/// Camera-relative bounds, rounded exactly as the per-section test always did.
fn relative(bounds: Bounds, camera: DVec3) -> Bounds {
    Bounds {
        min: (bounds.min.as_dvec3() - camera).as_vec3(),
        max: (bounds.max.as_dvec3() - camera).as_vec3(),
    }
}

/// The per-section test: within the horizontal render distance and, when
/// culling, inside the frustum. Branches use the same arithmetic.
#[cfg(test)]
pub fn section_visible(view: &View, bounds: Bounds) -> bool {
    let planes = if view.frustum.is_some() { 0b11_1111 } else { 0 };
    classify(view, bounds, planes, false, 0.).is_some()
}

/// `None` when `bounds` is out of view; otherwise the frustum planes still to
/// test below it and whether it is wholly within the render distance.
fn classify(
    view: &View,
    bounds: Bounds,
    mut planes: u8,
    mut near: bool,
    margin: f32,
) -> Option<(u8, bool)> {
    let bounds = relative(bounds, view.camera);
    if !near {
        let delta = bounds.center().abs();
        let extent = (bounds.max - bounds.min) * 0.5;
        if (delta.x - extent.x).max(delta.z - extent.z) > view.render_distance + margin {
            return None;
        }
        let far = bounds.max.max(-bounds.min);
        near = margin > 0. && far.x.max(far.z) <= view.render_distance - margin;
    }
    if let Some(frustum) = view.frustum {
        for (i, plane) in frustum.0.iter().enumerate() {
            if planes & 1 << i == 0 {
                continue;
            }
            let normal = plane.truncate();
            let positive = normal.cmpge(Vec3::ZERO);
            // The corner furthest along the normal, exactly as `Frustum::contains`.
            let far = Vec3::select(positive, bounds.max, bounds.min);
            if normal.dot(far) + plane.w < -0.001 - margin {
                return None;
            }
            let near_corner = Vec3::select(positive, bounds.min, bounds.max);
            if margin > 0. && normal.dot(near_corner) + plane.w >= margin {
                planes &= !(1 << i);
            }
        }
    }
    Some((planes, near))
}

#[cfg(test)]
mod tests;
