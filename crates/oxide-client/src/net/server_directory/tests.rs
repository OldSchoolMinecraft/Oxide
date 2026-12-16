use super::*;
#[test]
fn cache_fallback_and_corruption() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("oxide-directory-{}", std::process::id()));
    let path = dir.join("catalogue.json");
    let rows = vec![serde_json::json!({"ip":"os-mc.net","port":25565,"online":12,"players":[]})];
    let fetched = fetch_with(false, &path, || Ok(rows))?;
    assert!(!fetched.profile("os-mc.net").unwrap().cached);
    let fresh = fetch_with(false, &path, || anyhow::bail!("Should reuse cache"))?;
    assert!(!fresh.profile("os-mc.net").unwrap().cached);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .set_times(fs::FileTimes::new().set_modified(std::time::SystemTime::UNIX_EPOCH))?;
    let offline = fetch_with(true, &path, || anyhow::bail!("Offline"))?;
    assert!(offline.profile("os-mc.net").unwrap().cached);
    fs::write(&path, b"broken")?;
    assert!(fetch_with(false, &path, || anyhow::bail!("Offline")).is_err());
    fs::remove_file(path)?;
    fs::remove_dir(dir)?;
    Ok(())
}
#[test]
fn catalogue_matches_without_dns() {
    let json = r#"{"error":false,"servers":[{"serverIP":"os-mc.net","numericalIP":"54.39.157.41","serverPort":25565,"onlinePlayers":12,"maxPlayers":100,"serverVersion":"B1.7.3","serverDescription":"Test & description","serverIcon":"bad","players":[{"username":"Pixel_Link28","world":"Ignored","x":123.4}]},{"serverIP":"test.net","serverPort":25566,"serverDescription":"Custom port"}]}"#;
    let directory = parse_api(json).unwrap();
    assert!(
        !serde_json::to_string(&directory.rows)
            .unwrap()
            .contains("Ignored")
    );
    for host in [
        "os-mc.net",
        "OS-MC.NET.:25565",
        "54.39.157.41:25565",
        "oldschoolminecraft.net",
        "OldSchoolMinecraft.net.:25565",
    ] {
        let profile = directory.profile(host).unwrap();
        assert_eq!(profile.online, 12);
        assert_eq!(profile.max, 100);
        assert_eq!(profile.version, "B1.7.3");
        assert_eq!(profile.description, "Test & description");
        assert_eq!(profile.players, vec!["Pixel_Link28"]);
        assert!(profile.icon.is_none());
    }
    assert!(directory.profile("os-mc.net:25566").is_none());
    assert!(directory.profile("oldschoolminecraft.net:25566").is_none());
    assert!(directory.profile("test.net").is_none());
    assert!(directory.profile("test.net:25566").is_some());
    assert!(parse_api("<html>broken</html>").is_err());
    assert!(parse_api(r#"{"error":true,"servers":[]}"#).is_err());
    assert!(parse_api(r#"{"error":false}"#).is_err());
    assert!(
        parse_api(r#"{"error":false,"servers":[]}"#)
            .unwrap()
            .profile("os-mc.net")
            .is_none()
    );
}
#[test]
fn profile_icons_decode_to_texture_size() {
    use image::{ImageFormat, Rgba};
    let image = RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255]));
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    let decoded = icon(&Value::String(STANDARD.encode(png.into_inner()))).unwrap();
    assert_eq!(decoded.dimensions(), (64, 64));
    assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
}
#[test]
#[ignore = "contacts Legacy Tracker to validate its current catalogue schema"]
fn live_catalogue() -> Result<()> {
    let directory = parse_api(&get_api()?)?;
    let profile = directory
        .profile("os-mc.net")
        .context("os-mc.net not found")?;
    ensure!(
        !profile.description.is_empty() && !profile.version.is_empty() && profile.icon.is_some(),
        "Incomplete profile"
    );
    println!(
        "os-mc.net: {}/{} players, {}, icon present",
        profile.online, profile.max, profile.version
    );
    Ok(())
}
