use super::*;
use crate::biome::JavaRandom;

/// Whatever is done to it, it answers as a `BTreeMap` does, also when chunks lie so far
/// apart that they want the same place in the table.
#[test]
fn it_is_a_btree_map() {
    for (seed, spread, places) in [(1, 6, 12), (2, 40, 40), (3, 300, 2), (4, 1 << 20, 3)] {
        let mut random = JavaRandom::new(seed);
        let (mut map, mut tree) = (ChunkMap::new(), BTreeMap::new());
        for step in 0..20_000 {
            let mut at = || {
                let near = random.int(places) as i32;
                let far = random.int(3) as i32 - 1;
                near + far * spread / 128 * 128 - 3
            };
            let key = (at(), at());
            // Now more come than go, now more go.
            match (random.int(8), step / 2000 % 2) {
                (0..4, 0) | (0..2, _) => {
                    let chunk = Chunk::new();
                    let old = tree.insert(key, chunk.clone());
                    let was = map.insert(key, chunk);
                    assert_eq!(old.map(|c| Arc::as_ptr(&c)), was.map(|c| Arc::as_ptr(&c)));
                }
                (4..6, 0) | (2..6, _) => {
                    let (old, was) = (tree.remove(&key), map.remove(&key));
                    assert_eq!(old.map(|c| Arc::as_ptr(&c)), was.map(|c| Arc::as_ptr(&c)));
                }
                (6, _) => {
                    let chunk = tree.entry(key).or_insert_with(Chunk::new);
                    let other = map.get_or_insert_with(key, || chunk.clone());
                    assert!(Arc::ptr_eq(chunk, other));
                }
                _ => {
                    assert_eq!(tree.contains_key(&key), map.contains_key(&key));
                    let same = |a: &Arc<Chunk>, b: &Arc<Chunk>| Arc::ptr_eq(a, b);
                    match (tree.get_mut(&key), map.get_mut(&key)) {
                        (Some(a), Some(b)) => assert!(same(a, b)),
                        (a, b) => assert!(a.is_none() && b.is_none()),
                    }
                }
            }
            assert_eq!(tree.len(), map.len());
            if step % 97 == 0 {
                assert!(tree.keys().eq(map.keys()));
                assert!((tree.iter().zip(&map)).all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(a.1, b.1)));
                assert!(tree.keys().all(|key| Arc::ptr_eq(&tree[key], &map[key])));
                let keys = (-2, 0)..=(5, 5);
                assert!(
                    tree.range(keys.clone())
                        .map(|(k, _)| k)
                        .eq(map.range(keys).map(|(k, _)| k))
                );
            }
        }
    }
}
