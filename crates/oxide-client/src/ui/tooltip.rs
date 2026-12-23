//! The note beside the pointer that names what it is on: an item in a container, for the most
//! part.
//!
//! Beta draws it one way and release 1.6.4 another, and every screen that has one draws the
//! one chosen under Options > Oxide Settings > Item Tooltips (`set_modern`):
//!
//! - `Style::Classic` is Beta 1.7.3's GuiContainer.drawScreen: the name in white on a black box
//!   three quarters opaque, twelve pixels right of the pointer and twelve up.
//! - `Style::Modern` is 1.6.4's GuiContainer.drawHoveringText: a dark box with a purple edge,
//!   kept on the screen, its first line set apart from the rest.
//!
//! `name` is an item's name in a container Beta has, where the classic one is where Beta
//! draws it, off the screen's edge or not. `draw` is for the screens that are not Beta's, the
//! Creative inventory among them: more lines than one, and kept on the screen either way.
//! `frame` is the box alone, for a note that lays its own lines out: the players of a server
//! in columns, or an option's hint under its button.

use crate::hud::Builder;

/// How a tooltip is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Classic,
    Modern,
}

#[cfg(not(test))]
static MODERN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// A test sets the style for itself alone: tests run side by side.
#[cfg(test)]
thread_local! {
    static MODERN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Chooses the style every tooltip is drawn in from now on: release 1.6.4's, or Beta's.
pub fn set_modern(modern: bool) {
    #[cfg(not(test))]
    MODERN.store(modern, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    MODERN.with(|style| style.set(modern));
}

/// The style chosen.
pub fn style() -> Style {
    #[cfg(not(test))]
    let modern = MODERN.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    let modern = MODERN.with(std::cell::Cell::get);
    if modern {
        Style::Modern
    } else {
        Style::Classic
    }
}

/// An item's name beside the pointer at `mouse`, on a screen `size`, both in GUI pixels: in
/// a container Beta has. Nothing is drawn for an empty name.
pub fn name(b: &mut Builder<'_>, name: &str, mouse: [i32; 2], size: [i32; 2]) {
    if name.is_empty() {
        return;
    }
    match style() {
        // Where Beta draws it, wherever that is.
        Style::Classic => classic(b, &[name], [mouse[0] + 12, mouse[1] - 12]),
        Style::Modern => modern(b, &[name], mouse, size),
    }
}

/// `name` for a stack: what is enchanted has a line for each enchantment under its name, and
/// a potion one for what it does.
pub fn stack(
    b: &mut Builder<'_>,
    stack: crate::inventory::ItemStack,
    own: &str,
    mouse: [i32; 2],
    size: [i32; 2],
) {
    let notes = crate::potions::notes(stack);
    match crate::enchanting::tooltip(stack, own) {
        None if notes.is_empty() => name(b, own, mouse, size),
        lines => {
            let mut lines = lines.unwrap_or_else(|| vec![own.into()]);
            lines.extend(notes);
            draw(b, &lines, mouse, size);
        }
    }
}

/// Lines beside the pointer at `mouse`, kept on a screen `size`: the first is what the pointer
/// is on, the rest say more of it. Nothing is drawn for no lines.
pub fn draw<S: AsRef<str>>(b: &mut Builder<'_>, lines: &[S], mouse: [i32; 2], size: [i32; 2]) {
    if lines.is_empty() {
        return;
    }
    match style() {
        Style::Classic => {
            let (width, height) = extent(b, lines);
            let x = (mouse[0] + 12)
                .min(size[0] - width.ceil() as i32 - 3)
                .max(3);
            let y = (mouse[1] - 12).min(size[1] - height - 3).max(3);
            classic(b, lines, [x, y]);
        }
        Style::Modern => modern(b, lines, mouse, size),
    }
}

/// A button's hint beside the pointer at `mouse`, which it follows: several lines that are
/// all of a kind, ten pixels apart, in the box of the style chosen. It is placed as later
/// Minecraft places a button's tooltip (DefaultTooltipPositioner): twelve pixels right of
/// the pointer and twelve up, to the pointer's left where that would leave the screen's
/// right, and kept within the screen above and below.
pub fn hint<S: AsRef<str>>(b: &mut Builder<'_>, lines: &[S], mouse: [i32; 2], size: [i32; 2]) {
    if lines.is_empty() {
        return;
    }
    let [x, y, width, height] = hint_place(b, lines, mouse, size);
    frame(b, [x as f32, y as f32, width as f32, height as f32]);
    for (row, line) in lines.iter().enumerate() {
        b.text(
            line.as_ref(),
            x as f32,
            (y + row as i32 * 10) as f32,
            [1.; 3],
        );
    }
}

/// Where `hint` puts its lines: their corner, and how wide and high they are together. The
/// box is four pixels larger all round.
pub fn hint_place<S: AsRef<str>>(
    b: &Builder<'_>,
    lines: &[S],
    mouse: [i32; 2],
    size: [i32; 2],
) -> [i32; 4] {
    let (width, height) = extent(b, lines);
    let width = width.ceil() as i32;
    let mut x = mouse[0] + 12;
    if x + width + 4 > size[0] {
        x = (mouse[0] - 12 - width).max(4);
    }
    let y = (mouse[1] - 12).min(size[1] - height - 4).max(4);
    [x, y, width, height]
}

/// The box of the style chosen, about text that takes up `[x, y, width, height]` in GUI
/// pixels: the text is the caller's to draw.
pub fn frame(b: &mut Builder<'_>, [x, y, width, height]: [f32; 4]) {
    match style() {
        Style::Classic => classic_box(b, [x, y, width, height]),
        Style::Modern => modern_box(
            b,
            [
                x.floor() as i32,
                y.floor() as i32,
                width.ceil() as i32,
                height.ceil() as i32,
            ],
        ),
    }
}

/// How wide the widest line is, and how high the lines are together: eight pixels for one,
/// and ten more for each one after it.
fn extent<S: AsRef<str>>(b: &Builder<'_>, lines: &[S]) -> (f32, i32) {
    let width = lines
        .iter()
        .map(|line| b.width(line.as_ref()))
        .fold(0., f32::max);
    (width, 8 + (lines.len() as i32 - 1).max(0) * 10)
}

/// Beta's: the lines with their first at `[x, y]`, on a black box three pixels larger all
/// round (0xC0000000).
fn classic<S: AsRef<str>>(b: &mut Builder<'_>, lines: &[S], [x, y]: [i32; 2]) {
    let (width, height) = extent(b, lines);
    classic_box(b, [x as f32, y as f32, width, height as f32]);
    for (i, line) in lines.iter().enumerate() {
        b.text(line.as_ref(), x as f32, (y + i as i32 * 10) as f32, [1.; 3]);
    }
}

/// Beta's box about text at `[x, y]` that is `width` by `height`.
fn classic_box(b: &mut Builder<'_>, [x, y, width, height]: [f32; 4]) {
    b.alpha(
        [x - 3., y - 3., width + 6., height + 6.],
        [0.; 3],
        192. / 255.,
    );
}

/// Release 1.6.4's box about text at `[x, y]` that is `width` by `height`: 0xF0100010 with its
/// corners cut, and inside it an edge from 0x505000FF down to 0x5028007F.
fn modern_box(b: &mut Builder<'_>, [x, y, width, height]: [i32; 4]) {
    let fill = ([16. / 255., 0., 16. / 255.], 240. / 255.);
    let light = ([80. / 255., 0., 1.], 80. / 255.);
    let dark = ([40. / 255., 0., 127. / 255.], 80. / 255.);
    gradient(b, [x - 3, y - 4, width + 6, 1], fill, fill);
    gradient(b, [x - 3, y + height + 3, width + 6, 1], fill, fill);
    gradient(b, [x - 3, y - 3, width + 6, height + 6], fill, fill);
    gradient(b, [x - 4, y - 3, 1, height + 6], fill, fill);
    gradient(b, [x + width + 3, y - 3, 1, height + 6], fill, fill);
    gradient(b, [x - 3, y - 2, 1, height + 4], light, dark);
    gradient(b, [x + width + 2, y - 2, 1, height + 4], light, dark);
    gradient(b, [x - 3, y - 3, width + 6, 1], light, light);
    gradient(b, [x - 3, y + height + 2, width + 6, 1], dark, dark);
}

/// Release 1.6.4's GuiContainer.drawHoveringText: a dark box with a purple edge beside the
/// pointer, turned to the pointer's left where it would leave the screen's right and kept
/// above its bottom, its first line two pixels apart from the rest.
fn modern<S: AsRef<str>>(b: &mut Builder<'_>, lines: &[S], mouse: [i32; 2], size: [i32; 2]) {
    let width = lines
        .iter()
        .map(|line| b.width(line.as_ref()) as i32)
        .max()
        .unwrap_or(0);
    let count = lines.len() as i32;
    let mut x = mouse[0] + 12;
    let mut y = mouse[1] - 12;
    let mut height = 8;
    if count > 1 {
        height += 2 + (count - 1) * 10;
    }
    if x + width > size[0] {
        x -= 28 + width;
    }
    if y + height + 6 > size[1] {
        y = size[1] - height - 6;
    }
    modern_box(b, [x, y, width, height]);
    for (i, line) in lines.iter().enumerate() {
        b.text(line.as_ref(), x as f32, y as f32, [1.; 3]);
        y += if i == 0 { 12 } else { 10 };
    }
}

/// Gui.drawGradientRect: a rectangle from one color and opacity at the top to another at the
/// bottom.
pub fn gradient(
    b: &mut Builder<'_>,
    [x, y, w, h]: [i32; 4],
    (top, top_alpha): ([f32; 3], f32),
    (bottom, bottom_alpha): ([f32; 3], f32),
) {
    let start = b.mesh.vertices.len();
    b.alpha([x as f32, y as f32, w as f32, h as f32], top, top_alpha);
    // `Builder::quad` lays the corners out from the bottom left round to the top left.
    for vertex in &mut b.mesh.vertices[start..start + 2] {
        vertex.tint = bottom;
        vertex.shade = bottom_alpha;
    }
}

#[cfg(test)]
mod tests;
