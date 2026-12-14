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
        let mesh = clouds(Vec3::new(-17., height, -9.), ticks, fancy, 108., [256; 2]);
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
    let fast = clouds(Vec3::new(-17., 64., -9.), 0., false, 108., [256; 2]);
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
    );
    assert!(
        fast.vertices
            .iter()
            .zip(&wrapped.vertices)
            .all(|(a, b)| a.uv == b.uv)
    );
    for fancy in [false, true] {
        let a = clouds(Vec3::new(-17., 64., -9.), 100., fancy, 108., [256; 2]);
        let b = clouds(Vec3::new(-14., 64., -9.), 0., fancy, 108., [256; 2]);
        assert!(
            a.vertices
                .iter()
                .zip(&b.vertices)
                .all(|(a, b)| a.position == b.position && a.uv == b.uv)
        );
    }
    let below = clouds(Vec3::new(0., 64., 0.), 0., true, 108., [256; 2]);
    assert!(!below.vertices.iter().any(|v| v.shade == 1.));
    assert!(below.vertices.iter().any(|v| v.shade == 0.7));
    let above = clouds(Vec3::new(0., 120., 0.), 0., true, 108., [256; 2]);
    assert!(above.vertices.iter().any(|v| v.shade == 1.));
    assert!(!above.vertices.iter().any(|v| v.shade == 0.7));
    let inside = clouds(Vec3::new(0., 110., 0.), 0., true, 108., [256; 2]);
    assert!(inside.vertices.iter().any(|v| v.shade == 1.));
    assert!(inside.vertices.iter().any(|v| v.shade == 0.7));
}
