//! The poses of a body using an item against Release 1.0's ModelBiped and RenderPlayer
//! (`data/late-item-use.json`).
use super::*;
use crate::{
    inventory::ItemStack,
    item_use::{Held, Shown},
    world_save::{ItemUse, UseAction},
};
use std::time::Duration;

#[test]
fn late_body_poses_match_java() {
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/late-item-use.json")).unwrap();
    let mut kinds = [0; 3];
    for case in oracle["third"].as_array().unwrap() {
        let number = |key: &str| case[key].as_f64().unwrap() as f32;
        let id = case["item"].as_u64().unwrap() as u16;
        let action = match case["use"].as_str().unwrap() {
            "block" => Some(UseAction::Block),
            "bow" => Some(UseAction::Bow),
            "eat" => Some(UseAction::Eat),
            _ => None,
        };
        if let Some(action) = action {
            kinds[match action {
                UseAction::Block => 0,
                UseAction::Bow => 1,
                _ => 2,
            }] += 1;
        }
        let sneaking = case["sneak"].as_bool().unwrap();
        let start = Instant::now();
        let mut entities = Entities::default();
        entities.update_local(
            "Local",
            crate::protocol::Pose {
                feet: glam::DVec3::ZERO,
                yaw: 0.,
                pitch: 0.,
            },
            sneaking,
            start,
        );
        entities.set_local_swing(number("swing"));
        let stack = ItemStack {
            id,
            count: 1,
            damage: 0,
            enchants: Default::default(),
        };
        entities.set_local_held(Some(stack));
        let entity = entities.tracked.get_mut(&0).unwrap();
        entity.item_use = Held {
            using: action.map(|action| Shown {
                item: ItemUse {
                    action,
                    id,
                    slot: 0,
                    ticks: 10,
                },
                partial: 0.,
            }),
            upright_bow: true,
        };
        let (phase, amount) = (number("phase"), number("amount"));
        let gait = [0., std::f32::consts::PI]
            .map(|half| crate::entities::animation_cos(phase * 0.6662 + half) * 1.4 * amount);
        let angles = ModelAngles {
            body_yaw: 0.,
            head_turn: number("yaw").to_radians(),
            pitch: number("pitch").to_radians(),
        };
        let now = entity.created + Duration::from_secs_f32(number("age") / 20.);
        let pose = models::biped_pose(angles, entity, gait, false, now, false);
        for (ours, java) in pose.arms.iter().zip(case["arms"].as_array().unwrap()) {
            for (ours, java) in ours.iter().zip(java.as_array().unwrap()) {
                let java = java.as_f64().unwrap() as f32;
                assert!((ours - java).abs() < 5e-4, "{case}: {:?}", pose.arms);
            }
        }
        let [x, y, z] = pose.arms[0];
        let ours = Mat4::from_translation(Vec3::from(pose.arm_pivots[0]) / 16.)
            * Mat4::from_quat(Quat::from_euler(glam::EulerRot::ZYX, z, y, x))
            * crate::equipment::hand_transform_using(stack, true, entity.item_use);
        for (ours, java) in ours
            .to_cols_array()
            .iter()
            .zip(case["matrix"].as_array().unwrap())
        {
            let java = java.as_f64().unwrap() as f32;
            assert!((ours - java).abs() < 5e-4, "{case}: {ours} for {java}");
        }
    }
    assert!(kinds.iter().all(|&count| count == 12), "{kinds:?}");
}

/// A world of Beta 1.7.3's rules holds its bow as it always did, and the inventory's player
/// is posed as the one outside.
#[test]
fn late_poses_reach_the_doll_and_leave_beta_alone() {
    let now = Instant::now();
    let mut entities = Entities::default();
    let pose = crate::protocol::Pose {
        feet: glam::DVec3::ZERO,
        yaw: 0.,
        pitch: 0.,
    };
    entities.update_local("Local", pose, false, now);
    let bow = ItemStack {
        id: 261,
        count: 1,
        damage: 0,
        enchants: Default::default(),
    };
    entities.set_local_held(Some(bow));
    let doll = |entities: &Entities| {
        let look = PortraitPose::from_cursor(0., 0.);
        portrait_with_fire(
            &Default::default(),
            None,
            look,
            false,
            entities.tracked.get(&0),
        )
    };
    let corners = |mesh: &Mesh| -> Vec<_> { mesh.vertices.iter().map(|v| v.position).collect() };
    let beta = doll(&entities);
    assert_eq!(
        crate::equipment::hand_transform(bow, true),
        crate::equipment::hand_transform_using(bow, true, Held::default())
    );
    let entity = entities.tracked.get_mut(&0).unwrap();
    entity.item_use.upright_bow = true;
    entity.item_use.using = Some(Shown {
        item: ItemUse {
            action: UseAction::Bow,
            id: 261,
            slot: 0,
            ticks: 20,
        },
        partial: 0.,
    });
    let drawn = doll(&entities);
    assert_ne!(corners(&beta), corners(&drawn));
    // The third picture is a tile of the terrain atlas, not of Beta's sheet of items.
    assert!(beta.vertices.iter().any(|v| v.mode == 17.));
    assert!(drawn.vertices.iter().all(|v| v.mode != 17.));
    assert!(drawn.vertices.iter().any(|v| v.mode == 16.));
}
