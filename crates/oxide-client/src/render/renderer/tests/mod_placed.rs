//! What a mod has standing in the world (`oxide.render.place`) looks as the same quads do
//! drawn anew each frame (`oxide.render.world`): turned to each side, at each phase, lit,
//! gliding, seen through and seen past.

use super::*;
use crate::modding::{
    mod_events::{CameraView, HostView},
    mod_host::ModHost,
    mod_world::WorldComposite,
};
use glam::Vec3;

/// The same scene by either way of drawing, chosen by `PLACED`.
const SCRIPT: &str = r#"
    local dot = oxide.assets.image("dot.png")
    local function turn(o, x, y, z)
        if o == 0 then return x, -y, -z
        elseif o == 2 then return x, z, -y
        elseif o == 3 then return x, -z, y
        elseif o == 4 then return -y, x, z
        elseif o == 5 then return y, -x, z end
        return x, y, z
    end
    -- An open box, no side like another, `top` high.
    local function quads(top)
        return {
            { -0.4, 0, -0.3, 0, 1, 0.4, 0, -0.3, 1, 1, 0.4, top, -0.3, 1, 1 - top, -0.4, top, -0.3, 0, 1 - top },
            { -0.4, 0, 0.3, 0, 1, -0.4, 0, -0.3, 1, 1, -0.4, top, -0.3, 1, 1 - top, -0.4, top, 0.3, 0, 1 - top },
            { 0.4, 0, -0.3, 0, 1, 0.4, 0, 0.3, 1, 1, 0.4, top, 0.3, 1, 1 - top, 0.4, top, -0.3, 0, 1 - top },
            { -0.4, top, 0.3, 0, 1, 0.4, top, 0.3, 1, 1, 0.4, top, -0.3, 1, 0, -0.4, top, -0.3, 0, 0 },
        }
    end
    local things = {}
    for o = 0, 5 do
        for n, phase in { 0, 0.2, 0.5, 0.9 } do
            table.insert(things, { x = o * 2, y = n * 1.6, z = 0, o = o, phase = phase, look = {
                light = 0.4 + o * 0.1, alpha = if n == 3 then 0.5 else nil, through = n == 4 or nil,
                color = if n == 2 then 0x80FF40 else nil } })
        end
    end
    if PLACED then
        local shape = oxide.render.shape({
            { image = dot, quads = quads(0.5), track = { { 0, 0, 0, 0 }, { 0.5, 0, 0.5, 0 }, { 1, 0, 0, 0 } } },
            { quads = quads(0.25), shown = { 0.15, 0.85 } },
        })
        local filling = oxide.render.shape({ { image = dot, quads = quads(0), goals = quads(1) } })
        for _, t in things do
            local look = table.clone(t.look)
            look.facing, look.phase = t.o, t.phase
            oxide.render.place(shape, t.x, t.y, t.z, look)
            look.light = 1
            oxide.render.place(filling, t.x, t.y, t.z - 2, look)
        end
        oxide.render.place_line(-1, 7, 0, 11, 7, 1, { width = 0.1, color = 0xFF3030 })
        oxide.render.place_box(nil, -1, -1, -1, 11, -0.8, 1, { edges = true, width = 0.06, color = 0xFFD200 })
        oxide.render.place_box(dot, -1, -2, 0, 9.5, -1.5, 0.5, { light = 0.7 })
        local glides = oxide.render.place(shape, 12, 0, 0)
        glides:move(12, 4, 0, 1)
        glides:phase(0, 0.5, 1)
        local gone = oxide.render.place(shape, 5, 3, 2)
        gone:remove()
        oxide.render.place(shape, 5, 3, 2, { shown = false })
        oxide.render.place(shape, 5, 3, 2, { reach = 1 })
    else
        oxide.render.world("same", function(w)
            local function draw(image, list, x, y, z, o, lift, look)
                for _, quad in list do
                    local corners = table.clone(quad)
                    for at = 1, 16, 5 do
                        local a, b, c = turn(o, quad[at], quad[at + 1] + lift, quad[at + 2])
                        corners[at], corners[at + 1], corners[at + 2] = x + a, y + b, z + c
                    end
                    w:quad(image, corners, look)
                end
            end
            -- What is seen through lies over what was drawn before it: a shape at a time, and
            -- of a shape a part at a time.
            local function plate(x, y, z, o, phase, look)
                draw(dot, quads(0.5), x, y, z, o, if phase > 0.5 then 1 - phase else phase, look)
            end
            local function plain(x, y, z, o, phase, look)
                if phase >= 0.15 and phase <= 0.85 then draw(nil, quads(0.25), x, y, z, o, 0, look) end
            end
            for _, part in { plate, plain } do
                for _, t in things do part(t.x, t.y, t.z, t.o, t.phase, t.look) end
                part(12, 2, 0, 1, 0.25, {})
            end
            for _, t in things do
                local bright = table.clone(t.look)
                bright.light = 1
                draw(dot, quads(t.phase), t.x, t.y, t.z - 2, t.o, 0, bright)
            end
            w:line(-1, 7, 0, 11, 7, 1, { width = 0.1, color = 0xFF3030 })
            w:box(-1, -1, -1, 11, -0.8, 1, { edges = true, width = 0.06, color = 0xFFD200 })
            for at = -1, 9 do
                local x, to = at, math.min(at + 1, 9.5)
                local u, look = to - x, { light = 0.7 }
                w:quad(dot, { x, -2, 0, 0, 0.5, to, -2, 0, u, 0.5, to, -1.5, 0, u, 0, x, -1.5, 0, 0, 0 }, look)
                w:quad(dot, { to, -2, 0.5, 0, 0.5, x, -2, 0.5, u, 0.5, x, -1.5, 0.5, u, 0, to, -1.5, 0.5, 0, 0 }, look)
                w:quad(dot, { x, -1.5, 0, 0, 0.5, to, -1.5, 0, u, 0.5, to, -1.5, 0.5, u, 0, x, -1.5, 0.5, 0, 0 }, look)
                w:quad(dot, { x, -2, 0.5, 0, 0.5, to, -2, 0.5, u, 0.5, to, -2, 0, u, 0, x, -2, 0, 0, 0 }, look)
            end
        end)
    end
"#;

fn picture(placed: bool) -> Result<image::RgbaImage> {
    let root =
        std::env::temp_dir().join(format!("oxide-gpu-placed-{}-{placed}", std::process::id()));
    let pack = root.join("mods/local/shown");
    std::fs::create_dir_all(pack.join("scripts"))?;
    std::fs::create_dir_all(pack.join("assets"))?;
    std::fs::write(
        pack.join("mod.json"),
        r#"{"format":1,"id":"shown","name":"Shown","version":"1.0.0","api":"0.13"}"#,
    )?;
    std::fs::write(
        pack.join("scripts/main.luau"),
        format!("local PLACED = {placed}\n{SCRIPT}"),
    )?;
    image::RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba([(x * 16) as u8, (y * 16) as u8, 160, 255])
    })
    .save(pack.join("assets/dot.png"))?;
    let mut host = ModHost::new(root.join("mods"), None, Vec::new());
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    camera.look_at(Vec3::new(8., 6., 7.5), Vec3::new(5.5, 2.5, 0.));
    let size = (854, 480);
    let mut renderer = pollster::block_on(Renderer::new(
        None,
        &Mesh::default(),
        &Atlas::load(None, false)?,
        size,
    ))?;
    renderer.update_camera(&camera);
    let mut world = WorldComposite::default();
    // Half a second on, what glides is half of its way.
    host.advance(HostView::default(), false, Vec::new(), &[], 0.5);
    for _ in 0..2 {
        let view = HostView {
            in_world: true,
            gui: (427., 240.),
            camera: Some(CameraView {
                matrix: camera.relative_matrix(size.0 as f32 / size.1 as f32),
                eye: camera.precise_position(),
            }),
            ..HostView::default()
        };
        host.frame(Some(view), 0.001, true);
        for upload in host.take_textures().0 {
            renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
        }
        host.compose_world(&mut world);
        renderer.replace_mod_world(&world);
    }
    let errors: Vec<_> = (host.log(50).into_iter())
        .filter(|line| line.contains("rror"))
        .collect();
    anyhow::ensure!(errors.is_empty(), "{errors:#?}");
    let picture = renderer.capture_image()?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/screenshots/mod-world");
    std::fs::create_dir_all(&dir)?;
    picture.save(dir.join(format!("placed-{placed}.png")))?;
    drop(host);
    let _ = std::fs::remove_dir_all(&root);
    Ok(picture)
}

/// How many pixels are more than a rounding apart.
pub(super) fn apart(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    (a.pixels().zip(b.pixels()))
        .filter(|(a, b)| (0..4).any(|n| a.0[n].abs_diff(b.0[n]) > 3))
        .count()
}

#[test]
#[ignore = "GPU: things placed against the same drawn each frame"]
fn what_is_placed_looks_as_what_is_drawn() -> Result<()> {
    let (drawn, placed) = (picture(false)?, picture(true)?);
    let empty = *drawn.get_pixel(0, 0);
    let filled = drawn.pixels().filter(|pixel| **pixel != empty).count();
    let apart = apart(&drawn, &placed);
    println!("{filled} pixels drawn, {apart} apart");
    anyhow::ensure!(filled > 40_000, "only {filled} pixels are drawn on");
    // An edge may fall a pixel aside where the two ways round differently.
    anyhow::ensure!(apart < 60, "{apart} pixels differ");
    Ok(())
}

/// Captures BuildCraft's engines from the folder `OXIDE_BUILDCRAFT` names, part way between
/// two ticks, to the picture `OXIDE_CAPTURE` names: to compare one version of the mod with
/// another. So few engines that a mod may draw them all in a layer.
#[test]
#[ignore = "GPU: a picture of BuildCraft's engines, for comparing two versions"]
fn engines_are_captured() -> Result<()> {
    let Some(target) = std::env::var_os("OXIDE_CAPTURE") else {
        return Ok(());
    };
    let mut scene = crate::simulation::local_world::tests::engines::Scene::new(54, true, 20)?;
    let mut camera = Camera::new(&crate::terrain::Terrain::empty());
    let feet = scene.world.player.feet.as_vec3();
    camera.look_at(
        feet + Vec3::new(4., 11., 8.),
        feet + Vec3::new(-4., 0., -5.),
    );
    let size = (1280, 720);
    let atlas = Atlas::load(None, false)?;
    let mut renderer = pollster::block_on(Renderer::new(None, &Mesh::default(), &atlas, size))?;
    renderer.update_camera(&camera);
    let mut world = WorldComposite::default();
    let view = scene.view();
    scene.host.advance(view, false, Vec::new(), &[], 0.02);
    for at in 0..2 {
        let view = HostView {
            camera: Some(CameraView {
                matrix: camera.relative_matrix(size.0 as f32 / size.1 as f32),
                eye: camera.precise_position(),
            }),
            ..scene.view()
        };
        scene.host.frame(Some(view), 0.001, true);
        for upload in scene.host.take_textures().0 {
            renderer.upload_mod_texture(upload.id, upload.width, upload.height, &upload.rgba);
        }
        scene.host.compose_world(&mut world);
        renderer.replace_mod_world(&world);
        println!(
            "{at}: {} drawn, {} standing",
            world.vertices.len(),
            world.standing.len()
        );
    }
    scene.healthy();
    renderer.capture_image()?.save(target)?;
    Ok(())
}
