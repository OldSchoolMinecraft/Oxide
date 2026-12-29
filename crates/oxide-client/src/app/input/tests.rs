use super::*;
use winit::dpi::PhysicalPosition;

/// What macOS sends for a wheel turned with Shift held counts as the turn it was.
#[test]
fn shift_leaves_the_wheel_upright() {
    let lines =
        |x, y, shift| wheel_notches(upright_wheel(MouseScrollDelta::LineDelta(x, y), shift));
    assert_eq!(lines(1., 0., true), 1.);
    assert_eq!(lines(-3., 0., true), -3.);
    // Other systems leave it alone, and a wheel tilted without Shift is not a turn.
    assert_eq!(lines(0., 2., true), 2.);
    assert_eq!(lines(5., -1., true), -1.);
    assert_eq!(lines(1., 0., false), 0.);
    let pixels = |x, y, shift| {
        wheel_notches(upright_wheel(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y)),
            shift,
        ))
    };
    assert_eq!(pixels(-80., 0., true), -2.);
    assert_eq!(pixels(80., 40., true), 1.);
    assert_eq!(pixels(80., 0., false), 0.);
}
