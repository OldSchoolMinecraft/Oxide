use super::*;
#[test]
fn stars_and_weather_colors_match_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-sky.json")).unwrap();
    let mesh = stars();
    let expected = reference["stars"].as_array().unwrap();
    assert_eq!(mesh.vertices.len(), expected.len());
    for (v, e) in mesh.vertices.iter().zip(expected) {
        for (actual, expected) in v.position.iter().zip(e.as_array().unwrap()) {
            assert!((f64::from(*actual) - expected.as_f64().unwrap()).abs() < 0.00001);
        }
    }
    for row in reference["lighting"].as_array().unwrap() {
        let time = row[0].as_i64().unwrap();
        let rain = row[1].as_f64().unwrap() as f32;
        assert!(
            (f64::from(star_brightness(time, rain)) - row[2].as_f64().unwrap()).abs() < 0.000002,
            "star time {time}"
        );
        for (i, color) in cloud_color(time, rain, 0.).into_iter().enumerate() {
            assert!(
                (f64::from(color) - row[i + 3].as_f64().unwrap()).abs() < 0.000002,
                "cloud time {time}"
            );
        }
    }
}

#[test]
fn sunrise_and_celestial_quads_match_java() {
    assert!(sunrise_color(0.).is_none() && sunrise(0.).indices.is_empty());
    // Sunset: the cosine crosses zero, so t = 0.5 and the fan is fully opaque.
    let [r, g, b, a] = sunrise_color(0.25).unwrap();
    for (actual, expected) in [r, g, b, a].into_iter().zip([0.85, 0.375, 0.2, 1.]) {
        assert!((actual - expected).abs() < 1e-3, "{actual} vs {expected}");
    }
    let (dusk, dawn) = (sunrise(0.25), sunrise(0.75));
    assert_eq!((dusk.vertices.len(), dusk.indices.len()), (18, 48));
    assert_eq!(dusk.vertices[0].position, [0., 0., 100.]);
    assert_eq!(dawn.vertices[0].position, [0., -0., -100.]);
    let quads = sun_and_moon();
    assert_eq!(quads.vertices[0].position[1], 100.);
    assert_eq!(quads.vertices[4].position[1], -100.);
    assert_ne!(quads.vertices[0].tile, quads.vertices[4].tile);
}

#[test]
fn clouds_take_the_low_suns_colour_only_while_the_sky_glows() {
    // Noon, midnight, and a mod that asks for none: nothing.
    assert_eq!(cloud_glow(0., 1.), CloudGlow::default());
    assert_eq!(cloud_glow(0.5, 1.), CloudGlow::default());
    assert_eq!(cloud_glow(0.25, 0.), CloudGlow::default());
    // The sun on the horizon: all of it, and pink, not the sky's orange (more blue than
    // green in it): a warm pink toward the sun and a cooler one across from it.
    let dusk = cloud_glow(0.25, 1.);
    let [r, g, b, amount] = dusk.toward;
    assert!(
        (amount - 0.9).abs() < 1e-3 && r > b && b > g + 0.08,
        "{dusk:?}"
    );
    let warmth = b / r;
    let [r, g, b, across] = dusk.across;
    assert!(
        (across - 0.65).abs() < 1e-3 && r > b && b > g + 0.08,
        "{dusk:?}"
    );
    assert!(b / r > warmth, "{dusk:?}");
    // Dawn is the same light from the other side, and half a share is half of it.
    let dawn = cloud_glow(0.75, 1.);
    for (a, b) in dusk.toward.into_iter().zip(dawn.toward) {
        assert!((a - b).abs() < 1e-3, "{dusk:?} {dawn:?}");
    }
    assert!((cloud_glow(0.25, 0.5).toward[3] - 0.45).abs() < 1e-3);
    // The sun well down: deeper and dimmer toward it, and none left across the sky.
    let late = cloud_glow(0.3, 1.);
    assert!(late.toward[3] > 0. && late.toward[3] < amount, "{late:?}");
    assert!(late.toward[1] < dusk.toward[1] && late.toward[0] < dusk.toward[0]);
    assert_eq!(late.across[3], 0.);
    // The sun still up: fainter, and paler than at the horizon.
    let early = cloud_glow(0.2, 1.);
    assert!(
        early.toward[3] > 0. && early.toward[3] < amount,
        "{early:?}"
    );
    assert!(early.toward[1] > dusk.toward[1] && early.across[3] > 0.);
}

#[test]
fn cloud_geometry_matches_java() {
    let reference: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../data/vanilla-sky.json")).unwrap();
    for row in reference["clouds"].as_array().unwrap() {
        let height = row["height"].as_f64().unwrap() as f32;
        let ticks = row["ticks"].as_f64().unwrap();
        let fancy = row["fancy"].as_bool().unwrap();
        let mesh = clouds(
            Vec3::new(-17., height, -9.),
            ticks,
            fancy,
            108.,
            [256; 2],
            256.,
        );
        assert_eq!(mesh.vertices.len(), row["count"].as_u64().unwrap() as usize);
        for sample in row["vertices"].as_array().unwrap() {
            let index = sample[0].as_u64().unwrap() as usize;
            let v = &mesh.vertices[index];
            let actual = [
                v.position[0],
                v.position[1],
                v.position[2],
                v.uv[0],
                v.uv[1],
                v.shade,
            ];
            for (component, (a, e)) in actual.iter().zip(sample[1].as_array().unwrap()).enumerate()
            {
                assert!(
                    (f64::from(*a) - e.as_f64().unwrap()).abs() < 0.0001,
                    "fancy {fancy} height {height} ticks {ticks} vertex {index} component {component}: {a} vs {e}"
                );
            }
        }
    }
}

#[test]
fn cloud_height_wrapping_and_faces() {
    let fast = clouds(Vec3::new(-17., 64., -9.), 0., false, 108., [256; 2], 256.);
    assert_eq!(fast.vertices.len(), 16 * 16 * 4);
    assert!(
        fast.vertices
            .iter()
            .all(|v| (v.position[1] - 44.33).abs() < 0.00001)
    );
    let wrapped = clouds(
        Vec3::new(-17. + 2048., 64., -9. + 2048.),
        0.,
        false,
        108.,
        [256; 2],
        256.,
    );
    assert!(
        fast.vertices
            .iter()
            .zip(&wrapped.vertices)
            .all(|(a, b)| a.uv == b.uv)
    );
    for fancy in [false, true] {
        let a = clouds(Vec3::new(-17., 64., -9.), 100., fancy, 108., [256; 2], 256.);
        let b = clouds(Vec3::new(-14., 64., -9.), 0., fancy, 108., [256; 2], 256.);
        assert!(
            a.vertices
                .iter()
                .zip(&b.vertices)
                .all(|(a, b)| a.position == b.position && a.uv == b.uv)
        );
    }
    let below = clouds(Vec3::new(0., 64., 0.), 0., true, 108., [256; 2], 256.);
    assert!(!below.vertices.iter().any(|v| v.shade == 1.));
    assert!(below.vertices.iter().any(|v| v.shade == 0.7));
    let above = clouds(Vec3::new(0., 120., 0.), 0., true, 108., [256; 2], 256.);
    assert!(above.vertices.iter().any(|v| v.shade == 1.));
    assert!(!above.vertices.iter().any(|v| v.shade == 0.7));
    let inside = clouds(Vec3::new(0., 110., 0.), 0., true, 108., [256; 2], 256.);
    assert!(inside.vertices.iter().any(|v| v.shade == 1.));
    assert!(inside.vertices.iter().any(|v| v.shade == 0.7));
}

/// Past Beta's longest view the clouds go as far as the land does, wherever in a texel the
/// camera is, and stay the few quads that a change of height can rebuild within a frame.
#[test]
fn clouds_reach_as_far_as_the_view() {
    for view in [320., 512., 2048.] {
        for (fancy, height) in [(false, 64.), (true, 64.), (true, 110.), (true, 120.)] {
            for x in [-17., 0., 11.9] {
                let mesh = clouds(Vec3::new(x, height, x), 0., fancy, 108., [256; 2], view);
                for axis in [0, 2] {
                    let at = mesh.vertices.iter().map(|v| v.position[axis]);
                    let (low, high) = at.fold((0_f32, 0_f32), |(a, b), v| (a.min(v), b.max(v)));
                    assert!(
                        low <= -view && high >= view,
                        "fancy {fancy} view {view}: {low} to {high}"
                    );
                }
                assert!(mesh.vertices.len() < 4 * 1024);
            }
        }
    }
}

/// The long walls stand where Beta's do close to the camera, with the same picture on them.
#[test]
fn far_cloud_walls_stand_where_betas_do() {
    let walls = |view| {
        let mesh = clouds(Vec3::new(-17., 64., -9.), 100., true, 108., [256; 2], view);
        let mut walls: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.shade == 0.9 || v.shade == 0.8)
            .map(|v| {
                let axis = if v.shade == 0.9 { 0 } else { 2 };
                (axis, v.position[axis], v.uv[axis / 2])
            })
            // The texels that both layouts cover.
            .filter(|wall| wall.1.abs() < 150.)
            .collect();
        walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
        walls.dedup();
        walls
    };
    let (beta, far) = (walls(256.), walls(512.));
    assert!(!beta.is_empty());
    assert_eq!(beta.len(), far.len());
    for (a, b) in beta.iter().zip(&far) {
        assert_eq!(a.0, b.0);
        assert!((a.1 - b.1).abs() < 0.001 && (a.2 - b.2).abs() < 0.0001);
    }
}
