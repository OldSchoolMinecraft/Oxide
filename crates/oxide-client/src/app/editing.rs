//! The emote editor in the game (`ui::emote_editor`): opening it from the wheel, the camera that
//! turns about the player, the bone under the pointer, and saving to the emotes folder.

use super::*;
use emote_editor::{Editor, Modifiers, Request};

/// How high above the feet the camera looks.
const LOOK_AT: f64 = 1.0;

/// A file name for an emote called `name`: its letters and digits in lower case, the rest as
/// underscores.
fn file_stem(name: &str) -> String {
    let mut stem = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            stem.push(c.to_ascii_lowercase());
        } else if !stem.ends_with('_') && !stem.is_empty() {
            stem.push('_');
        }
    }
    let stem = stem.trim_end_matches('_');
    let stem: String = stem.chars().take(32).collect();
    if stem.is_empty() {
        "emote".into()
    } else {
        stem
    }
}

/// Where a ray from `origin` along `direction` meets the triangle, as a distance along it.
fn ray_triangle(
    origin: glam::Vec3,
    direction: glam::Vec3,
    [a, b, c]: [glam::Vec3; 3],
) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = direction.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let t = origin - a;
    let u = t.dot(p) / det;
    let q = t.cross(ab);
    let v = direction.dot(q) / det;
    let distance = ac.dot(q) / det;
    (u >= 0. && v >= 0. && u + v <= 1. && distance > 0.).then_some(distance)
}

/// The bone of `picks` whose vertices in `mesh` a ray meets first.
pub(crate) fn pick_bone(
    mesh: &Mesh,
    picks: &[entity_mesh::Pick],
    origin: glam::Vec3,
    direction: glam::Vec3,
) -> Option<emote::Target> {
    let point = |index: u32| glam::Vec3::from_array(mesh.vertices[index as usize].position);
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|triangle| {
            let distance = ray_triangle(origin, direction, triangle.map(point))?;
            let pick = picks
                .iter()
                .find(|pick| pick.vertices.contains(&(triangle[0] as usize)))?;
            Some((distance, pick.target))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, target)| target)
}

/// Writes `clip` to `folder` and returns the file's name without its extension: `id` when the
/// clip already has a file, else one made from its name that takes no other emote's place.
/// A clip with nothing keyed, or no name, is refused with the reason.
pub(crate) fn save_clip(
    folder: &std::path::Path,
    clip: &emote::Clip,
    id: Option<&str>,
) -> Result<String, String> {
    if clip.tracks().is_empty() {
        return Err("Key a bone first: an emote that moves nothing is not saved".into());
    }
    if clip.name.trim().is_empty() {
        return Err("Give the emote a name first".into());
    }
    // An Emotecraft file is someone's original: the edited clip goes beside it.
    let emotecraft = |id: &str| {
        crate::fs::read_to_string(folder.join(format!("{id}.json")))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|json| json["emote"].is_object())
    };
    let id = match id {
        Some(id) if !emotecraft(id) => id.to_owned(),
        other => {
            let stem = match other {
                Some(id) => file_stem(&format!("{id}_edit")),
                None => file_stem(&clip.name),
            };
            // A new emote takes no other's place, in the folder or among the built-in.
            (1..)
                .map(|n| {
                    if n == 1 {
                        stem.clone()
                    } else {
                        format!("{stem}_{n}")
                    }
                })
                .find(|id| {
                    emote::valid_name(id)
                        && !emote::Library::is_built_in(id)
                        && !crate::fs::exists(&folder.join(format!("{id}.json")))
                })
                .expect("a free file name")
        }
    };
    crate::fs::create_dir_all(folder)
        .and_then(|()| crate::fs::write(folder.join(format!("{id}.json")), clip.to_json(false)))
        .map_err(|error| format!("Could not save: {error}"))?;
    Ok(id)
}

/// Keeps a clip whose editor was closed over it, as `unsaved_<name>.json`, where the wheel
/// finds it. `None` when it has nothing keyed to keep.
pub(crate) fn rescue_clip(
    folder: &std::path::Path,
    clip: &emote::Clip,
    id: Option<&str>,
) -> std::io::Result<Option<String>> {
    if clip.tracks().is_empty() {
        return Ok(None);
    }
    let stem = file_stem(id.unwrap_or(&clip.name));
    let id: String = format!("unsaved_{stem}").chars().take(32).collect();
    let mut kept = clip.clone();
    kept.name = emote::display_name(&format!("Unsaved {}", clip.name));
    crate::fs::create_dir_all(folder)?;
    crate::fs::write(folder.join(format!("{id}.json")), kept.to_json(false))?;
    Ok(Some(id))
}

impl App {
    fn editor_modifiers(&self) -> Modifiers {
        let held = |keys: [KeyCode; 2]| keys.iter().any(|key| self.keys.contains(key));
        Modifiers {
            shift: held([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            control: held([KeyCode::ControlLeft, KeyCode::ControlRight]),
        }
    }

    /// The GUI's scale and size, and the pointer in its pixels.
    fn editor_screen(&self) -> Option<((f32, f32), [f32; 2])> {
        let size = self.window.as_ref()?.inner_size();
        let (scale, gui) = hud::gui_size((size.width, size.height));
        Some((gui, self.cursor.map(|v| v / scale)))
    }

    /// Opens the editor on `clip`, or on a new emote. It needs the player's own body in the
    /// world to pose.
    pub(super) fn open_emote_editor(&mut self, clip: Option<Arc<emote::Clip>>) {
        let now = Instant::now();
        self.emote_wheel.close();
        let Some(local) = self.local_entities.tracked.get_mut(&0) else {
            return;
        };
        if !matches!(local.kind, entities::Kind::Player(_))
            || local.riding.is_some()
            || local.sleeping.is_some()
        {
            return;
        }
        local.emote = None;
        let body_yaw = local.model_angles(now).body_yaw;
        if self.emote_shared {
            self.emote_shared = false;
            if let Some(session) = &self.remote {
                session.share_emote_stop();
            }
        }
        let (clip, id) = match clip {
            Some(clip) => ((*clip).clone(), Some(clip.id.clone())),
            None => (emote::Clip::blank("", "New emote"), None),
        };
        self.emote_editor = Some(Editor::new(clip, id, body_yaw));
        // The player is drawn from outside for as long as the editor is open.
        self.emote_editor_view = self.emote_view.take().unwrap_or(self.perspective);
        self.perspective = camera::Perspective::Rear;
        self.gui.screen = gui::Screen::EmoteEditor;
        self.capture(false);
    }

    /// Leaves the editor for the game.
    pub(super) fn close_emote_editor(&mut self) {
        self.drop_emote_editor();
        if self.gui.screen == gui::Screen::EmoteEditor {
            self.gui.screen = gui::Screen::Game;
            self.capture(true);
        }
    }

    /// Ends the editor's hold on the camera and the player's pose.
    fn drop_emote_editor(&mut self) {
        if self.emote_editor.take().is_some() {
            self.perspective = self.emote_editor_view;
            if let Some(local) = self.local_entities.tracked.get_mut(&0) {
                local.emote = None;
            }
        }
    }

    /// Another screen took the editor's place (the player died, the server went away) with
    /// work unsaved: the clip is kept in the emotes folder under a name of its own, to be
    /// opened again from the wheel.
    fn rescue_emote(&mut self) {
        let Some(editor) = &self.emote_editor else {
            return;
        };
        if !editor.unsaved() {
            return;
        }
        match rescue_clip(&emotes::emote_folder(), editor.clip(), editor.id.as_deref()) {
            Ok(Some(id)) => println!("The emote being edited was kept as emotes/{id}.json"),
            Ok(None) => {}
            Err(error) => eprintln!("The emote being edited could not be kept: {error}"),
        }
    }

    /// Each frame while the editor is open: the playhead moves and the player holds the clip's
    /// pose at it. False once the editor is closed, or another screen took its place.
    pub(super) fn update_emote_editor(&mut self, now: Instant, seconds: f32) -> bool {
        if self.emote_editor.is_none() {
            return false;
        }
        if self.gui.screen != gui::Screen::EmoteEditor {
            self.rescue_emote();
            self.drop_emote_editor();
            return false;
        }
        let Some(editor) = &mut self.emote_editor else {
            return false;
        };
        editor.advance(seconds);
        let (clip, tick) = (editor.shown(), editor.tick());
        if let Some(local) = self.local_entities.tracked.get_mut(&0) {
            local.emote = Some(emote::Playing::held(clip, tick, now));
        }
        true
    }

    /// The editor's camera in place of the player's own view: about the player, as the editor
    /// has it turned.
    pub(super) fn emote_editor_camera(&self) -> Option<Camera> {
        let (yaw, pitch, distance) = self.emote_editor.as_ref()?.orbit();
        let target = self.player.feet + glam::DVec3::Y * LOOK_AT;
        let offset = glam::DVec3::new(
            f64::from(-yaw.sin() * pitch.cos()),
            f64::from(pitch.sin()),
            f64::from(yaw.cos() * pitch.cos()),
        ) * f64::from(distance);
        let mut view = self.camera.clone();
        view.disable_bobbing();
        view.look_at((target + offset).as_vec3(), target.as_vec3());
        Some(view)
    }

    fn emote_editor_request(&mut self, request: Request) {
        match request {
            Request::None => {}
            Request::Close => self.close_emote_editor(),
            Request::Save => self.save_emote(),
            Request::Pick(point) => self.pick_emote_bone(point),
            Request::Import(file) => {
                self.import_emote_file(&emotes::emote_folder().join(file));
            }
            Request::OpenFolder { models } => {
                let folder = emotes::emote_folder();
                let folder = if models {
                    emote::models_folder(&folder)
                } else {
                    folder
                };
                // Made if it is not there yet, so there is somewhere to put the first file.
                let opened = crate::fs::create_dir_all(&folder)
                    .map_err(anyhow::Error::from)
                    .and_then(|()| super::menu::open_folder(&folder));
                if let Some(editor) = &mut self.emote_editor {
                    editor.say(match opened {
                        Ok(()) => format!("Opened {}", folder.display()),
                        Err(error) => format!("Could not open {}: {error:#}", folder.display()),
                    });
                }
            }
            Request::AttachModel(file) => {
                let models = emote::ModelFolder::new(emote::models_folder(&emotes::emote_folder()));
                let model = emote::ModelFiles::model(&models, &file);
                if let Some(editor) = &mut self.emote_editor {
                    match model {
                        Ok(model) => editor.attach(&file, model),
                        Err(error) => editor.say(format!("{error:#}")),
                    }
                }
            }
        }
    }

    /// Converts another program's animation file (`emote::import`) and puts the clip in the
    /// editor, named after the file.
    pub(super) fn import_emote_file(&mut self, path: &std::path::Path) {
        let Some(editor) = &mut self.emote_editor else {
            return;
        };
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Imported");
        let clip = crate::fs::read(path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| emote::import("", name, &bytes));
        match clip {
            Ok(clip) => editor.load(clip),
            Err(error) => editor.say(format!("{name}: {error:#}")),
        }
    }

    /// Chooses the bone drawn under `point` (GUI pixels).
    fn pick_emote_bone(&mut self, point: [f32; 2]) {
        let Some(((w, h), _)) = self.editor_screen() else {
            return;
        };
        let (Some(view), Some(local)) = (
            self.emote_editor_camera(),
            self.local_entities.tracked.get(&0),
        ) else {
            return;
        };
        let (mesh, picks) = entity_mesh::player_picks(
            local,
            Instant::now(),
            view.precise_position(),
            self.hud.look,
        );
        // The pointer's ray, from the near plane to the far one, about the camera.
        let inverse = view.relative_matrix(w / h.max(1.)).inverse();
        let ndc = [point[0] / w * 2. - 1., 1. - point[1] / h * 2.];
        let near = inverse.project_point3(glam::Vec3::new(ndc[0], ndc[1], 0.));
        let far = inverse.project_point3(glam::Vec3::new(ndc[0], ndc[1], 1.));
        let hit = pick_bone(&mesh, &picks, near, (far - near).normalize_or_zero());
        if let (Some(target), Some(editor)) = (hit, &mut self.emote_editor) {
            editor.select(target);
        }
    }

    /// Where the editor's chosen bone is on the screen, in GUI pixels: the middle of what
    /// draws it.
    fn emote_editor_marker(&self, view: &Camera, (w, h): (f32, f32)) -> Option<[f32; 2]> {
        use emote::Target;
        let emote_editor::Selection::Target(target) = self.emote_editor.as_ref()?.selected() else {
            return None;
        };
        let local = self.local_entities.tracked.get(&0)?;
        let (mesh, picks) = entity_mesh::player_picks(
            local,
            Instant::now(),
            view.precise_position(),
            self.hud.look,
        );
        let chosen = |pick: &entity_mesh::Pick| match (target, pick.target) {
            // The whole body is everything; a model is all of its bones.
            (Target::Bone(emote::Bone::Root), _) => true,
            (Target::Model(model), Target::ModelBone(of, _)) => model == of,
            (target, picked) => target == picked,
        };
        let points: Vec<glam::Vec3> = picks
            .iter()
            .filter(|pick| chosen(pick))
            .flat_map(|pick| &mesh.vertices[pick.vertices.clone()])
            .map(|vertex| glam::Vec3::from_array(vertex.position))
            .collect();
        if points.is_empty() {
            return None;
        }
        let middle = points.iter().sum::<glam::Vec3>() / points.len() as f32;
        let clip = view.relative_matrix(w / h.max(1.)) * middle.extend(1.);
        (clip.w > 1e-4).then(|| {
            [
                (clip.x / clip.w + 1.) / 2. * w,
                (1. - clip.y / clip.w) / 2. * h,
            ]
        })
    }

    /// Writes the editor's clip to the emotes folder, under the file it came from or one named
    /// after it.
    fn save_emote(&mut self) {
        let Some(editor) = &mut self.emote_editor else {
            return;
        };
        match save_clip(&emotes::emote_folder(), editor.clip(), editor.id.as_deref()) {
            Ok(id) => {
                editor.saved(&id);
                self.reload_emotes();
            }
            Err(problem) => editor.say(problem),
        }
    }

    /// The left or right mouse button over the editor.
    pub(super) fn emote_editor_button(&mut self, right: bool, pressed: bool) {
        let Some((size, mouse)) = self.editor_screen() else {
            return;
        };
        let Some(editor) = &mut self.emote_editor else {
            return;
        };
        let request = if pressed {
            editor.press(mouse, right, size, &self.emotes)
        } else {
            editor.release(mouse)
        };
        self.emote_editor_request(request);
    }

    pub(super) fn emote_editor_moved(&mut self) {
        let modifiers = self.editor_modifiers();
        if let (Some((size, mouse)), Some(editor)) = (self.editor_screen(), &mut self.emote_editor)
        {
            editor.moved(mouse, size, modifiers);
        }
    }

    pub(super) fn emote_editor_wheel(&mut self, notches: f32) {
        let modifiers = self.editor_modifiers();
        if let (Some((size, mouse)), Some(editor)) = (self.editor_screen(), &mut self.emote_editor)
        {
            editor.wheel(mouse, notches, size, &self.emotes, modifiers);
        }
    }

    pub(super) fn emote_editor_key(&mut self, key: KeyCode, text: Option<&str>) {
        let modifiers = self.editor_modifiers();
        let Some(editor) = &mut self.emote_editor else {
            return;
        };
        let request = editor.key(key, text, modifiers);
        self.emote_editor_request(request);
    }

    /// The editor's panels over the world, while it is open.
    pub(super) fn emote_editor_mesh(&self, view: &Camera, size: (u32, u32)) -> Option<Mesh> {
        let editor = self.emote_editor.as_ref()?;
        let (scale, gui) = hud::gui_size(size);
        let mut b = hud::Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths: &self.atlas.ui.glyph_widths,
        };
        editor.build(
            &mut b,
            gui,
            &self.emotes,
            self.emote_editor_marker(view, gui),
        );
        Some(b.mesh)
    }
}

#[cfg(test)]
mod tests;
