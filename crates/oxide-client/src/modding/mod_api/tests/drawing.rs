//! What a mod draws with: clips, fonts of its own, the world, and the form's widgets.

use super::*;
use crate::modding::mod_ui::Source;

/// Runs the HUD layers of `main` once, on a window 400 by 200.
fn drawn(main: &str, images: &[(&str, Vec<u8>)]) -> Rc<RefCell<ModState>> {
    let (vm, state, view) = running_with(main, images);
    view.borrow_mut().gui = (400., 200.);
    let mut errors = Vec::new();
    vm.draw_hud(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    state
}

#[test]
fn a_clip_cuts_shapes_and_their_pictures() {
    let state = drawn(
        r#"
        local dot = oxide.assets.image("dot.png")
        oxide.ui.hud("a", function(d)
            d:clip(10, 10, 20, 20)
            d:image(dot, 0, 0, 20, 20)         -- its lower right quarter
            d:rect(50, 50, 10, 10)             -- nothing
            d:clip(0, 0, 15, 100)
            d:rect(0, 0, 100, 100)             -- 10 to 15 across, 10 to 30 down
            d:unclip()
            d:unclip()
            d:rect(50, 50, 10, 10)
            print(pcall(d.unclip, d))
        end)
        "#,
        &[("dot.png", png(4, 4, [255; 4]))],
    );
    let state = state.borrow();
    let area = |vertices: &[crate::modding::mod_ui::Vertex]| {
        let low = vertices.iter().fold([f32::MAX; 2], |low, v| {
            [low[0].min(v.position[0]), low[1].min(v.position[1])]
        });
        let high = vertices.iter().fold([f32::MIN; 2], |high, v| {
            [high[0].max(v.position[0]), high[1].max(v.position[1])]
        });
        [low[0], low[1], high[0], high[1]]
    };
    let list = &state.draw;
    let of = |batch: usize| -> Vec<_> {
        let range = list.batches[batch].indices.clone();
        list.indices[range.start as usize..range.end as usize]
            .iter()
            .map(|at| list.vertices[*at as usize])
            .collect()
    };
    assert_eq!(area(&of(0)), [10., 10., 20., 20.]);
    // The picture is cut, not squeezed: what is left begins half way across it.
    assert!(
        of(0)
            .iter()
            .all(|v| v.uv.iter().all(|uv| *uv >= 0.5 - 1e-6))
    );
    let rects = of(1);
    assert_eq!(area(&rects[..6]), [10., 10., 15., 30.]);
    assert_eq!(area(&rects[6..]), [50., 50., 60., 60.]);
    assert!(state.log[0].1.contains("d:unclip without a d:clip"));
}

#[test]
fn a_clip_turns_with_the_transform() {
    let state = drawn(
        r#"
        oxide.ui.hud("a", function(d)
            d:push()
            d:translate(100, 100)
            d:rotate(45)
            d:clip(-10, -10, 20, 20)
            d:pop()
            d:rect(0, 0, 400, 200)
            d:unclip()
        end)
        "#,
        &[],
    );
    let state = state.borrow();
    // A square on its corner: four corners, each as far from the middle.
    assert_eq!(state.draw.vertices.len(), 4);
    for vertex in &state.draw.vertices {
        let [x, y] = vertex.position;
        let far = ((x - 100.).powi(2) + (y - 100.).powi(2)).sqrt();
        assert!((far - 200_f32.sqrt()).abs() < 1e-3, "{far}");
    }
}

#[test]
fn a_font_of_the_mods_own_is_as_wide_as_its_letters() {
    // Two cells of 8 by 8: an `a` three pixels wide and a `b` of all eight.
    let mut sheet = image::RgbaImage::new(16, 8);
    for y in 0..8 {
        for x in (0..3).chain(8..16) {
            sheet.put_pixel(x, y, image::Rgba([255; 4]));
        }
    }
    let mut bytes = Vec::new();
    sheet
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    let state = drawn(
        r#"
        local font = oxide.assets.font("font.png", { columns = 2, rows = 1, chars = "ab", height = 16, spacing = 2 })
        print(font.height, font:measure("a"), font:measure("b"), font:measure("ab?§c"))
        print(pcall(oxide.assets.font, "font.png", { columns = 0 }))
        print(pcall(oxide.assets.font, "none.png"))
        oxide.ui.hud("a", function(d)
            print(d:measure("ab", font))
            d:text(10, 20, "a§cb", 0x0000FF, { font = font, shadow = false })
        end)
        "#,
        &[("font.png", bytes)],
    );
    let state = state.borrow();
    let log: Vec<&str> = state.log.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(log[0], "16 8 18 26");
    assert!(log[1].contains("columns is a whole number") && log[2].contains("no such image"));
    assert_eq!(log[3], "26");
    let vertices = &state.draw.vertices;
    assert_eq!(vertices.len(), 8);
    assert_eq!(vertices[3].position, [10., 20.]);
    assert_eq!(vertices[1].position, [16., 36.]);
    assert_eq!(vertices[4].position, [18., 36.]);
    // The colour asked for, then the code's.
    assert_eq!(vertices[0].color, [0, 0, 255, 255]);
    assert_eq!(vertices[4].color, [255, 85, 85, 255]);
}

#[test]
fn layers_in_the_world_fill_the_world_list() {
    let main = r#"
        oxide.render.world("marks", function(w)
            w:box(1, 64, 1, 2, 65, 2, { color = 0xFF0000, alpha = 0.5 })
            w:line(0, 64, 0, 5, 64, 0, { through = true, width = 0.1 })
            w:text(5, 66, 5, "hi", { color = 0x00FF00, light = 0.5 })
            w:image(oxide.assets.game("items"), 5, 65, 5, 1, 1, { u1 = 1 / 16, v1 = 1 / 16 })
            w:item(1, 3, 65, 3)
            w:item({ id = 263, count = 3 }, 3, 66, 3, { scale = 0.5 })
            w:item({ 6 }, 4, 66, 3)
        end)
        oxide.render.world("gone", function() error("not called") end)
        oxide.render.remove("gone")
    "#;
    let (vm, state, view) = running(main);
    assert!(vm.draws_world());
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.camera = Some(crate::modding::mod_events::CameraView {
            matrix: glam::Mat4::perspective_rh(1.2, 1.5, 1000., 0.05),
            eye: glam::DVec3::new(0., 65., 10.),
        });
        state.borrow_mut().world_draw.begin(view.camera);
    }
    let mut errors = Vec::new();
    vm.draw_world(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    let batches: Vec<_> = state
        .world_draw
        .batches
        .iter()
        .map(|batch| (batch.material.source, batch.pass, batch.indices.len()))
        .collect();
    use crate::modding::{
        mod_ui::{GAME_SHEET, TERRAIN_SHEET},
        mod_world::Pass,
    };
    assert_eq!(
        batches,
        [
            (Source::White, Pass::Clear, 36),
            (Source::White, Pass::Through, 6),
            (Source::Font(3), Pass::Solid, 12),
            (Source::Texture(GAME_SHEET + 2), Pass::Solid, 6),
            // Stone as a little cube of the terrain's tiles, then coal flat from the
            // sheet of items, then a sapling flat from the terrain's.
            (Source::Texture(TERRAIN_SHEET), Pass::Solid, 36),
            (Source::Texture(GAME_SHEET + 2), Pass::Solid, 6),
            (Source::Texture(TERRAIN_SHEET), Pass::Solid, 6),
        ]
    );
    let letter = state.world_draw.vertices[(6 + 1) * 4];
    assert_eq!(letter.color, [0, 127, 0, 255]);
    // The cube is a quarter of a block across, about its middle.
    let cube = &state.world_draw.vertices[(6 + 1 + 2 + 1) * 4..][..24];
    let eye = glam::Vec3::new(0., 65., 10.);
    let xs = cube.iter().map(|v| v.position[0] + eye.x);
    let (low, high) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    assert!(
        (low - 2.875).abs() < 1e-4 && (high - 3.125).abs() < 1e-4,
        "{low} {high}"
    );
}

/// Tables are read through in one visit to the VM (`raw.rs`): what that gives is what asking
/// for each number and each key gives, whatever the table is.
#[test]
fn a_table_is_read_as_if_asked_for_each_thing() {
    let main = r#"
        local good = { 0,64,0,0,0, 1,64,0,1,0, 1,65,0,1,1, 0,65,0,0,1 }
        oxide.render.world("quads", function(w)
            -- A number written as text, more numbers than are asked for, a list with a hash.
            local text = table.clone(good) text[2] = "64"
            local long = table.clone(good) long[21] = "no number"
            local hashed = { [20] = 1 } for n = 19, 1, -1 do hashed[n] = good[n] end
            for _, list in { good, text, long, hashed } do w:quad(nil, list, { light = 0.5 }) end
            -- Looks: by a metatable, by text, and with keys that are nobody's.
            w:quad(nil, good, setmetatable({}, { __index = { light = 0.5 } }))
            w:quad(nil, good, { light = "0.5", [1] = 7, [good] = 1, other = {} })
            -- All six at once, from a list and from a buffer.
            local many = {}
            for n = 0, 5 do table.move(good, 1, 20, n * 20 + 1, many) end
            w:quads(nil, many, { light = 0.5 })
            local packed = buffer.create(#many * 8)
            for at, number in many do buffer.writef64(packed, (at - 1) * 8, number) end
            w:quads(nil, packed, { light = 0.5 })
            local short = table.clone(good) short[20] = nil
            local wrong = table.clone(good) wrong[5] = {}
            local behind = setmetatable({}, { __index = good })
            for _, list in { short, wrong, behind, {} } do
                local ok, message = pcall(w.quad, w, nil, list)
                assert(not ok and string.find(tostring(message), "20 numbers"), "quad")
            end
            for _, list in { short, wrong, 5, "x", buffer.create(7), buffer.create(8) } do
                assert(not pcall(w.quads, w, nil, list), "quads")
            end
        end)
    "#;
    let (vm, state, view) = running(main);
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.camera = Some(crate::modding::mod_events::CameraView {
            matrix: glam::Mat4::perspective_rh(1.2, 1.5, 1000., 0.05),
            eye: glam::DVec3::new(0., 65., 10.),
        });
        state.borrow_mut().world_draw.begin(view.camera);
    }
    let mut errors = Vec::new();
    vm.draw_world(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    let vertices = &state.world_draw.vertices;
    assert_eq!(vertices.len(), (6 + 6 + 6) * 4);
    for quad in vertices.chunks_exact(4) {
        assert_eq!(quad, &vertices[..4]);
    }
    assert_eq!(vertices[0].color, [127, 127, 127, 255]);
    assert!(!state.world_draw.overflowed);
}

#[test]
fn quads_past_what_a_frame_holds_are_told_of() {
    let main = r#"
        oxide.render.world("quads", function(w)
            w:quads(nil, buffer.create(20 * 8 * 20001))
        end)
    "#;
    let (vm, state, view) = running(main);
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.camera = Some(crate::modding::mod_events::CameraView {
            matrix: glam::Mat4::perspective_rh(1.2, 1.5, 1000., 0.05),
            eye: glam::DVec3::ZERO,
        });
        state.borrow_mut().world_draw.begin(view.camera);
    }
    let mut errors = Vec::new();
    vm.draw_world(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert_eq!(state.borrow().world_draw.vertices.len(), 80_000);
    assert!(state.borrow().world_draw.overflowed);
}

#[test]
fn items_are_drawn_as_the_games_slots_draw_them() {
    use crate::modding::mod_ui::{GAME_SHEET, TERRAIN_SHEET};
    let (vm, state, _) = running(
        r#"
        oxide.ui.hud("slots", function(d)
            d:item(1, 10, 20)
            d:item({ 263, 12 }, 30, 20, { size = 32 })
            d:item({ id = 6, count = 1 }, 0, 0)
            print(pcall(d.item, d, "stone", 0, 0))
        end)
        "#,
    );
    let mut errors = Vec::new();
    vm.draw_hud(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    let state = state.borrow();
    assert!(state.log[0].1.starts_with("false"));
    let sources: Vec<_> = state
        .draw
        .batches
        .iter()
        .map(|batch| (batch.material.source, batch.indices.len()))
        .collect();
    assert_eq!(
        sources,
        [
            // A cube's three faces.
            (Source::Texture(TERRAIN_SHEET), 18),
            // Coal, and its count in the game's font, shadow first.
            (Source::Texture(GAME_SHEET + 2), 6),
            (Source::Font(3), 24),
            (Source::Texture(TERRAIN_SHEET), 6),
        ]
    );
    // The cube's top is lit fully, its sides less.
    let vertices = &state.draw.vertices;
    assert_eq!(vertices[0].position, [18., 21.]);
    assert!(vertices[4].color[0] < vertices[0].color[0]);
    assert!(vertices[8].color[0] < vertices[4].color[0]);
    // Coal's square is 32 units a side, its tile the sheet's eighth of the first row.
    let coal = &vertices[12..16];
    assert_eq!(
        (coal[3].position, coal[1].position),
        ([30., 20.], [62., 52.])
    );
    assert_eq!(
        (coal[3].uv, coal[1].uv),
        ([7. / 16., 0.], [8. / 16., 1. / 16.])
    );
}

#[test]
fn a_form_answers_the_pointer_and_the_keys() {
    let (vm, state, view) = running(
        r#"
        local form = oxide.ui.form({
            title = "Shop", width = 200, height = 180,
            widgets = {
                { type = "button", id = "buy", x = 0, y = 20, width = 100, text = "Buy",
                  on_click = function(form, w) print("click", w.id) w.enabled = false end },
                { type = "checkbox", id = "gift", x = 0, y = 45, text = "A gift",
                  on_change = function(value) print("gift", value) end },
                { type = "slider", id = "many", x = 0, y = 60, width = 108, min = 1, max = 11, step = 5, text = "Many",
                  on_change = function(value) print("many", value) end },
                { type = "field", id = "name", x = 0, y = 85, limit = 4,
                  on_change = function(value) print("name", value) end,
                  on_submit = function(value) print("submit", value) end },
                { type = "field", id = "other", x = 0, y = 110, value = "é" },
                { type = "list", id = "wares", x = 0, y = 135, width = 100, height = 24,
                  items = { "cake", "bread", "pie", "soup" },
                  on_select = function(row, item) print("select", row, item) end },
            },
            closed = function(reason) print("closed", reason) end,
        })
        oxide.events.on("tick", function() print("open", form:open()) end)
        oxide.events.on("leave", function()
            print("values", form:get("name").value, #form:get("other").value, form:get("many").value, form:get("none"))
            form:add({ type = "label", id = "note", text = "Thanks" })
            print("removed", form:remove("note"), form:remove("note"))
            print(pcall(oxide.ui.form, { widgets = { { type = "wheel" } } }))
        end)
        "#,
    );
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.gui = (400., 200.);
    }
    let mut errors = Vec::new();
    vm.emit(&Event::Tick, &mut budget(), &mut errors);
    vm.draw_screen(&mut budget(), &mut errors);
    assert_eq!(errors, []);
    assert!(!state.borrow().screen_draw.vertices.is_empty());
    // The form's corner is at 100, 10.
    let press = |x: f32, y: f32| {
        let mut errors = Vec::new();
        let at = (100. + x, 10. + y);
        vm.screen_pointer(Pointer::Pressed(0), at, &mut budget(), &mut errors);
        view.borrow_mut().cursor = at;
        vm.draw_screen(&mut budget(), &mut errors);
        vm.screen_pointer(Pointer::Released(0), at, &mut budget(), &mut errors);
        assert_eq!(errors, []);
    };
    press(50., 30.);
    // Switched off by its own click, the button is pressed no more.
    press(50., 30.);
    press(5., 50.);
    press(54., 70.);
    press(20., 95.);
    let key = |key: &str, text: Option<&str>| {
        let mut errors = Vec::new();
        let taken = vm.screen_key(key, text, false, &mut budget(), &mut errors);
        assert_eq!(errors, []);
        taken
    };
    for letter in ["J", "o", "ë", "l", "x"] {
        assert!(key("A", Some(letter)));
    }
    assert!(key("BACK", None) && key("BACK", None));
    assert!(key("RETURN", None));
    // To the next field, where one letter of two bytes goes whole.
    assert!(key("TAB", None) && key("BACK", None));
    // Escape is nobody's: the game closes the screen.
    assert!(!key("ESCAPE", None));
    press(10., 150.);
    let mut errors = Vec::new();
    vm.screen_pointer(
        Pointer::Scrolled(-1.),
        (110., 160.),
        &mut budget(),
        &mut errors,
    );
    press(10., 150.);
    vm.screen_closed("escape", &mut budget(), &mut errors);
    vm.emit(&Event::Leave, &mut budget(), &mut errors);
    assert_eq!(errors, []);
    let log = log_of(&state);
    assert_eq!(
        log[..log.len() - 1],
        [
            "open true",
            "click buy",
            "gift true",
            "many 6",
            "name J",
            "name Jo",
            "name Joë",
            "name Joël",
            "name Joë",
            "name Jo",
            "submit Jo",
            "select 2 bread",
            "select 4 soup",
            "closed escape",
            "values Jo 0 6 nil",
            "removed true false",
        ]
    );
    assert!(
        log.last().unwrap().contains("there are button, checkbox"),
        "{log:?}"
    );
}

/// A pose read in one go is drawn corner for corner as one read a thing at a time, which a table
/// with a metatable is; and what is wrong with one is told either way.
#[test]
fn a_pose_is_drawn_the_same_however_it_is_read() {
    let (vm, state, view) = running_with(
        r#"
        local model = oxide.assets.parts({
            texture = oxide.assets.image("dot.png"), width = 64, height = 32,
            parts = {
                { name = "body", pivot = { 0, 16, 0 }, boxes = { { -4, -8, -2, 8, 8, 4, u = 16, v = 16 } } },
                { name = "head", parent = "body", pivot = { 0, 8, 0 }, rotation = { 0.1, 0, 0 },
                  boxes = { { -4, -8, -4, 8, 8, 8, inflate = 0.5, mirror = true }, { 0, 0, 0, 4, 0, 4 } } },
                { name = "wing", pivot = { 3, 2, 1 }, boxes = { { 0, 0, 0, 1, 9, 4, u = 3 } } },
            },
        })
        local poses = {
            {},
            { body = { 0.3, -0.7, 1.9 }, head = { 1 }, wing = false },
            { body = { x = 3, sy = 0.5 }, head = { 0.1, 0.2, 0.3, y = -2, z = 4, scale = 1.5, sx = 0.2 } },
            { body = { hide = true }, wing = { 2, hide = false }, tail = { 9, 9, 9, x = 1 } },
            { wing = { 0, 0, 1, scale = 0 }, head = { [4] = "x", other = {} } },
            { head = { nil, 5 } },
        }
        local wrong = {
            { body = true }, { body = 5 }, { body = { "x" } }, { body = { 1, sx = {} } },
        }
        local shown, plain = 0, true
        oxide.commands.add("show", function(words) shown, plain = tonumber(words[1]), words[2] == "plain" end)
        oxide.render.world("beast", function(w)
            local pose = poses[shown] or wrong[shown - #poses]
            if not plain then pose = setmetatable(table.clone(pose), {}) end
            w:model(model, 1.5, 64, -2.25, { pose = pose, yaw = 33, light = 0.8, color = 0xFF8040, sy = 1.2 })
        end)
        "#,
        &[("dot.png", png(4, 4, [255; 4]))],
    );
    let camera = crate::modding::mod_events::CameraView {
        matrix: glam::Mat4::IDENTITY,
        eye: glam::DVec3::new(0.1, 60.7, 3.3),
    };
    {
        let mut view = view.borrow_mut();
        view.in_world = true;
        view.camera = Some(camera);
    }
    let draw = |pose: usize, how: &str| {
        let mut errors = Vec::new();
        let words = vec![pose.to_string(), how.into()];
        vm.command_typed("show", words, "", &mut budget(), &mut errors);
        assert_eq!(errors, []);
        state.borrow_mut().world_draw.begin(Some(camera));
        vm.draw_world(&mut budget(), &mut errors);
        let drawn = state.borrow().world_draw.vertices.clone();
        (drawn, errors.len())
    };
    let mut pictures = Vec::new();
    for pose in 1..=10 {
        let (at_once, slowly) = (draw(pose, "plain"), draw(pose, "asked"));
        assert_eq!(at_once, slowly, "pose {pose}");
        assert_eq!(at_once.1, usize::from(pose > 6), "pose {pose}");
        assert_eq!(at_once.0.is_empty(), pose > 6, "pose {pose}");
        pictures.push(at_once.0);
    }
    for (at, picture) in pictures[..6].iter().enumerate() {
        // The last says nothing a pose can: it rests, as the first does.
        let same = pictures[..at].iter().position(|other| other == picture);
        assert_eq!(same, (at == 5).then_some(0), "pose {at}");
    }
}
