use super::*;
#[test]
fn every_block_and_item_is_covered() {
    let reference: Value =
        serde_json::from_str(include_str!("../../../../../data/beta-reference.json")).unwrap();
    let mut world = crate::terrain::Terrain::empty();
    world.chunks.insert((0, 0), crate::chunk::Chunk::new());
    for row in reference["blocks"].as_array().unwrap() {
        let id = row["id"].as_u64().unwrap() as u8;
        assert!(block(id).is_some(), "Missing block {id}");
        for metadata in 0..16 {
            let pos = glam::IVec3::new(8, 64, 8);
            world.set_remote_block(pos, id, metadata);
            let mesh = crate::mesh::Mesh::build_chunk(&world, (0, 0));
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.position.iter().all(|v| v.is_finite())),
                "Nonfinite geometry for {id}:{metadata}"
            );
            for bounds in crate::shapes::collision(pos, id, metadata) {
                assert!(bounds.min.is_finite() && bounds.max.is_finite());
            }
        }
    }
    for row in reference["items"].as_array().unwrap() {
        let id = row["id"].as_u64().unwrap() as u16;
        assert_eq!(u64::from(max_stack(id)), row["max_stack"].as_u64().unwrap());
        assert_eq!(
            u64::from(max_damage(id)),
            row["max_damage"].as_u64().unwrap()
        );
        let widths = [6; 256];
        let mut builder = crate::hud::Builder {
            mesh: Default::default(),
            scale: 1.,
            glyph_widths: &widths,
        };
        builder.item(
            crate::inventory::ItemStack {
                id,
                count: 1,
                damage: 0,
                enchants: Default::default(),
            },
            0.,
            0.,
        );
        assert!(!builder.mesh.indices.is_empty(), "Missing item icon {id}");
    }
}
#[test]
fn java_mining_edges() {
    assert!((strength(278, 49, false, true) - 1. / 10. / 30.).abs() < 1e-8);
    assert!(!harvest(285, 56));
    assert!(harvest(257, 56));
    assert!(!harvest(270, 15));
    assert_eq!(strength(278, 7, false, true), 0.);
    assert!(strength(0, 6, false, true).is_infinite());
    assert_eq!(strength(359, 35, false, true), 5. / 0.8 / 30.);
    assert_eq!(strength(278, 1, true, false), (8_f32 / 5. / 5.) / 1.5 / 30.);
    // Wrong-tool penalty ignores water and ground state in Beta.
    assert_eq!(strength(0, 1, true, false), strength(0, 1, false, true));
    assert_eq!(max_damage(278), 1561);
}
