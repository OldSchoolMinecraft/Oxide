use super::*;
use glam::Mat4;
use std::collections::BTreeSet;

struct Lcg(u64);
impl Lcg {
    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1 << 24) as f32
    }
}

/// Mesh bounds somewhere inside the section's 16³ cell.
fn bounds_in(key: SectionPos, rng: &mut Lcg) -> Bounds {
    let origin = coordinate(key).as_vec3() * 16.;
    let a = Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 16.;
    let b = Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 16.;
    Bounds {
        min: origin + a.min(b).floor(),
        max: origin + a.max(b).ceil(),
    }
}

/// A camera-relative frustum looking along `yaw`/`pitch`, like
/// `Camera::relative_matrix`.
fn frustum(yaw: f32, pitch: f32) -> Frustum {
    let direction = Vec3::new(
        yaw.cos() * pitch.cos(),
        pitch.sin(),
        yaw.sin() * pitch.cos(),
    );
    Frustum::new(
        Mat4::perspective_rh(1.2, 16. / 9., 0.05, 400.)
            * Mat4::look_to_rh(Vec3::ZERO, direction, Vec3::Y),
    )
}

fn brute(view: &View, sections: &BTreeMap<SectionPos, Bounds>) -> BTreeSet<SectionPos> {
    sections
        .iter()
        .filter(|&(_, &b)| section_visible(view, b))
        .map(|(&k, _)| k)
        .collect()
}

fn visited(tree: &SectionOctree, view: &View) -> (BTreeSet<SectionPos>, CullStats) {
    let mut seen = BTreeSet::new();
    let stats = tree.visit(view, |key, leaf, _| {
        assert!(seen.insert(key), "{key:?} twice");
        assert_eq!(tree.leaves[&key], leaf);
    });
    (seen, stats)
}

use std::collections::BTreeMap;

fn world(radius: i32, rng: &mut Lcg) -> BTreeMap<SectionPos, Bounds> {
    let mut sections = BTreeMap::new();
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            for section in 0..8 {
                if rng.unit() < 0.7 {
                    let key = ((cx, cz), section);
                    sections.insert(key, bounds_in(key, rng));
                }
            }
        }
    }
    sections
}

fn check_views(tree: &SectionOctree, sections: &BTreeMap<SectionPos, Bounds>, rng: &mut Lcg) {
    for _ in 0..200 {
        let camera = DVec3::new(
            f64::from(rng.unit() - 0.5) * 400.,
            f64::from(rng.unit()) * 140. - 6.,
            f64::from(rng.unit() - 0.5) * 400.,
        );
        let f = frustum(rng.unit() * 6.3, (rng.unit() - 0.5) * 3.1);
        for (frustum, render_distance) in [(Some(&f), 64.), (Some(&f), 250.), (None, 96.)] {
            let view = View {
                frustum,
                camera,
                render_distance,
            };
            let (seen, stats) = visited(tree, &view);
            assert_eq!(seen, brute(&view, sections), "camera {camera}");
            assert_eq!(stats.sections_visible as usize, seen.len());
        }
    }
}

#[test]
fn matches_section_culling() {
    let mut rng = Lcg(7);
    let mut sections = world(20, &mut rng);
    let mut tree = SectionOctree::default();
    for (&key, &bounds) in &sections {
        tree.insert(key, bounds);
    }
    assert_eq!(tree.len(), sections.len());
    check_views(&tree, &sections, &mut rng);

    // Unload a stripe of columns, remesh others with new bounds, and load
    // a far patch, as streaming does while the player walks.
    let keys: Vec<_> = sections.keys().copied().collect();
    for key in keys {
        let ((cx, _), _) = key;
        if cx % 3 == 0 {
            sections.remove(&key);
            tree.remove(key);
        } else if rng.unit() < 0.3 {
            let bounds = bounds_in(key, &mut rng);
            sections.insert(key, bounds);
            tree.insert(key, bounds);
        }
    }
    for cx in 40..44 {
        for cz in -44..-40 {
            let key = ((cx, cz), 3);
            let bounds = bounds_in(key, &mut rng);
            sections.insert(key, bounds);
            tree.insert(key, bounds);
        }
    }
    assert_eq!(tree.len(), sections.len());
    check_views(&tree, &sections, &mut rng);

    // Everything gone: no roots, and every node is back on the free list.
    for key in sections.keys() {
        tree.remove(*key);
    }
    assert!(tree.roots.is_empty() && tree.leaves.is_empty());
    assert_eq!(tree.free.len(), tree.nodes.len());
    let (seen, _) = visited(
        &tree,
        &View {
            frustum: None,
            camera: DVec3::ZERO,
            render_distance: 1e9,
        },
    );
    assert!(seen.is_empty());
}

#[test]
fn reinsertion_reuses_nodes() {
    let mut tree = SectionOctree::default();
    let mut rng = Lcg(3);
    let keys = [((-1, -1), 0), ((-17, 5), 7), ((16, -16), 4), ((0, 0), 0)];
    for key in keys {
        tree.insert(key, bounds_in(key, &mut rng));
    }
    let all = View {
        frustum: None,
        camera: DVec3::ZERO,
        render_distance: 1e9,
    };
    assert_eq!(visited(&tree, &all).0, keys.into_iter().collect());
    let nodes = tree.nodes.len();
    for _ in 0..10 {
        for key in keys {
            tree.remove(key);
            tree.insert(key, bounds_in(key, &mut rng));
        }
    }
    assert_eq!(tree.nodes.len(), nodes, "freed nodes are reused");
    assert_eq!(visited(&tree, &all).0, keys.into_iter().collect());
}

#[test]
fn rejects_branches_behind_camera() {
    let mut rng = Lcg(11);
    let sections = world(16, &mut rng);
    let mut tree = SectionOctree::default();
    for (&key, &bounds) in &sections {
        tree.insert(key, bounds);
    }
    let f = frustum(0., 0.);
    let view = View {
        frustum: Some(&f),
        camera: DVec3::new(0., 64., 0.),
        render_distance: 256.,
    };
    let (seen, stats) = visited(&tree, &view);
    assert!(
        seen.iter().all(|((cx, _), _)| *cx >= -1),
        "looking towards +X"
    );
    assert!(stats.branches_culled > 0);
    assert!(
        (stats.nodes as usize) < sections.len() / 2,
        "{} nodes for {} sections",
        stats.nodes,
        sections.len()
    );
    assert_eq!(
        stats.sections_visible + stats.sections_skipped + rejected_leaves(&tree, &view),
        sections.len() as u32
    );
}

/// Leaves reached but rejected themselves.
fn rejected_leaves(tree: &SectionOctree, view: &View) -> u32 {
    let stats = tree.visit(view, |_, _, _| {});
    let leaves_tested = stats.nodes - internal_tested(tree, view);
    leaves_tested - stats.sections_visible
}

fn internal_tested(tree: &SectionOctree, view: &View) -> u32 {
    // Count internal nodes the traversal tests: those under no rejected parent.
    let mut count = 0;
    let mut stack: Vec<(u32, u8, bool)> = tree
        .roots
        .values()
        .map(|&r| (r, if view.frustum.is_some() { 63 } else { 0 }, false))
        .collect();
    while let Some((index, planes, near)) = stack.pop() {
        let node = &tree.nodes[index as usize];
        if node.level == 0 {
            continue;
        }
        count += 1;
        if let Some((planes, near)) = classify(view, node.bounds, planes, near, MARGIN) {
            for &c in node.children.iter().filter(|&&c| c != NONE) {
                stack.push((c, planes, near));
            }
        }
    }
    count
}

#[test]
#[ignore = "manual CPU timing; run in release with --nocapture and --test-threads=1"]
fn culling_benchmark() {
    let mut rng = Lcg(5);
    // Far distance: 33×33 columns of 8 sections, all meshed.
    let mut sections = BTreeMap::new();
    for cx in -16..=16 {
        for cz in -16..=16 {
            for section in 0..8 {
                let key = ((cx, cz), section);
                sections.insert(key, bounds_in(key, &mut rng));
            }
        }
    }
    let mut tree = SectionOctree::default();
    let build = std::time::Instant::now();
    for (&key, &bounds) in &sections {
        tree.insert(key, bounds);
    }
    let build = build.elapsed().as_secs_f64() * 1000.;
    let views: Vec<_> = (0..512)
        .map(|_| {
            (
                DVec3::new(
                    f64::from(rng.unit() - 0.5) * 32.,
                    64. + f64::from(rng.unit()) * 20.,
                    f64::from(rng.unit() - 0.5) * 32.,
                ),
                frustum(rng.unit() * 6.3, (rng.unit() - 0.5) * 1.5),
            )
        })
        .collect();
    let mut results = Vec::new();
    for octree in [false, true] {
        let mut times = Vec::new();
        let mut totals = (0_u64, 0_u64, 0_u64);
        for run in 0..7 {
            let start = std::time::Instant::now();
            for (camera, f) in &views {
                let view = View {
                    frustum: Some(f),
                    camera: *camera,
                    render_distance: 256.,
                };
                let mut visible = 0_u32;
                if octree {
                    let stats = tree.visit(&view, |_, _, _| visible += 1);
                    if run == 0 {
                        totals.1 += u64::from(stats.nodes);
                        totals.2 += u64::from(stats.branches_culled);
                    }
                } else {
                    for &bounds in sections.values() {
                        visible += u32::from(section_visible(&view, bounds));
                    }
                    if run == 0 {
                        totals.1 += sections.len() as u64;
                    }
                }
                if run == 0 {
                    totals.0 += u64::from(visible);
                }
                std::hint::black_box(visible);
            }
            times.push(start.elapsed().as_secs_f64() * 1e6 / views.len() as f64);
        }
        times.sort_by(f64::total_cmp);
        let n = views.len() as u64;
        println!(
            "octree={octree} sections={} median={:.1}us/view min={:.1}us visible={} \
                 tested={} branches_culled={} culled={}",
            sections.len(),
            times[3],
            times[0],
            totals.0 / n,
            totals.1 / n,
            totals.2 / n,
            sections.len() as u64 - totals.0 / n,
        );
        results.push(times[3]);
    }
    println!(
        "octree build={build:.2}ms nodes={} time {:+.1}%",
        tree.nodes.len(),
        (results[1] / results[0] - 1.) * 100.
    );
}
