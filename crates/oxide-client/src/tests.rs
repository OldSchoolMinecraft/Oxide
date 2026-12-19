use super::*;
#[test]
fn hidden_windows_have_no_frame_deadline() {
    let last = Instant::now();
    let now = last + Duration::from_secs(1);
    assert_eq!(frame_deadline(false, 0, last, now), None);
    assert_eq!(frame_deadline(false, 60, last, now), None);
    assert_eq!(frame_deadline(true, 0, last, now), Some(now));
    assert_eq!(
        frame_deadline(true, 60, last, now),
        Some(last + Duration::from_secs_f64(1. / 60.)),
    );
}

#[test]
fn requested_redraws_are_waited_for() {
    let now = Instant::now() + Duration::from_secs(10);
    let soon = now + Duration::from_millis(5);
    // A frame not yet due is slept until; a due one is asked for once.
    assert_eq!(redraw_step(soon, None, now), (false, soon));
    assert_eq!(redraw_step(now, None, now), (true, now + REDRAW_PATIENCE));
    // While the window owes that redraw the loop sleeps, however overdue the frame is:
    // waking at once to ask again is what kept the main thread at 100% on Wayland.
    let asked = now - Duration::from_millis(8);
    let (request, wake) = redraw_step(asked, Some(asked), now);
    assert!(!request && wake > now);
    assert_eq!(wake, asked + REDRAW_PATIENCE);
    // A redraw that never came is asked for again.
    let lost = now - REDRAW_PATIENCE;
    assert_eq!(
        redraw_step(lost, Some(lost), now),
        (true, now + REDRAW_PATIENCE)
    );
}

#[test]
fn backend_override_keeps_saved_preference() {
    use settings::GraphicsBackend;
    let saved = settings::Settings {
        graphics_backend: GraphicsBackend::Vulkan,
        ..Default::default()
    };
    let options = Options::try_parse_from(["oxide-client"]).unwrap();
    assert_eq!(
        options.effective_graphics_backend(&saved),
        GraphicsBackend::Vulkan
    );
    for (argument, expected) in [
        ("auto", GraphicsBackend::Auto),
        ("vulkan", GraphicsBackend::Vulkan),
        ("dx12", GraphicsBackend::Dx12),
        ("DX12", GraphicsBackend::Dx12),
        ("metal", GraphicsBackend::Metal),
        ("OpenGL", GraphicsBackend::OpenGl),
        ("gl", GraphicsBackend::OpenGl),
    ] {
        let options =
            Options::try_parse_from(["oxide-client", "--graphics-backend", argument]).unwrap();
        assert_eq!(options.effective_graphics_backend(&saved), expected);
        assert_eq!(saved.graphics_backend, GraphicsBackend::Vulkan);
    }
    assert!(Options::try_parse_from(["oxide-client", "--graphics-backend", "unknown"]).is_err());
}

#[test]
fn launch_username_is_validated() {
    let launcher = Options::try_parse_from([
        "oxide-client",
        "--username",
        "Launcher_Test",
        "--width",
        "1280",
        "--height",
        "800",
        "--server",
        "example.test:25565",
        "--singleplayer-server",
        "/test/server.jar",
        "--assets",
        "/test/game.zip",
        "--sounds",
        "/test/resources",
        "--mute",
        "--smooth-lighting",
        "false",
        "--animation-preset",
        "hydra",
    ])
    .unwrap();
    assert_eq!(launcher.smooth_lighting, Some(false));
    assert!(launcher.mute);
    let options = Options::try_parse_from(["oxide-client", "--username", "Player_173"]).unwrap();
    assert_eq!(options.launch_username.as_deref(), Some("Player_173"));
    assert!(options.server.is_none());
    for name in ["", "Player Name", "12345678901234567", "café"] {
        assert!(Options::try_parse_from(["oxide-client", "--username", name]).is_err());
    }
}

/// Who plays without `--username` is asked for a name; what shows a picture and plays nothing
/// asks for none.
#[test]
fn only_a_player_without_a_name_is_asked_for_one() {
    let asks = |arguments: &[&str]| {
        Options::try_parse_from(["oxide-client"].iter().chain(arguments))
            .unwrap()
            .asks_username()
    };
    assert!(asks(&[]));
    assert!(asks(&["--server", "example.test:25565"]));
    assert!(!asks(&["--username", "Player_173"]));
    assert!(!asks(&["--snapshot", "shot.png"]));
    assert!(!asks(&["--entity-preview"]));
    assert!(!asks(&["--benchmark", "record.json"]));
}
