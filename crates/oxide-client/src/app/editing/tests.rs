use super::*;
use emote::{Bone, Target};

#[test]
fn emotes_are_filed_under_plain_names() {
    for (name, stem) in [
        ("Wave", "wave"),
        ("My \"best\" emote!", "my_best_emote"),
        ("  Tip   hat  ", "tip_hat"),
        ("Ünïcödé", "n_c_d"),
        ("???", "emote"),
        ("", "emote"),
        (
            "A name much longer than any file should be given",
            "a_name_much_longer_than_any_file",
        ),
    ] {
        assert_eq!(file_stem(name), stem, "{name:?}");
        assert!(emote::valid_name(&file_stem(name)), "{name:?}");
    }
}

/// A standing player seen from straight in front, a block away at chest height, with the mesh
/// about the camera as the world draws it.
fn player_in_front() -> (Mesh, Vec<entity_mesh::Pick>) {
    let now = std::time::Instant::now();
    let mut entities = entities::Entities::default();
    entities.update_local(
        "Local",
        protocol::Pose {
            feet: glam::DVec3::new(10., 64., 10.),
            yaw: 0.,
            pitch: 0.,
        },
        false,
        now,
    );
    let entity = entities.tracked.get(&0).unwrap();
    // The player faces +Z; the camera stands at Z + 3 looking back at it.
    let camera = glam::DVec3::new(10., 65., 13.);
    entity_mesh::player_picks(entity, now, camera, None)
}

#[test]
fn a_ray_picks_the_nearest_bone_it_meets() {
    let (mesh, picks) = player_in_front();
    let pixel = 0.9375 / 16.;
    // The camera is a block above the feet: heights below are from there.
    let toward =
        |x: f32, height: f32| glam::Vec3::new(x * pixel, height * pixel - 1., -3.).normalize();
    let pick = |direction: glam::Vec3| pick_bone(&mesh, &picks, glam::Vec3::ZERO, direction);
    // Straight at the head (28 pixels up), the chest (18), and a leg (6, two to the side).
    assert_eq!(pick(toward(0., 28.)), Some(Target::Bone(Bone::Head)));
    assert_eq!(pick(toward(0., 18.)), Some(Target::Bone(Bone::Torso)));
    // The player's right is the model's -X, which a player facing the camera has on the
    // camera's left: -X in the world too.
    assert_eq!(pick(toward(-2., 6.)), Some(Target::Bone(Bone::RightLeg)));
    assert_eq!(pick(toward(2., 6.)), Some(Target::Bone(Bone::LeftLeg)));
    assert_eq!(pick(toward(-6., 18.)), Some(Target::Bone(Bone::RightArm)));
    assert_eq!(pick(toward(6., 18.)), Some(Target::Bone(Bone::LeftArm)));
    // Past the player, above it and behind the camera there is nothing.
    assert_eq!(pick(toward(20., 18.)), None);
    assert_eq!(pick(toward(0., 40.)), None);
    assert_eq!(pick(glam::Vec3::Z), None);
    // From the side the near arm hides the body behind it.
    let from_side = glam::Vec3::new(-3., 18. * pixel - 1., -3.);
    assert_eq!(
        pick_bone(&mesh, &picks, from_side, glam::Vec3::X),
        Some(Target::Bone(Bone::RightArm))
    );
}

#[test]
fn a_ray_misses_a_triangle_it_runs_beside() {
    let triangle = [
        glam::Vec3::new(0., 0., -2.),
        glam::Vec3::new(1., 0., -2.),
        glam::Vec3::new(0., 1., -2.),
    ];
    let forward = glam::Vec3::NEG_Z;
    let hit = ray_triangle(glam::Vec3::new(0.25, 0.25, 0.), forward, triangle);
    assert!((hit.unwrap() - 2.).abs() < 1e-5);
    assert_eq!(
        ray_triangle(glam::Vec3::new(0.75, 0.75, 0.), forward, triangle),
        None
    );
    assert_eq!(
        ray_triangle(glam::Vec3::new(0.25, 0.25, 0.), -forward, triangle),
        None
    );
    // A ray along the triangle's own plane never crosses it.
    assert_eq!(
        ray_triangle(glam::Vec3::new(-1., 0.25, -2.), glam::Vec3::X, triangle),
        None
    );
}

/// A folder of this test's own under the system's temporary one, removed when dropped.
struct Folder(std::path::PathBuf);
impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("oxide-editing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn keyed(name: &str) -> emote::Clip {
    let mut clip = emote::Clip::blank("", name);
    clip.set_key(
        Target::Bone(Bone::Head),
        emote::Channel::Rot,
        0.,
        [10., 0., 0.],
        None,
    );
    clip
}

#[test]
fn saving_names_the_file_and_spares_what_is_there() {
    let folder = Folder::new("save");
    // The folder is made on the first save; a new emote is filed under its name.
    let clip = keyed("My Dance");
    assert_eq!(save_clip(&folder.0, &clip, None).as_deref(), Ok("my_dance"));
    // Saved again as the same emote it goes to the same file; as another new one, beside it.
    assert_eq!(
        save_clip(&folder.0, &clip, Some("my_dance")).as_deref(),
        Ok("my_dance")
    );
    assert_eq!(
        save_clip(&folder.0, &clip, None).as_deref(),
        Ok("my_dance_2")
    );
    // What was written is the clip, as the wheel will read it back.
    let library = emote::Library::load(&folder.0);
    assert!(library.problems.is_empty(), "{:?}", library.problems);
    let read = library.find("my_dance").expect("the saved emote");
    assert_eq!(
        (read.name.as_str(), read.tracks()),
        ("My Dance", clip.tracks())
    );
    // A new emote named as a built-in one does not take its place; editing the built-in one
    // itself does, as a file of the same name.
    assert_eq!(
        save_clip(&folder.0, &keyed("Wave"), None).as_deref(),
        Ok("wave_2")
    );
    assert_eq!(
        save_clip(&folder.0, &keyed("Wave"), Some("wave")).as_deref(),
        Ok("wave")
    );
    assert_eq!(
        emote::Library::load(&folder.0)
            .find("wave")
            .unwrap()
            .tracks()
            .len(),
        1
    );
    // A name that is one of the bones of the player cannot be a file: the next free one is.
    assert_eq!(
        save_clip(&folder.0, &keyed("Head"), None).as_deref(),
        Ok("head_2")
    );
    // An Emotecraft file is left as its author made it: the edit goes beside it.
    let original = r#"{"emote": {"endTick": 5, "moves": [{"tick": 0, "head": {"pitch": 1}}]}}"#;
    std::fs::write(folder.0.join("theirs.json"), original).unwrap();
    assert_eq!(
        save_clip(&folder.0, &keyed("Theirs"), Some("theirs")).as_deref(),
        Ok("theirs_edit")
    );
    assert_eq!(
        std::fs::read_to_string(folder.0.join("theirs.json")).unwrap(),
        original
    );
    // An emote that moves nothing, or has no name, is not saved, and says why.
    let empty = emote::Clip::blank("", "Empty");
    assert!(
        save_clip(&folder.0, &empty, None)
            .unwrap_err()
            .contains("Key a bone first")
    );
    assert!(
        save_clip(&folder.0, &keyed("  "), None)
            .unwrap_err()
            .contains("name")
    );
    assert!(!folder.0.join("empty.json").exists());
}

#[test]
fn unsaved_work_is_kept_when_the_editor_is_closed_over() {
    let folder = Folder::new("rescue");
    assert_eq!(
        rescue_clip(&folder.0, &keyed("My Dance"), None)
            .unwrap()
            .as_deref(),
        Some("unsaved_my_dance")
    );
    assert_eq!(
        rescue_clip(&folder.0, &keyed("Wave"), Some("wave"))
            .unwrap()
            .as_deref(),
        Some("unsaved_wave")
    );
    let library = emote::Library::load(&folder.0);
    assert_eq!(
        library.find("unsaved_my_dance").unwrap().name,
        "Unsaved My Dance"
    );
    // The emote it was an edit of is untouched, and nothing is kept of an empty clip.
    assert!(!folder.0.join("wave.json").exists());
    assert_eq!(
        rescue_clip(&folder.0, &emote::Clip::blank("", "Empty"), None).unwrap(),
        None
    );
}
