use super::*;
use crate::emote::Texture;

const SIZE: (f32, f32) = (427., 240.);
const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
};

fn editor() -> Editor {
    Editor::new(Clip::blank("", "New emote"), None, 0.)
}

fn library() -> Library {
    let mut library = Library::built_in();
    library.models = vec!["sword".into(), "shield".into()];
    library.imports = vec!["dance.fbx".into()];
    library
}

/// The middle of the widget with this label.
fn middle_of(editor: &Editor, label: &str) -> [f32; 2] {
    let widgets = editor.widgets(SIZE.0, SIZE.1, &library());
    let widget = widgets
        .iter()
        .find(|widget| widget.label == label)
        .unwrap_or_else(|| {
            let labels: Vec<_> = widgets.iter().map(|widget| &widget.label).collect();
            panic!("no widget {label:?} among {labels:?}")
        });
    let [x, y, w, h] = widget.rect;
    [x + w / 2., y + h / 2.]
}

fn click(editor: &mut Editor, label: &str) -> Request {
    let at = middle_of(editor, label);
    let request = editor.press(at, false, SIZE, &library());
    editor.release(at);
    request
}

/// Drags the field with this label `pixels` to the right.
fn drag(editor: &mut Editor, label: &str, pixels: f32, modifiers: Modifiers) {
    let at = middle_of(editor, label);
    editor.press(at, false, SIZE, &library());
    editor.moved([at[0] + pixels, at[1]], SIZE, modifiers);
    editor.release([at[0] + pixels, at[1]]);
}

fn sword() -> Arc<Model> {
    let geometry = serde_json::json!({"minecraft:geometry": [{
        "description": {"texture_width": 16, "texture_height": 16},
        "bones": [
            {"name": "hilt", "pivot": [0, 2, 0],
             "cubes": [{"origin": [-1, 0, -1], "size": [2, 4, 2], "uv": [0, 0]}]},
            {"name": "blade", "parent": "hilt", "pivot": [0, 4, 0],
             "cubes": [{"origin": [-1, 4, 0], "size": [2, 10, 0], "uv": [8, 0]}]},
            {"name": "rightItem", "pivot": [-6, 15, 1],
             "cubes": [{"origin": [-7, 14, 0], "size": [2, 1, 2], "uv": [0, 8]}]}
        ]
    }]});
    let texture =
        Texture::from_png(&crate::emote::model::tests::png(16, 16, [1, 2, 3, 255])).unwrap();
    Arc::new(Model::parse(&geometry, texture).unwrap())
}

const ARM: Target = Target::Bone(Bone::RightArm);

#[test]
fn dragging_a_value_keys_the_bone_at_the_playhead() {
    let mut editor = editor();
    assert_eq!(editor.selected(), Selection::Target(ARM));
    // Stepping the playhead with the keyboard, then dragging pitch 30 pixels: a degree each.
    for _ in 0..6 {
        editor.key(KeyCode::ArrowRight, None, NONE);
    }
    assert_eq!(editor.tick(), 6.);
    drag(&mut editor, "Pitch", -30., NONE);
    let key = editor.clip().key_at(ARM, Channel::Rot, 6.).expect("a key");
    assert_eq!(key.value, [-30., 0., 0.]);
    assert_eq!(key.ease, Ease::InOut);
    // With Shift a pixel is a tenth of a degree, and the other values of the key are kept.
    drag(
        &mut editor,
        "Roll",
        25.,
        Modifiers {
            shift: true,
            ..NONE
        },
    );
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 6.).unwrap().value,
        [-30., 0., 2.5]
    );
    // A second key further on; between them the value is the clip's own blend.
    editor.key(
        KeyCode::ArrowRight,
        None,
        Modifiers {
            shift: true,
            ..NONE
        },
    );
    assert_eq!(editor.tick(), 11.);
    drag(&mut editor, "Pitch", -60., NONE);
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 11.).unwrap().value[0],
        -90.
    );
    assert_eq!(
        editor.clip().track(ARM, Channel::Rot).unwrap().keys().len(),
        2
    );
    // The wheel moves a value five at a time, one with Shift; a right click puts it at rest.
    let at = middle_of(&editor, "Yaw");
    editor.wheel(at, 1., SIZE, &library(), NONE);
    editor.wheel(
        at,
        -1.,
        SIZE,
        &library(),
        Modifiers {
            shift: true,
            ..NONE
        },
    );
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 11.).unwrap().value[1],
        4.5
    );
    editor.press(at, true, SIZE, &library());
    editor.release(at);
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 11.).unwrap().value[1],
        0.
    );
    // A bend is keyed on its own channel, and all of a scale at once from "All".
    drag(&mut editor, "Angle", 45., NONE);
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Bend, 11.).unwrap().value,
        [45., 0., 0.]
    );
    drag(&mut editor, "All", 50., NONE);
    assert_eq!(
        editor
            .clip()
            .key_at(ARM, Channel::Scale, 11.)
            .unwrap()
            .value,
        [1.5; 3]
    );
    // A press that drags nowhere changes nothing and leaves nothing to undo.
    let steps = editor.undo.len();
    drag(&mut editor, "Hinge", 0., NONE);
    assert_eq!(editor.undo.len(), steps);
    assert!(editor.unsaved());
}

#[test]
fn every_change_is_undone_and_redone() {
    let mut editor = editor();
    drag(&mut editor, "Pitch", -30., NONE);
    drag(&mut editor, "Yaw", 10., NONE);
    let after = editor.clip().clone();
    editor.key(
        KeyCode::KeyZ,
        None,
        Modifiers {
            control: true,
            ..NONE
        },
    );
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 0.).unwrap().value,
        [-30., 0., 0.]
    );
    click(&mut editor, "Undo");
    assert!(editor.clip().tracks().is_empty());
    // Nothing more to undo is no error.
    click(&mut editor, "Undo");
    click(&mut editor, "Redo");
    editor.key(
        KeyCode::KeyY,
        None,
        Modifiers {
            control: true,
            ..NONE
        },
    );
    assert_eq!(*editor.clip(), after);
    // A change after undoing drops what was undone.
    click(&mut editor, "Undo");
    drag(&mut editor, "Roll", 5., NONE);
    click(&mut editor, "Redo");
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 0.).unwrap().value,
        [-30., 0., 5.]
    );
}

#[test]
fn keys_are_toggled_eased_copied_and_deleted() {
    let mut editor = editor();
    // "Key" keys the channel as it stands; again takes the key away.
    click(&mut editor, "Key");
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 0.).unwrap().value,
        [0.; 3]
    );
    // Its ease is shown beside it, and a click steps through them.
    for (label, ease) in [
        ("Both", Ease::Step),
        ("Step", Ease::Linear),
        ("Line", Ease::In),
    ] {
        click(&mut editor, label);
        assert_eq!(
            editor.clip().key_at(ARM, Channel::Rot, 0.).unwrap().ease,
            ease
        );
    }
    click(&mut editor, "Key");
    assert!(editor.clip().tracks().is_empty());
    // A pose is copied from one bone and tick and pasted on another.
    drag(&mut editor, "Pitch", -40., NONE);
    drag(&mut editor, "Angle", 20., NONE);
    click(&mut editor, "Copy");
    click(&mut editor, "Left arm");
    editor.key(KeyCode::End, None, NONE);
    assert_eq!(editor.tick(), 40.);
    click(&mut editor, "Paste");
    let left = Target::Bone(Bone::LeftArm);
    assert_eq!(
        editor.clip().key_at(left, Channel::Rot, 40.).unwrap().value,
        [-40., 0., 0.]
    );
    assert_eq!(
        editor
            .clip()
            .key_at(left, Channel::Bend, 40.)
            .unwrap()
            .value,
        [20., 0., 0.]
    );
    // The transport steps between the chosen bone's keys.
    click(&mut editor, "Right arm");
    click(&mut editor, "<");
    assert_eq!(editor.tick(), 0.);
    click(&mut editor, ">");
    assert_eq!(editor.tick(), 0., "the right arm has no later key");
    // "Del key" takes every key of the bone at the playhead.
    click(&mut editor, "Del key");
    assert!(editor.clip().track(ARM, Channel::Rot).is_none());
    assert!(editor.clip().track(ARM, Channel::Bend).is_none());
    assert_eq!(editor.clip().tracks().len(), 2);
}

#[test]
fn the_timeline_scrubs_and_moves_keys() {
    let mut editor = editor();
    drag(&mut editor, "Pitch", -30., NONE);
    let (w, h) = SIZE;
    let (top, _, _) = Editor::timeline_tracks(w, h);
    // The second row is the first channel of the bone: its key at tick 0 is dragged to 10.
    let row = top + 8. + 3.;
    let from = [editor.tick_x(0., w, h), row];
    let to = [editor.tick_x(10., w, h), row];
    editor.press(from, false, SIZE, &library());
    editor.moved(to, SIZE, NONE);
    editor.release(to);
    assert!(editor.clip().key_at(ARM, Channel::Rot, 0.).is_none());
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 10.).unwrap().value,
        [-30., 0., 0.]
    );
    assert_eq!(editor.tick(), 10.);
    // One undo puts the key back where it was.
    click(&mut editor, "Undo");
    assert!(editor.clip().key_at(ARM, Channel::Rot, 0.).is_some());
    // Anywhere else on the timeline takes hold of the playhead.
    let at = [editor.tick_x(25., w, h), top + 2.];
    editor.press(at, false, SIZE, &library());
    assert_eq!(editor.tick(), 25.);
    editor.moved([editor.tick_x(31.4, w, h), top + 2.], SIZE, NONE);
    assert_eq!(editor.tick(), 31.);
    // Past the end it stops at the clip's length.
    editor.moved([w + 50., top + 2.], SIZE, NONE);
    editor.release([w + 50., top + 2.]);
    assert_eq!(editor.tick(), 40.);
    assert_eq!(editor.clip().tracks().len(), 1);
}

#[test]
fn the_clip_itself_is_set_from_its_row() {
    let mut editor = editor();
    click(&mut editor, "Clip");
    assert_eq!(editor.selected(), Selection::Clip);
    // A pixel is a quarter of a tick: 40 pixels make the 40 tick clip 50 long.
    drag(&mut editor, "Length", 40., NONE);
    assert_eq!(editor.clip().length, 50.);
    click(&mut editor, "Loops: no");
    assert!(editor.clip().looping);
    drag(&mut editor, "Loop from", 400., NONE);
    assert_eq!(
        editor.clip().loop_start,
        49.,
        "the loop starts before the end"
    );
    click(&mut editor, "Stop on move: yes");
    click(&mut editor, "Head looks on: yes");
    assert!(!editor.clip().cancel_on_move && !editor.clip().head_follows_look);
    // Shortening the clip brings the playhead and the loop's start back inside it.
    editor.key(KeyCode::End, None, NONE);
    drag(&mut editor, "Length", -160., NONE);
    assert_eq!(editor.clip().length, 10.);
    assert_eq!((editor.tick(), editor.clip().loop_start), (10., 9.));
    // The name is typed after a click on it, a letter at a time.
    click(&mut editor, "New emote");
    for _ in 0..9 {
        editor.key(KeyCode::Backspace, None, NONE);
    }
    for letter in ["H", "i", "§", "!"] {
        editor.key(KeyCode::KeyH, Some(letter), NONE);
    }
    assert_eq!(editor.clip().name, "Hi!");
    // While typing, keys are letters: Space does not start the clip.
    editor.key(KeyCode::Space, Some(" "), NONE);
    assert!(!editor.playing && editor.clip().name == "Hi! ");
    editor.key(KeyCode::Enter, None, NONE);
    editor.key(KeyCode::Space, Some(" "), NONE);
    assert!(editor.playing);
}

#[test]
fn playing_moves_the_playhead_round() {
    let mut editor = editor();
    editor.key(KeyCode::Space, None, NONE);
    editor.advance(0.5);
    assert_eq!(editor.tick(), 10.);
    // A clip that does not loop is shown again from its start.
    editor.advance(1.75);
    assert!((editor.tick() - 5.).abs() < 1e-3, "{}", editor.tick());
    // One that loops comes round to where its loop starts.
    editor.clip.looping = true;
    editor.clip.loop_start = 30.;
    editor.advance(1.75);
    assert!((editor.tick() - 30.).abs() < 1e-3, "{}", editor.tick());
    // Stopped, the playhead rests on a whole tick; a value changed while playing stops it.
    editor.advance(0.26);
    editor.key(KeyCode::Space, None, NONE);
    assert_eq!(editor.tick(), 35.);
    editor.key(KeyCode::Space, None, NONE);
    editor.advance(0.11);
    drag(&mut editor, "Pitch", 10., NONE);
    assert!(!editor.playing);
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 37.).unwrap().value[0],
        10.
    );
}

#[test]
fn models_are_added_placed_and_removed() {
    let mut editor = editor();
    // The list of models opens in place of the bones; choosing one asks for its file.
    click(&mut editor, "Model");
    // Beside the way back, the models folder is a click away.
    assert_eq!(
        click(&mut editor, "Folder"),
        Request::OpenFolder { models: true }
    );
    assert_eq!(
        click(&mut editor, "sword"),
        Request::AttachModel("sword".into())
    );
    editor.attach("sword", sword());
    assert_eq!(editor.selected(), Selection::Target(Target::Model(0)));
    let attached = &editor.clip().models[0];
    assert_eq!(
        (attached.name.as_str(), attached.file.as_deref()),
        ("sword", Some("sword"))
    );
    // A second of the same file takes the next free name.
    editor.attach("sword", sword());
    assert_eq!(editor.clip().models[1].name, "sword2");
    // The model and its own bones are listed after the player's; the bone that is the
    // player's hand is not, as it takes no keys.
    let labels: Vec<String> = editor
        .widgets(SIZE.0, SIZE.1, &library())
        .into_iter()
        .map(|widget| widget.label)
        .collect();
    for label in ["sword", " hilt", " blade", "sword2"] {
        assert!(labels.iter().any(|known| known == label), "{label}");
    }
    assert!(!labels.iter().any(|label| label.contains("rightItem")));
    // What it rides on is stepped through with a click, and back with a right click.
    click(&mut editor, "sword");
    click(&mut editor, "Rides: root");
    assert_eq!(editor.clip().models[0].socket, Socket::Hips);
    let at = middle_of(&editor, "Rides: hips");
    editor.press(at, true, SIZE, &library());
    editor.press(at, true, SIZE, &library());
    assert_eq!(editor.clip().models[0].socket, Socket::LeftShin);
    // A model moves, turns and scales, down to nothing; it has no bend.
    drag(&mut editor, "All", -500., NONE);
    assert_eq!(
        editor
            .clip()
            .key_at(Target::Model(0), Channel::Scale, 0.)
            .unwrap()
            .value,
        [0.; 3]
    );
    assert!(!labels.iter().any(|label| label == "Angle"));
    // One of its bones is chosen and keyed like any other.
    click(&mut editor, " blade");
    let blade = sword().bone("blade").unwrap();
    assert_eq!(
        editor.selected(),
        Selection::Target(Target::ModelBone(0, blade))
    );
    drag(&mut editor, "Roll", 30., NONE);
    assert_eq!(editor.clip().tracks().len(), 2);
    // Removing the model takes its keys; undo brings both back.
    click(&mut editor, "Remove model");
    assert_eq!(editor.clip().models.len(), 1);
    assert!(editor.clip().tracks().is_empty());
    assert_eq!(editor.selected(), Selection::Clip);
    click(&mut editor, "Undo");
    assert_eq!(editor.clip().models.len(), 2);
    assert_eq!(editor.clip().tracks().len(), 2);
    // Undoing past the model's arrival leaves nothing of it chosen.
    editor.select(Target::Model(1));
    for _ in 0..8 {
        click(&mut editor, "Undo");
    }
    assert!(editor.clip().models.is_empty());
    assert_eq!(editor.selected(), Selection::Clip);
}

#[test]
fn the_view_turns_zooms_and_picks() {
    let mut editor = editor();
    let middle = [SIZE.0 / 2. - 20., 100.];
    // A click on the view asks which bone is under it.
    editor.press(middle, false, SIZE, &library());
    assert_eq!(editor.release(middle), Request::Pick(middle));
    editor.select(Target::Bone(Bone::Head));
    assert_eq!(
        editor.selected(),
        Selection::Target(Target::Bone(Bone::Head))
    );
    // A drag turns the camera instead, with either button.
    let (yaw, pitch, distance) = editor.orbit();
    editor.press(middle, false, SIZE, &library());
    editor.moved([middle[0] + 50., middle[1] + 10.], SIZE, NONE);
    assert_eq!(
        editor.release([middle[0] + 50., middle[1] + 10.]),
        Request::None
    );
    let turned = editor.orbit();
    assert!(turned.0 > yaw + 0.3 && turned.1 > pitch);
    editor.press(middle, true, SIZE, &library());
    editor.moved([middle[0] - 50., middle[1]], SIZE, NONE);
    editor.release(middle);
    assert!(editor.orbit().0 < turned.0 - 0.3);
    // The tilt stops short of straight up and down.
    editor.press(middle, true, SIZE, &library());
    editor.moved([middle[0], middle[1] + 5000.], SIZE, NONE);
    editor.release(middle);
    assert!(editor.orbit().1 <= 1.4);
    // The wheel over the view brings the camera nearer, within limits.
    editor.wheel(middle, 1., SIZE, &library(), NONE);
    assert!(editor.orbit().2 < distance);
    for _ in 0..50 {
        editor.wheel(middle, -1., SIZE, &library(), NONE);
    }
    assert_eq!(editor.orbit().2, 9.);
    // None of that changed the clip.
    assert!(!editor.changed && editor.undo.is_empty());
}

#[test]
fn leaving_with_changes_asks_twice_and_saving_clears_them() {
    let mut editor = editor();
    // Unchanged, Escape leaves at once.
    assert_eq!(editor.key(KeyCode::Escape, None, NONE), Request::Close);
    drag(&mut editor, "Pitch", 10., NONE);
    assert_eq!(click(&mut editor, "Close"), Request::None);
    assert!(editor.status.contains("Unsaved"));
    // Another change takes the warning back; then closing twice leaves.
    drag(&mut editor, "Yaw", 10., NONE);
    assert_eq!(editor.key(KeyCode::Escape, None, NONE), Request::None);
    assert_eq!(editor.key(KeyCode::Escape, None, NONE), Request::Close);
    // Saving is asked for by button or Ctrl+S, and once done there is nothing to lose.
    assert_eq!(click(&mut editor, "Save"), Request::Save);
    assert_eq!(
        editor.key(
            KeyCode::KeyS,
            None,
            Modifiers {
                control: true,
                ..NONE
            }
        ),
        Request::Save
    );
    editor.saved("my_emote");
    assert_eq!(editor.id.as_deref(), Some("my_emote"));
    assert_eq!(editor.clip().id, "my_emote");
    assert_eq!(click(&mut editor, "Close"), Request::Close);
}

#[test]
fn the_editor_fits_and_draws_on_every_screen() {
    let widths = [6; 256];
    for size in [(320., 240.), (427., 240.), (640., 360.), (480., 270.)] {
        let mut editor = editor();
        editor.attach("sword", sword());
        for selection in [
            Selection::Clip,
            Selection::Target(ARM),
            Selection::Target(Target::Model(0)),
            Selection::Target(Target::ModelBone(0, 0)),
        ] {
            editor.selected = selection;
            editor.clip.looping = true;
            let widgets = editor.widgets(size.0, size.1, &library());
            for widget in &widgets {
                let [x, y, w, h] = widget.rect;
                assert!(
                    x >= 0. && y >= 0. && x + w <= size.0 && y + h <= size.1,
                    "{:?} at {:?} leaves a {size:?} screen",
                    widget.label,
                    widget.rect
                );
            }
            // No two things that take the mouse lie over one another.
            let taking: Vec<_> = widgets
                .iter()
                .filter(|widget| !matches!(widget.kind, Kind::Text(_)))
                .collect();
            for (index, a) in taking.iter().enumerate() {
                for b in &taking[index + 1..] {
                    let apart = a.rect[0] + a.rect[2] <= b.rect[0]
                        || b.rect[0] + b.rect[2] <= a.rect[0]
                        || a.rect[1] + a.rect[3] <= b.rect[1]
                        || b.rect[1] + b.rect[3] <= a.rect[1];
                    assert!(apart, "{:?} and {:?} overlap at {size:?}", a.label, b.label);
                }
            }
            let mut b = Builder {
                mesh: Default::default(),
                scale: 2.,
                glyph_widths: &widths,
            };
            editor.build(&mut b, size, &library(), Some([size.0 / 2., 100.]));
            assert!(!b.mesh.vertices.is_empty());
            assert!(
                b.mesh
                    .vertices
                    .iter()
                    .all(|vertex| vertex.position.iter().all(|v| v.is_finite()))
            );
        }
    }
}

#[test]
fn another_programs_animation_is_imported_and_made_to_loop() {
    let mut editor = editor();
    drag(&mut editor, "Pitch", -30., NONE);
    editor.saved("mine");
    // The files there are to convert open in place of the bones; choosing one asks for it.
    click(&mut editor, "Import");
    // From here the folder is the emotes folder, where such files go.
    assert_eq!(
        click(&mut editor, "Folder"),
        Request::OpenFolder { models: false }
    );
    assert_eq!(
        click(&mut editor, "dance.fbx"),
        Request::Import("dance.fbx".into())
    );
    // The converted clip takes the place of the one being edited, as a new emote.
    let mut imported = Clip::blank("", "Dance");
    imported.length = 30.;
    let head = Target::Bone(Bone::Head);
    imported.set_key(head, Channel::Rot, 0., [0., 0., 0.], Some(Ease::Linear));
    imported.set_key(head, Channel::Rot, 30., [0., 350., 0.], Some(Ease::Linear));
    editor.load(imported.clone());
    assert_eq!(*editor.clip(), imported);
    assert_eq!((editor.id.as_deref(), editor.tick()), (None, 0.));
    assert_eq!(editor.selected(), Selection::Clip);
    assert!(editor.unsaved());
    // Its end is blended back to its start, the short way round for an angle: 350 degrees
    // is ten short of a full turn, so the head goes on to 360, not back to 0.
    click(&mut editor, "Blend end to start");
    let clip = editor.clip();
    assert!(clip.looping);
    let end = clip.value_at(head, Channel::Rot, 30.);
    assert!((end[1] - 360.).abs() < 1e-3, "{end:?}");
    // Before the blend begins the clip is as it was.
    let before = clip.value_at(head, Channel::Rot, 20.);
    assert!((before[1] - imported.value_at(head, Channel::Rot, 20.)[1]).abs() < 0.01);
    // Undo takes the blend away, and again brings the emote that was being edited back.
    click(&mut editor, "Undo");
    assert_eq!(*editor.clip(), imported);
    click(&mut editor, "Undo");
    assert_eq!(
        editor.clip().key_at(ARM, Channel::Rot, 0.).unwrap().value,
        [-30., 0., 0.]
    );
    // With no files to convert the list says where they go.
    let mut empty = library();
    empty.imports.clear();
    let at = middle_of(&editor, "Import");
    editor.press(at, false, SIZE, &empty);
    assert!(editor.status.contains(".fbx"));
}
