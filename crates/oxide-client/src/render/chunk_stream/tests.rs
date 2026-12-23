use super::*;
use crate::{block, chunk::Chunk};
use glam::IVec3;
use std::sync::Arc;

fn terrain() -> Terrain {
    let mut result = Terrain::empty();
    let mut chunk = Chunk::new();
    Arc::make_mut(&mut chunk).set_block(IVec3::ZERO, block::STONE, 0);
    result.chunks.insert((0, 0), chunk);
    result
}

#[test]
fn resets_release_old_jobs() -> Result<()> {
    let mut world = terrain();
    let template = Arc::clone(&world.chunks[&(0, 0)]);
    let mut stream = ChunkStream::with_workers(2)?;
    for step in 0..64 {
        // Alternate dimensions and jump far enough that no chunks overlap.
        for key in Vec::from_iter(std::mem::take(&mut world.chunks).keys().copied()) {
            stream.invalidate(&world, key);
        }
        world.lighting.dimension = if step % 2 == 0 { -1 } else { 0 };
        let center = (step * 4096 - 131072, -step * 4096);
        for dx in -1..=1 {
            let key = (center.0 + dx, center.1);
            world.chunks.insert(key, Arc::clone(&template));
            stream.invalidate(&world, key);
        }
        stream.dispatch(&world, center)?;
        assert!(stream.stats().running <= 2);
        assert_eq!(stream.stats().pending, 3);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut accepted = 0;
    while !stream.pending.is_empty() || !stream.running.is_empty() {
        for (key, _) in wait_idle(&mut stream)? {
            assert!(
                world.chunks.contains_key(&key),
                "Old dimension/route mesh survived"
            );
            accepted += 1;
        }
        stream.dispatch(&world, (126976, -258048))?;
        anyhow::ensure!(Instant::now() < deadline, "Final route failed to drain");
    }
    assert_eq!(accepted, 3);
    assert!(stream.stats().discarded > 0);
    assert!(stream.stats().latency_ms > 0.);
    assert!(stream.cancellation.is_empty());
    assert!(stream.dirty_since.is_empty());
    drop(stream);
    assert_eq!(Arc::strong_count(&template), 4); // template and three loaded chunks
    Ok(())
}

#[test]
fn cancelled_mesh_stops_between_columns() {
    let world = terrain();
    let checks = std::cell::Cell::new(0);
    let mesh = crate::mesh::mesh_sections(&world, (0, 0), ALL_SECTIONS, || {
        checks.set(checks.get() + 1);
        checks.get() > 2
    });
    assert!(mesh.is_none());
    assert!(checks.get() < 256);
}

/// Opaque indices across a column's rebuilt sections.
fn indices(sections: &[MeshedSection]) -> usize {
    sections
        .iter()
        .map(|section| section.prepared.opaque.indices.len())
        .sum()
}

fn wait_idle(stream: &mut ChunkStream) -> Result<Vec<ColumnSections>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut result = Vec::new();
    while !stream.running.is_empty() {
        if let Some(mesh) = stream.next_ready()? {
            result.push(mesh);
        }
        anyhow::ensure!(Instant::now() < deadline, "Meshing did not complete");
        thread::sleep(Duration::from_millis(1));
    }
    Ok(result)
}

#[test]
fn reloads_discard_inflight_geometry() -> Result<()> {
    let mut terrain = terrain();
    let mut stream = ChunkStream::with_workers(1)?;
    stream.invalidate(&terrain, (0, 0));
    stream.dispatch(&terrain, (0, 0))?;
    terrain.set_remote_block(IVec3::X, block::STONE, 0);
    stream.invalidate(&terrain, (0, 0));
    assert!(
        wait_idle(&mut stream)?.is_empty(),
        "An old snapshot became visible"
    );
    stream.dispatch(&terrain, (0, 0))?;
    let ready = wait_idle(&mut stream)?;
    // The second stone's geometry, however its faces merged.
    let current = crate::mesh::mesh_sections(&terrain, (0, 0), ALL_SECTIONS, || false);
    let current = indices(&current.unwrap());
    assert!(current > 36, "two stones: {current}");
    assert_eq!(indices(&ready[0].1), current);

    stream.invalidate(&terrain, (0, 0));
    stream.dispatch(&terrain, (0, 0))?;
    let old = terrain.chunks.remove(&(0, 0)).unwrap();
    stream.invalidate(&terrain, (0, 0));
    // Reload the same coordinates before the old worker returns.
    terrain.chunks.insert((0, 0), old);
    terrain.set_remote_block(IVec3::X, block::AIR, 0);
    stream.invalidate(&terrain, (0, 0));
    assert!(
        wait_idle(&mut stream)?.is_empty(),
        "Unloaded geometry was resurrected"
    );
    stream.dispatch(&terrain, (0, 0))?;
    assert_eq!(indices(&wait_idle(&mut stream)?[0].1), 36);
    Ok(())
}

#[test]
fn edits_precede_streaming() -> Result<()> {
    let mut terrain = terrain();
    let chunk = Arc::clone(&terrain.chunks[&(0, 0)]);
    let edited = (2, 0);
    terrain.chunks.insert((1, 0), Arc::clone(&chunk));
    terrain.chunks.insert(edited, chunk);
    let mut stream = ChunkStream::with_workers(2)?;
    for &key in terrain.chunks.keys() {
        stream.invalidate(&terrain, key);
    }
    stream.prioritize_edit(IVec3::new(33, 0, 1));
    stream.dispatch(&terrain, (0, 0))?;
    assert!(stream.running.contains_key(&edited));
    assert!(stream.running.contains_key(&(0, 0)));
    let deadline = Instant::now() + Duration::from_secs(5);
    while stream.ready.len() < 2 {
        stream.receive();
        anyhow::ensure!(Instant::now() < deadline, "Meshing did not complete");
        thread::sleep(Duration::from_millis(1));
    }
    // Model ordinary streaming work finishing first.
    stream.ready.sort_by_key(|done| done.key);
    assert_eq!(stream.next_ready()?.unwrap().0, edited);
    assert_eq!(stream.next_ready()?.unwrap().0, (0, 0));
    Ok(())
}

#[test]
fn mesh_priority_tracks_movement_and_unloads() -> Result<()> {
    let mut terrain = terrain();
    let chunk = Arc::clone(&terrain.chunks[&(0, 0)]);
    let mut stream = ChunkStream::with_workers(1)?;
    for x in -32..=32 {
        terrain.chunks.insert((x, 0), chunk.clone());
        stream.invalidate(&terrain, (x, 0));
        stream.invalidate(&terrain, (x, 0));
    }
    assert_eq!(stream.nearest.len(), 65);
    stream.dispatch(&terrain, (-32, 0))?;
    assert!(stream.running.contains_key(&(-32, 0)));
    wait_idle(&mut stream)?;
    terrain.chunks.remove(&(32, 0));
    stream.invalidate(&terrain, (32, 0));
    assert_eq!(stream.nearest.len(), 63);
    stream.dispatch(&terrain, (32, 0))?;
    assert!(stream.running.contains_key(&(31, 0)));
    Ok(())
}

#[test]
fn bursts_prioritize_nearest_chunks() -> Result<()> {
    let mut terrain = terrain();
    let chunk = Arc::clone(&terrain.chunks[&(0, 0)]);
    for x in 1..50 {
        terrain.chunks.insert((x, 0), Arc::clone(&chunk));
    }
    let mut stream = ChunkStream::with_workers(2)?;
    for _ in 0..20 {
        for &key in terrain.chunks.keys() {
            stream.invalidate(&terrain, key);
        }
    }
    stream.dispatch(&terrain, (25, 0))?;
    assert_eq!(stream.pending.len(), 50);
    assert_eq!(stream.running.len(), 2);
    assert!(stream.running.contains_key(&(25, 0)));
    for _ in 0..20 {
        stream.dispatch(&terrain, (25, 0))?;
        assert!(stream.stats().running <= 2);
        assert!(stream.running.len() <= 2 + MAX_UPLOADS);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut uploaded = 0;
    while uploaded == 0 {
        uploaded = stream.upload_ready(|_, _| thread::sleep(Duration::from_millis(3)))?;
        anyhow::ensure!(Instant::now() < deadline, "No worker results");
        thread::sleep(Duration::from_millis(1));
    }
    // A slow individual upload consumes the frame's time budget.
    assert_eq!(uploaded, 1);
    Ok(())
}

#[test]
fn worker_meshes_ahead_up_to_bound() -> Result<()> {
    let mut terrain = terrain();
    let chunk = Arc::clone(&terrain.chunks[&(0, 0)]);
    for x in 1..40 {
        terrain.chunks.insert((x, 0), Arc::clone(&chunk));
    }
    let mut stream = ChunkStream::with_workers(1)?;
    for &key in terrain.chunks.keys() {
        stream.invalidate(&terrain, key);
    }
    // No uploads: the worker keeps taking jobs until the bound is full.
    let limit = 1 + MAX_UPLOADS;
    let deadline = Instant::now() + Duration::from_secs(5);
    while stream.ready.len() < limit {
        stream.dispatch(&terrain, (0, 0))?;
        assert!(stream.running.len() <= limit);
        anyhow::ensure!(Instant::now() < deadline, "Worker stopped meshing");
        thread::sleep(Duration::from_millis(1));
    }
    stream.dispatch(&terrain, (0, 0))?;
    assert_eq!(stream.stats().running, 0, "dispatched past the bound");
    let mut uploaded = Vec::new();
    while let Some((key, _)) = stream.next_ready()? {
        uploaded.push(key);
    }
    // Nearest first, each column once.
    assert_eq!(
        uploaded,
        (0..limit as i32).map(|x| (x, 0)).collect::<Vec<_>>()
    );
    assert!(stream.running.is_empty());
    assert_eq!(stream.pending.len(), 40 - limit);
    Ok(())
}
