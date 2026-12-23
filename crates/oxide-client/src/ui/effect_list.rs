//! The potion effects on the player, beside the inventory (Release 1.0's
//! GuiInventory.func_40218_g): each one's picture, name and time left.
//!
//! Release 1.0 moves the window aside for them. Here it stays, since the slots, the item list
//! and the mods' screens go by where it is: where the space left of it is too narrow for the
//! whole plate, only the picture is shown.
use crate::{
    gameplay::effects::{Active, Effects},
    hud::Builder,
};

/// `gui/inventory.png` as `Builder::sprite` knows it.
const SHEET: f32 = 26.;
/// The plate's own size, under the window's 166 on the sheet, and how far left of the window
/// it is drawn.
const PLATE: [f32; 2] = [120., 32.];
const ASIDE: f32 = 124.;
/// The plate with only a picture on it.
const SMALL: f32 = 32.;

/// Draws them left of a window at `left`, down from `top`.
pub fn draw(b: &mut Builder<'_>, effects: &Effects, left: f32, top: f32) {
    let count = effects.iter().count();
    // Six and more overlap, to end where five do.
    let step = if count > 5 {
        (132 / (count as i32 - 1)) as f32
    } else {
        33.
    };
    for (row, on) in effects.iter().enumerate() {
        let y = top + row as f32 * step;
        if left >= ASIDE {
            whole(b, on, left - ASIDE, y);
        } else {
            small(b, on, (left - SMALL - 2.).max(0.), y);
        }
    }
}

fn picture(b: &mut Builder<'_>, on: &Active, x: f32, y: f32) {
    if let Some(icon) = on.effect.icon() {
        let (u, v) = (f32::from(icon % 8) * 18., f32::from(icon / 8) * 18.);
        b.sprite([x, y, 18., 18.], [u, 198. + v, 18., 18.], SHEET);
    }
}

fn whole(b: &mut Builder<'_>, on: &Active, x: f32, y: f32) {
    let [width, height] = PLATE;
    b.sprite([x, y, width, height], [0., 166., width, height], SHEET);
    picture(b, on, x + 6., y + 7.);
    b.text(&on.title(), x + 28., y + 6., [1.; 3]);
    b.text(&on.time(), x + 28., y + 16., [127. / 255.; 3]);
}

fn small(b: &mut Builder<'_>, on: &Active, x: f32, y: f32) {
    let [width, height] = PLATE;
    // Its left end, and its right edge.
    b.sprite([x, y, 28., height], [0., 166., 28., height], SHEET);
    let edge = [width - 4., 166., 4., height];
    b.sprite([x + 28., y, 4., height], edge, SHEET);
    picture(b, on, x + 7., y + 7.);
}
