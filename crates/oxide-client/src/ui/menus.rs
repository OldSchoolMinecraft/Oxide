//! Beta's scrolling list (GuiSlot) and the screens made of it: the world list and the three
//! statistics lists. The achievement map, which scrolls its own way, is here too.
use crate::hud::Builder;
use crate::inventory::ItemStack;
use crate::mesh::{Mesh, Vertex};
use std::collections::{BTreeMap, BTreeSet};
use web_time::Instant;

/// gui/background.png, achievement/bg.png and gui/slot.png as the shader knows them.
const DIRT: f32 = 24.;
const FRAME: f32 = 46.;
const SLOT: f32 = 47.;
const GREY: [f32; 3] = [144. / 255.; 3];

/// GuiSlot's shape: the list between `top` and `bottom`, rows `slot` high under a `header`.
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub top: f32,
    pub bottom: f32,
    pub slot: f32,
    pub header: f32,
    pub count: usize,
}

impl Layout {
    fn new(w: f32, h: f32, slot: f32, header: f32, count: usize) -> Self {
        let (top, bottom) = (32., h - 64.);
        Self {
            w,
            h,
            top,
            bottom,
            slot,
            header,
            count,
        }
    }
    /// GuiWorldSlot.
    pub fn worlds(w: f32, h: f32, count: usize) -> Self {
        Self::new(w, h, 36., 0., count)
    }
    pub fn texture_packs(w: f32, h: f32, count: usize) -> Self {
        let mut layout = Self::new(w, h, 36., 0., count);
        layout.bottom = h - 51.;
        layout
    }
    /// The Mods screen's list, with two rows of buttons under it as GuiSelectWorld has.
    pub fn mods(w: f32, h: f32, count: usize) -> Self {
        Self::new(w, h, 36., 0., count)
    }
    /// The Get Mods screen's list: slots as the Mods screen's.
    pub fn catalog(w: f32, h: f32, count: usize) -> Self {
        Self::mods(w, h, count)
    }
    /// GuiLanguage's list.
    pub fn languages(w: f32, h: f32, count: usize) -> Self {
        let mut layout = Self::new(w, h, 18., 0., count);
        layout.bottom = h - 61.;
        layout
    }
    fn middle(&self) -> f32 {
        (self.w / 2.).floor()
    }
    fn content(&self) -> f32 {
        self.count as f32 * self.slot + self.header
    }
    /// How far the content overruns the view; negative when it fits.
    fn overrun(&self) -> f32 {
        self.content() - (self.bottom - self.top - 4.)
    }
    /// GuiSlot.bindAmountScrolled: a list shorter than its view sits half way down it.
    fn bind(&self, scrolled: f32) -> f32 {
        let mut most = self.overrun() as i32;
        if most < 0 {
            most /= 2;
        }
        scrolled.max(0.).min(most as f32)
    }
    fn thumb_length(&self) -> f32 {
        let view = self.bottom - self.top;
        let length = ((view * view / self.content().max(1.)) as i32 as f32).max(32.);
        length.min(view - 8.)
    }
    /// GuiSlot.func_27256_c: the row under the pointer.
    pub fn row_at(&self, p: [f32; 2], scrolled: f32) -> Option<usize> {
        let (x, y) = (p[0].floor(), p[1].floor());
        let down = y - self.top - self.header + self.bind(scrolled) as i32 as f32 - 4.;
        let row = (down / self.slot) as usize;
        let across = x >= self.middle() - 110. && x <= self.middle() + 110.;
        (across && down >= 0. && row < self.count).then_some(row)
    }
}

pub enum Press {
    /// A row, and whether it is the second click on it within a quarter of a second.
    Slot(usize, bool),
    /// The header, this far from the list's left edge.
    Header(f32),
    Nothing,
}

/// GuiSlot's scrolling: amountScrolled, the drag under way, and the last row clicked.
#[derive(Default)]
pub struct Slots {
    pub scrolled: f32,
    grab: Option<(f32, f32)>,
    last_click: Option<(usize, Instant)>,
}

impl Slots {
    /// GuiSlot.drawScreen on the frame the button goes down.
    pub fn press(&mut self, l: &Layout, p: [f32; 2]) -> Press {
        self.grab = None;
        self.scrolled = l.bind(self.scrolled);
        let (x, y) = (p[0].floor(), p[1].floor());
        if y < l.top || y > l.bottom {
            return Press::Nothing;
        }
        let middle = l.middle();
        let across = x >= middle - 110. && x <= middle + 110.;
        let down = y - l.top - l.header + self.scrolled as i32 as f32 - 4.;
        let mut pressed = Press::Nothing;
        if let Some(row) = l.row_at(p, self.scrolled) {
            let again = self
                .last_click
                .is_some_and(|(last, at)| last == row && at.elapsed().as_millis() < 250);
            self.last_click = Some((row, Instant::now()));
            pressed = Press::Slot(row, again);
        } else if across && down < 0. {
            // A click on the header doesn't start a drag.
            return Press::Header(x - (middle - 110.));
        }
        // On the scroll bar the thumb follows the pointer; elsewhere the list does.
        let multiplier = if x >= middle + 124. && x <= middle + 130. {
            let track = l.bottom - l.top - l.thumb_length();
            -1. / (track / l.overrun().max(1.))
        } else {
            1.
        };
        self.grab = Some((y, multiplier));
        pressed
    }
    pub fn drag(&mut self, l: &Layout, y: f32) {
        if let Some((last, multiplier)) = &mut self.grab {
            self.scrolled -= (y.floor() - *last) * *multiplier;
            *last = y.floor();
            self.scrolled = l.bind(self.scrolled);
        }
    }
    pub fn release(&mut self) {
        self.grab = None;
    }
    /// The mouse wheel, which Beta's lists did not answer to.
    pub fn wheel(&mut self, l: &Layout, notches: f32) {
        self.scrolled = l.bind(self.scrolled - notches * l.slot / 2.);
    }
}

fn tint(b: &mut Builder<'_>, from: usize, color: [f32; 3]) {
    for v in &mut b.mesh.vertices[from..] {
        v.tint = color;
    }
}

/// gui/background.png tiled every 32 pixels from the screen's corner, `shift` further down
/// the texture, as GuiSlot and GuiScreen.drawBackground lay it.
fn dirt(b: &mut Builder<'_>, [x, y, w, h]: [f32; 4], shift: f32, shade: f32) {
    let start = b.mesh.vertices.len();
    let mut tile_y = ((y + shift) / 32.).floor() * 32. - shift;
    while tile_y < y + h {
        let (y0, y1) = (tile_y.max(y), (tile_y + 32.).min(y + h));
        let mut tile_x = (x / 32.).floor() * 32.;
        while tile_x < x + w {
            let (x0, x1) = (tile_x.max(x), (tile_x + 32.).min(x + w));
            if x1 > x0 && y1 > y0 {
                let source = [
                    (x0 - tile_x) * 8.,
                    (y0 - tile_y) * 8.,
                    (x1 - x0) * 8.,
                    (y1 - y0) * 8.,
                ];
                b.sprite([x0, y0, x1 - x0, y1 - y0], source, DIRT);
            }
            tile_x += 32.;
        }
        tile_y += 32.;
    }
    tint(b, start, [shade; 3]);
}

/// A black rectangle fading from one opacity at its top to another at its bottom.
fn fade(b: &mut Builder<'_>, rect: [f32; 4], top: f32, bottom: f32) {
    let start = b.mesh.vertices.len();
    b.alpha(rect, [0.; 3], 1.);
    for (v, alpha) in b.mesh.vertices[start..]
        .iter_mut()
        .zip([bottom, bottom, top, top])
    {
        v.shade = alpha;
    }
}

/// GuiScreen.drawWorldBackground with a world behind it: C0101010 down to D0101010.
pub fn world_background(b: &mut Builder<'_>, w: f32, h: f32) {
    let start = b.mesh.vertices.len();
    b.alpha([0., 0., w, h], [16. / 255.; 3], 1.);
    for (v, alpha) in b.mesh.vertices[start..]
        .iter_mut()
        .zip([208., 208., 192., 192.])
    {
        v.shade = alpha / 255.;
    }
}

/// Shared dirt shades and edge shadows for the multiplayer browser.
pub fn browser_background(b: &mut Builder<'_>, w: f32, h: f32, top: f32, bottom: f32) {
    dirt(b, [0., top, w, bottom - top], 0., 32. / 255.);
    dirt(b, [0., 0., w, top], 0., 64. / 255.);
    dirt(b, [0., bottom, w, h - bottom], 0., 64. / 255.);
    fade(b, [0., top, w, 4.], 1., 0.);
    fade(b, [0., bottom - 4., w, 4.], 0., 1.);
}

/// A tooltip: GuiSlotStats' label on a C0000000 plate up and right of the pointer.
fn label(b: &mut Builder<'_>, text: &str, mouse: [f32; 2]) {
    let text = text.trim();
    if !text.is_empty() {
        let (x, y) = (mouse[0].floor() + 12., mouse[1].floor() - 12.);
        b.alpha([x - 3., y - 3., b.width(text) + 6., 14.], [0.; 3], 0.75);
        b.text(text, x, y, [1.; 3]);
    }
}

/// What draws a list's rows: the row (`None` for the header) and where it goes.
type Draw<'a> = dyn FnMut(&mut Builder<'_>, Option<usize>, f32, f32) + 'a;

/// GuiSlot.drawScreen. `draw` is handed each row in view, and `None` for the header.
fn list(
    b: &mut Builder<'_>,
    l: &Layout,
    scrolled: f32,
    selected: Option<usize>,
    draw: &mut Draw<'_>,
) {
    let scrolled = l.bind(scrolled) as i32 as f32;
    let middle = l.middle();
    dirt(b, [0., l.top, l.w, l.bottom - l.top], scrolled, 32. / 255.);
    let x = middle - 92. - 16.;
    let first = l.top + 4. - scrolled;
    if l.header > 0. {
        draw(b, None, x, first);
    }
    for row in 0..l.count {
        let y = first + row as f32 * l.slot + l.header;
        let height = l.slot - 4.;
        if y <= l.bottom && y + height >= l.top {
            if selected == Some(row) {
                b.solid([middle - 110., y - 2., 220., height + 4.], [128. / 255.; 3]);
                b.solid([middle - 109., y - 1., 218., height + 2.], [0.; 3]);
            }
            draw(b, Some(row), x, y);
        }
    }
    // The bands above and below hide whatever ran out of the list, under a 4 pixel shadow.
    dirt(b, [0., 0., l.w, l.top], 0., 64. / 255.);
    dirt(b, [0., l.bottom, l.w, l.h - l.bottom], 0., 64. / 255.);
    fade(b, [0., l.top, l.w, 4.], 1., 0.);
    fade(b, [0., l.bottom - 4., l.w, 4.], 0., 1.);
    let overrun = l.overrun();
    if overrun > 0. {
        let length = l.thumb_length();
        let track = l.bottom - l.top - length;
        let y = ((scrolled * track / overrun) as i32 as f32 + l.top).max(l.top);
        b.solid([middle + 124., l.top, 6., l.bottom - l.top], [0.; 3]);
        b.solid([middle + 124., y, 6., length], [128. / 255.; 3]);
        b.solid([middle + 124., y, 5., length - 1.], [192. / 255.; 3]);
    }
}

/// A world in GuiSelectWorld's list: its name, and its folder, last play and size.
pub struct WorldRow {
    pub name: String,
    pub detail: String,
}

/// GuiWorldSlot.drawSlot.
pub fn worlds(
    b: &mut Builder<'_>,
    l: &Layout,
    scrolled: f32,
    rows: &[WorldRow],
    selected: Option<usize>,
) {
    list(b, l, scrolled, selected, &mut |b, row, x, y| {
        if let Some(world) = row.and_then(|row| rows.get(row)) {
            b.text(&world.name, x + 2., y + 1., [1.; 3]);
            b.text(&world.detail, x + 2., y + 12., [128. / 255.; 3]);
        }
    });
}

/// GuiTexturePackSlot.drawSlot, with thumbnails rasterized at the slot's on-screen pixel size
/// so icons larger than 32 pixels keep their detail at higher GUI scales.
/// GuiSlotLanguage.drawSlot: each language's name and region, centred.
pub fn languages(
    b: &mut Builder<'_>,
    l: &Layout,
    scrolled: f32,
    languages: &[crate::lang::Language],
    selected: Option<usize>,
) {
    let middle = l.middle();
    list(b, l, scrolled, selected, &mut |b, row, _, y| {
        if let Some(language) = row.and_then(|row| languages.get(row)) {
            b.center(&language.label(), middle, y + 1., [1.; 3]);
        }
    });
}

pub fn texture_packs(
    b: &mut Builder<'_>,
    l: &Layout,
    scrolled: f32,
    packs: &[crate::assets::TexturePack],
    selected: Option<usize>,
) {
    list(b, l, scrolled, selected, &mut |b, row, x, y| {
        if let Some(pack) = row.and_then(|row| packs.get(row)) {
            // Screen pixels across the slot, but never more than the icon has to show.
            let source = pack.thumbnail.width().max(pack.thumbnail.height());
            let side = ((32. * b.scale).round() as u32).clamp(32, source.max(32));
            let resized;
            let icon = if pack.thumbnail.dimensions() == (side, side) {
                &pack.thumbnail
            } else {
                resized = image::imageops::resize(
                    &pack.thumbnail,
                    side,
                    side,
                    image::imageops::FilterType::Nearest,
                );
                &resized
            };
            let cell = 32. / side as f32;
            for py in 0..side {
                let mut px = 0;
                while px < side {
                    let color = icon.get_pixel(px, py).0;
                    let start = px;
                    px += 1;
                    while px < side && icon.get_pixel(px, py).0 == color {
                        px += 1;
                    }
                    b.alpha(
                        [
                            x + start as f32 * cell,
                            y + py as f32 * cell,
                            (px - start) as f32 * cell,
                            cell,
                        ],
                        [
                            color[0] as f32 / 255.,
                            color[1] as f32 / 255.,
                            color[2] as f32 / 255.,
                        ],
                        color[3] as f32 / 255.,
                    );
                }
            }
            b.text(&pack.name, x + 34., y + 1., [1.; 3]);
            b.text(&pack.description[0], x + 34., y + 12., [128. / 255.; 3]);
            b.text(&pack.description[1], x + 34., y + 22., [128. / 255.; 3]);
        }
    });
}

/// A key of a mod's, as the Controls screen's page of mod keys lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModKey {
    /// The mod and its binding, by their ids.
    pub owner: String,
    pub id: String,
    /// What the player reads: what the key does, and the mod's name under it.
    pub label: String,
    pub from: String,
    pub key: String,
}

/// A mod in the Mods screen's list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// The line under the description: where the mod is from, or why it is not running.
    pub detail: String,
    /// It is switched on and running.
    pub on: bool,
    /// Its pack is sound, so it can be switched on and off.
    pub usable: bool,
    /// Its box is ticked: Enable and Disable act on it.
    pub checked: bool,
    /// It was stopped for failing, or could not be loaded: `detail` says why.
    pub failed: bool,
}

/// A mod of the Get Mods screen's list: one of the repository's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogRow {
    pub name: String,
    pub version: String,
    pub description: String,
    /// The line under the description: what is installed, or why it cannot be.
    pub detail: String,
    pub state: CatalogState,
}

/// Where a mod of the repository stands with this client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogState {
    /// Not installed.
    New,
    /// An older version is installed.
    Update,
    /// This version, or a later one, is installed.
    Installed,
    /// This client cannot run it, or it may not be installed from here.
    Unusable,
}

impl CatalogState {
    /// The word at the slot's right, and its colour.
    fn tag(self) -> (&'static str, [f32; 3]) {
        match self {
            Self::New => ("NEW", [85. / 255., 1., 85. / 255.]),
            Self::Update => ("UPDATE", [1., 1., 85. / 255.]),
            Self::Installed => ("INSTALLED", [128. / 255.; 3]),
            Self::Unusable => ("N/A", [1., 85. / 255., 85. / 255.]),
        }
    }
}

/// The Get Mods screen's slots: each mod's name and version with where it stands at the right,
/// what it says of itself, and what is installed of it or why it cannot be. The chosen one is
/// outlined, as a texture pack is.
pub fn catalog(
    b: &mut Builder<'_>,
    l: &Layout,
    scrolled: f32,
    rows: &[CatalogRow],
    selected: Option<usize>,
) {
    const WIDTH: f32 = 210.;
    let grey = [128. / 255.; 3];
    list(b, l, scrolled, selected, &mut |b, row, x, y| {
        let Some(row) = row.and_then(|row| rows.get(row)) else {
            return;
        };
        let x = x + 2.;
        let (tag, color) = row.state.tag();
        let tag_width = b.width(tag);
        b.text(tag, x + WIDTH - tag_width, y + 1., color);
        let name = crate::hud::fit(&row.name, b, WIDTH - tag_width - 8.);
        b.text(&name, x, y + 1., [1.; 3]);
        let version_at = b.width(&name) + 4.;
        if version_at + b.width(&row.version) <= WIDTH - tag_width - 8. {
            b.text(&row.version, x + version_at, y + 1., grey);
        }
        b.text(
            &crate::hud::fit(&row.description, b, WIDTH),
            x,
            y + 12.,
            grey,
        );
        b.text(
            &crate::hud::fit(&row.detail, b, WIDTH),
            x,
            y + 22.,
            if row.state == CatalogState::Unusable {
                [1., 85. / 255., 85. / 255.]
            } else {
                [80. / 255.; 3]
            },
        );
    });
}

/// A row's tick box: ten pixels square, with the tick when the row is chosen.
fn check_box(b: &mut Builder<'_>, x: f32, y: f32, checked: bool) {
    b.solid([x, y, 10., 10.], [160. / 255.; 3]);
    b.solid([x + 1., y + 1., 8., 8.], [0.; 3]);
    if checked {
        // A short stroke down to the right, then a long one up.
        for (px, py) in [
            (1., 4.),
            (2., 5.),
            (3., 6.),
            (4., 5.),
            (5., 4.),
            (6., 3.),
            (7., 2.),
        ] {
            b.solid([x + 1. + px, y + py, 1., 2.], [1.; 3]);
        }
    }
}

/// A mod's slot: its tick box, its name and version with ON or OFF at the right, what it says
/// of itself, and its id or the reason it is not running. A mod that cannot run has no box.
pub fn mods(b: &mut Builder<'_>, l: &Layout, scrolled: f32, rows: &[ModRow]) {
    // The text starts past the box, and runs to the slot's right edge.
    const INDENT: f32 = 16.;
    const WIDTH: f32 = 212. - INDENT;
    let (grey, red) = ([128. / 255.; 3], [1., 85. / 255., 85. / 255.]);
    list(b, l, scrolled, None, &mut |b, row, x, y| {
        let Some(row) = row.and_then(|row| rows.get(row)) else {
            return;
        };
        if row.usable {
            check_box(b, x + 2., y + 11., row.checked);
        }
        let x = x + 2. + INDENT;
        let (state, color) = if row.on {
            ("ON", [85. / 255., 1., 85. / 255.])
        } else if !row.usable {
            ("ERROR", red)
        } else if row.failed {
            ("STOPPED", red)
        } else {
            ("OFF", grey)
        };
        let state_width = b.width(state);
        b.text(state, x + WIDTH - state_width, y + 1., color);
        let name = crate::hud::fit(&row.name, b, WIDTH - state_width - 8.);
        b.text(&name, x, y + 1., [1.; 3]);
        let version_at = b.width(&name) + 4.;
        if version_at + b.width(&row.version) <= WIDTH - state_width - 8. {
            b.text(&row.version, x + version_at, y + 1., grey);
        }
        // A row with nothing to say of itself has its last line straight under its name.
        let detail_at = if row.description.is_empty() { 12. } else { 22. };
        b.text(
            &crate::hud::fit(&row.description, b, WIDTH),
            x,
            y + 12.,
            grey,
        );
        b.text(
            &crate::hud::fit(&row.detail, b, WIDTH),
            x,
            y + detail_at,
            if row.failed { red } else { [80. / 255.; 3] },
        );
    });
}

/// SimpleDateFormat's default in the US, "M/d/yy h:mm a", in the computer's time zone.
pub fn date(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let (year, month, day, hour, minute) = local(seconds).unwrap_or_else(|| civil(seconds));
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = if hour % 12 == 0 { 12 } else { hour % 12 };
    format!(
        "{month}/{day}/{:02} {hour}:{minute:02} {half}",
        year.rem_euclid(100)
    )
}

/// Year, month, day, hour and minute of a Unix time in UTC.
fn civil(seconds: i64) -> (i64, i64, i64, i64, i64) {
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day_of_era = z.rem_euclid(146097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest % 3600 / 60)
}

#[cfg(windows)]
fn local(seconds: i64) -> Option<(i64, i64, i64, i64, i64)> {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const std::ffi::c_void,
            universal: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
    }
    let (year, month, day, hour, minute) = civil(seconds);
    let universal = SystemTime {
        year: u16::try_from(year).ok()?,
        month: month as u16,
        day: day as u16,
        hour: hour as u16,
        minute: minute as u16,
        ..Default::default()
    };
    let mut local = SystemTime::default();
    // A null zone means the system's own; both pointers are to whole SYSTEMTIMEs.
    let converted =
        unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &universal, &mut local) };
    (converted != 0).then(|| {
        let [year, month, day, hour, minute] =
            [local.year, local.month, local.day, local.hour, local.minute].map(i64::from);
        (year, month, day, hour, minute)
    })
}

#[cfg(not(windows))]
fn local(seconds: i64) -> Option<(i64, i64, i64, i64, i64)> {
    let output = std::process::Command::new("date")
        .args(["-d", &format!("@{seconds}"), "+%Y %m %d %H %M"])
        .output()
        .ok()?;
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let mut parts = text.split_whitespace().map(|part| part.parse().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ))
}

/// NumberFormat.getIntegerInstance(Locale.US).
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(c);
    }
    text
}

/// StatTypeTime: ticks as the largest unit that passes a half.
fn time(ticks: u64) -> String {
    let seconds = ticks as f64 / 20.;
    let minutes = seconds / 60.;
    let hours = minutes / 60.;
    let days = hours / 24.;
    let years = days / 365.;
    if years > 0.5 {
        format!("{years:.2} y")
    } else if days > 0.5 {
        format!("{days:.2} d")
    } else if hours > 0.5 {
        format!("{hours:.2} h")
    } else if minutes > 0.5 {
        format!("{minutes:.2} m")
    } else {
        format!("{seconds:?} s")
    }
}

/// StatTypeDistance: centimetres.
fn distance(centimetres: u64) -> String {
    let metres = centimetres as f64 / 100.;
    let kilometres = metres / 1000.;
    if kilometres > 0.5 {
        format!("{kilometres:.2} km")
    } else if metres > 0.5 {
        format!("{metres:.2} m")
    } else {
        format!("{centimetres} cm")
    }
}

/// How a statistic's count is written out.
type Shown = fn(u64) -> String;

/// StatList's general statistics in the order they register: id, name, and how it's shown.
const GENERAL: [(i32, &str, Shown); 23] = [
    (1000, "Times played", grouped),
    (1001, "Worlds played", grouped),
    (1002, "Saves loaded", grouped),
    (1003, "Multiplayer joins", grouped),
    (1004, "Games quit", grouped),
    (1100, "Minutes Played", time),
    (2000, "Distance Walked", distance),
    (2001, "Distance Swum", distance),
    (2002, "Distance Fallen", distance),
    (2003, "Distance Climbed", distance),
    (2004, "Distance Flown", distance),
    (2005, "Distance Dove", distance),
    (2006, "Distance by Minecart", distance),
    (2007, "Distance by Boat", distance),
    (2008, "Distance by Pig", distance),
    (2010, "Jumps", grouped),
    (2011, "Items Dropped", grouped),
    (2020, "Damage Dealt", grouped),
    (2021, "Damage Taken", grouped),
    (2022, "Number of Deaths", grouped),
    (2023, "Mob Kills", grouped),
    (2024, "Player Kills", grouped),
    (2025, "Fish Caught", grouped),
];

pub const MINED: i32 = 16777216;
const CRAFTED: i32 = 16842752;
const USED: i32 = 16908288;
const DEPLETED: i32 = 16973824;

/// StatList.replaceAllSimilarBlocks: blocks counted as another, such as grass as dirt.
pub fn counted_as(block: u16) -> u16 {
    match block {
        2 | 60 => 3,
        9 => 8,
        40 => 39,
        43 => 44,
        62 => 61,
        74 => 73,
        76 => 75,
        91 => 86,
        94 => 93,
        other => other,
    }
}

/// Every block and item id, and those a recipe or a furnace turns out.
type Catalogue = (Vec<u16>, BTreeSet<u16>);

fn catalogue() -> &'static Catalogue {
    static CATALOGUE: std::sync::OnceLock<Catalogue> = std::sync::OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/beta-reference.json"))
                .expect("registry");
        let id = |v: &serde_json::Value| v["id"].as_u64().unwrap_or(0) as u16;
        let mut ids: Vec<u16> = data["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(id)
            .collect();
        ids.sort_unstable();
        let made = ["recipes", "smelting"]
            .iter()
            .flat_map(|list| data[*list].as_array().expect("recipes"))
            .map(|recipe| id(&recipe["output"]))
            .collect();
        (ids, made)
    })
}

/// A block or item in GuiSlotStats: its three columns, `None` where Beta keeps no such count.
pub struct Row {
    pub id: u16,
    pub values: [Option<u64>; 3],
}

/// GuiStats: the three lists as they stood when the screen opened, and how they're sorted.
#[derive(Default)]
pub struct Stats {
    pub tab: usize,
    general: Vec<String>,
    pub blocks: Vec<Row>,
    pub items: Vec<Row>,
    pub lists: [Slots; 3],
    /// Each list's sorted column and direction, as GuiSlotStats keeps them.
    sort: [(Option<usize>, i32); 3],
    /// The column header held down.
    pub pressed: Option<usize>,
}

impl Stats {
    pub fn new(values: &BTreeMap<i32, u64>) -> Self {
        let count = |id: i32| values.get(&id).copied().unwrap_or(0);
        let (ids, made) = catalogue();
        // Blocks whose statistics Beta turns off, and those counted as another block.
        let unlisted = [
            7, 8, 9, 10, 11, 18, 26, 51, 52, 55, 59, 63, 64, 68, 71, 83, 92, 93, 94, 96,
        ];
        let mut stats = Self {
            general: GENERAL
                .iter()
                .map(|&(id, _, show)| show(count(id)))
                .collect(),
            ..Self::default()
        };
        for &id in ids {
            let shown = |row: &Row| row.values.iter().flatten().any(|&v| v > 0);
            if id < 256 {
                if unlisted.contains(&id) || counted_as(id) != id {
                    continue;
                }
                // A block nothing makes shows what its twin's recipe made (pumpkins, lanterns).
                let twin = || (0..256).find(|&b| made.contains(&b) && counted_as(b) == id);
                let recipe = made.contains(&id).then_some(id).or_else(twin);
                let crafted = recipe.map(|b| count(CRAFTED + i32::from(b)));
                let used = Some(count(USED + i32::from(id)));
                let row = Row {
                    id,
                    values: [crafted, used, Some(count(MINED + i32::from(id)))],
                };
                if shown(&row) {
                    stats.blocks.push(row);
                }
            } else {
                let worn = crate::registry::max_damage(id) > 0;
                let depleted = worn.then(|| count(DEPLETED + i32::from(id)));
                let crafted = made.contains(&id).then(|| count(CRAFTED + i32::from(id)));
                let row = Row {
                    id,
                    values: [depleted, crafted, Some(count(USED + i32::from(id)))],
                };
                if shown(&row) {
                    stats.items.push(row);
                }
            }
        }
        stats
    }
    fn rows(&self) -> &[Row] {
        if self.tab == 1 {
            &self.blocks
        } else {
            &self.items
        }
    }
    pub fn layout(&self, w: f32, h: f32) -> Layout {
        match self.tab {
            0 => Layout::new(w, h, 10., 0., GENERAL.len()),
            _ => Layout::new(w, h, 20., 20., self.rows().len()),
        }
    }
    /// GuiSlotStats.func_27255_a: a click on the header picks the column it lands on.
    pub fn header(&mut self, x: f32) -> bool {
        self.pressed = [79., 129., 179.]
            .iter()
            .position(|&left| x >= left && x < left + 36.);
        let Some(column) = self.pressed.filter(|_| self.tab > 0) else {
            return false;
        };
        // func_27266_c: highest first, then lowest first, then back to the order of ids.
        let sort = &mut self.sort[self.tab];
        *sort = match *sort {
            (Some(now), -1) if now == column => (Some(column), 1),
            (Some(now), _) if now == column => (None, 0),
            _ => (Some(column), -1),
        };
        let (column, direction) = *sort;
        let rows = if self.tab == 1 {
            &mut self.blocks
        } else {
            &mut self.items
        };
        // SorterStatsBlock and SorterStatsItem: a missing count goes last, ties go by id.
        rows.sort_by(|a, b| {
            let by_count = column.map_or(std::cmp::Ordering::Equal, |c| {
                match (a.values[c], b.values[c]) {
                    (None, None) => std::cmp::Ordering::Equal,
                    (None, _) => std::cmp::Ordering::Greater,
                    (_, None) => std::cmp::Ordering::Less,
                    (Some(x), Some(y)) if direction < 0 => y.cmp(&x),
                    (Some(x), Some(y)) => x.cmp(&y),
                }
            });
            by_count.then(a.id.cmp(&b.id))
        });
        true
    }
    /// GuiStats.drawScreen up to its title: the list in view and what the pointer rests on.
    pub fn draw(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) {
        let l = self.layout(w, h);
        let scrolled = self.lists[self.tab].scrolled;
        if self.tab == 0 {
            list(b, &l, scrolled, None, &mut |b, row, x, y| {
                let Some(row) = row else { return };
                let color = if row % 2 == 0 { [1.; 3] } else { GREY };
                b.text(GENERAL[row].1, x + 2., y + 1., color);
                let value = &self.general[row];
                b.text(value, x + 2. + 213. - b.width(value), y + 1., color);
            });
            return;
        }
        const COLUMNS: [f32; 3] = [115., 165., 215.];
        let slot = |b: &mut Builder<'_>, x: f32, y: f32, u: f32, v: f32| {
            // gui/slot.png is 128 pixels across.
            b.sprite([x, y, 18., 18.], [u * 2., v * 2., 36., 36.], SLOT);
        };
        let rows = self.rows();
        let (sorted, direction) = self.sort[self.tab];
        list(b, &l, scrolled, None, &mut |b, row, x, y| {
            let Some(row) = row else {
                // GuiSlotStats.func_27260_a: three buttons, the sorting arrow, then their icons.
                for (column, right) in COLUMNS.iter().enumerate() {
                    let v = if self.pressed == Some(column) {
                        0.
                    } else {
                        18.
                    };
                    slot(b, x + right - 18., y + 1., 0., v);
                }
                if let Some(column) = sorted {
                    let u = if direction == 1 { 36. } else { 18. };
                    slot(b, x + [79., 129., 179.][column], y + 1., u, 0.);
                }
                let icons = if self.tab == 1 {
                    [18., 36., 54.]
                } else {
                    [72., 18., 36.]
                };
                for (column, right) in COLUMNS.iter().enumerate() {
                    let sunk = if self.pressed == Some(column) { 1. } else { 0. };
                    slot(b, x + right - 18. + sunk, y + 1. + sunk, icons[column], 18.);
                }
                return;
            };
            let color = if row % 2 == 0 { [1.; 3] } else { GREY };
            slot(b, x + 41., y + 1., 0., 0.);
            b.item(
                ItemStack {
                    id: rows[row].id,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                },
                x + 42.,
                y + 2.,
            );
            for (value, right) in rows[row].values.iter().zip(COLUMNS) {
                let text = value.map_or_else(|| "-".into(), grouped);
                b.text(&text, x + right - b.width(&text), y + 5., color);
            }
        });
        // GuiSlotStats.func_27257_b: the item's name by its icon, a column's by its header.
        let (x, y) = (mouse[0].floor(), mouse[1].floor());
        let left = l.middle() - 92. - 16.;
        if y < l.top || y > l.bottom {
            return;
        }
        if let Some(row) = l.row_at(mouse, scrolled) {
            if x >= left + 40. && x <= left + 60. {
                let stack = ItemStack {
                    id: rows[row].id,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                };
                label(b, crate::item_names::name(stack).unwrap_or_default(), mouse);
            }
        } else if let Some(column) = COLUMNS
            .iter()
            .position(|right| x >= left + right - 18. && x <= left + right)
        {
            let names = if self.tab == 1 {
                ["Times Crafted", "Times Used", "Times Mined"]
            } else {
                ["Times Depleted", "Times Crafted", "Times Used"]
            };
            label(b, names[column], mouse);
        }
    }
}

/// AchievementList: each achievement's column and row on the map, its icon, and whether
/// its frame is the spiked one. The names and parents are `statistics::ACHIEVEMENTS`.
const PLACES: [(i32, i32, u16, bool); 16] = [
    (0, 0, 340, false),
    (2, 1, 17, false),
    (4, -1, 58, false),
    (4, 2, 270, false),
    (3, 4, 62, false),
    (1, 4, 265, false),
    (2, -3, 290, false),
    (-1, -3, 297, false),
    (0, -5, 354, false),
    (6, 2, 274, false),
    (2, 6, 350, false),
    (2, 3, 66, true),
    (6, -1, 268, false),
    (8, -1, 352, false),
    (7, -3, 334, false),
    (8, -4, 329, true),
];
/// How far the map scrolls: from the least column and row to the greatest.
const MAP_LEAST: [f64; 2] = [-24. - 112., -5. * 24. - 112.];
const MAP_MOST: [f64; 2] = [8. * 24. - 77., 6. * 24. - 77.];

/// GuiAchievements: where the map is scrolled to, the drag moving it, and what's achieved.
pub struct Map {
    at: [f64; 2],
    /// Whether the button is down, and where the pointer last was inside the opening.
    down: bool,
    drag: Option<[f32; 2]>,
    pub done: [bool; 16],
}

impl Map {
    /// Opened looking at the first achievement.
    pub fn new(done: [bool; 16]) -> Self {
        // 0 * 24 - 141 / 2 - 12 and 0 * 24 - 141 / 2, in whole numbers.
        Self {
            at: [-82., -70.],
            down: false,
            drag: None,
            done,
        }
    }
    fn corner(w: f32, h: f32) -> (f32, f32) {
        (((w - 256.) / 2.).floor(), ((h - 202.) / 2.).floor())
    }
    /// The part of the window a drag may start and go on in.
    fn held(p: [f32; 2], w: f32, h: f32) -> bool {
        let (x, y) = Self::corner(w, h);
        p[0] >= x + 8. && p[0] < x + 8. + 224. && p[1] >= y + 17. && p[1] < y + 17. + 155.
    }
    pub fn press(&mut self, p: [f32; 2], w: f32, h: f32) {
        self.down = true;
        self.drag = Self::held(p, w, h).then_some(p);
    }
    /// The map follows the pointer while it is inside the opening with the button down,
    /// wherever the press began.
    pub fn drag(&mut self, p: [f32; 2], w: f32, h: f32) {
        if !self.down || !Self::held(p, w, h) {
            return;
        }
        if let Some(last) = self.drag {
            for (axis, at) in self.at.iter_mut().enumerate() {
                let moved = f64::from(p[axis].floor() - last[axis].floor());
                *at = (*at - moved).clamp(MAP_LEAST[axis], MAP_MOST[axis] - 1.);
            }
        }
        self.drag = Some(p);
    }
    pub fn release(&mut self) {
        self.down = false;
        self.drag = None;
    }
    fn open(&self, achievement: usize) -> bool {
        crate::statistics::ACHIEVEMENTS[achievement]
            .1
            .is_none_or(|parent| self.done[parent])
    }
    /// GuiAchievements.func_27109_b up to the window's frame. Returns the achievement the
    /// pointer is on.
    pub fn draw(&self, b: &mut Builder<'_>, w: f32, h: f32, mouse: [f32; 2]) -> Option<usize> {
        let (x0, y0) = Self::corner(w, h);
        let (view_x, view_y) = (x0 + 16., y0 + 17.);
        let at = [0, 1].map(|axis| {
            self.at[axis]
                .floor()
                .clamp(MAP_LEAST[axis], MAP_MOST[axis] - 1.) as i32
        });
        let from = (b.mesh.vertices.len(), b.mesh.indices.len());
        // The ground behind: sand, dirt, stone with ores, and bedrock at the bottom.
        let (column0, row0) = ((at[0] + 288) >> 4, (at[1] + 288) >> 4);
        let (off_x, off_y) = ((at[0] + 288) % 16, (at[1] + 288) % 16);
        let mut row = 0;
        while row * 16 - off_y < 155 {
            let depth = row0 + row;
            let shade = 0.6 - depth as f32 / 25. * 0.3;
            let mut column = 0;
            while column * 16 - off_x < 224 {
                let mut random = crate::biome::JavaRandom::new(i64::from(1234 + column0 + column));
                random.bits(32);
                let kind = random.int(1 + depth as u32) as i32 + depth / 2;
                let tile = if kind > 37 || depth == 35 {
                    17
                } else if kind == 22 {
                    if random.int(2) == 0 { 50 } else { 51 }
                } else if kind == 10 {
                    33
                } else if kind == 8 {
                    34
                } else if kind > 4 {
                    1
                } else if kind > 0 {
                    2
                } else {
                    18
                };
                let rect = [
                    view_x + (column * 16 - off_x) as f32,
                    view_y + (row * 16 - off_y) as f32,
                    16.,
                    16.,
                ];
                b.quad(
                    rect,
                    [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                    0.,
                    tile,
                    [shade; 3],
                );
                column += 1;
            }
            row += 1;
        }
        let millis = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let pulse = ((millis % 600) as f64 / 600. * std::f64::consts::TAU).sin();
        let spot = |i: usize| {
            let (column, row, ..) = PLACES[i];
            ((column * 24 - at[0]) as f32, (row * 24 - at[1]) as f32)
        };
        // Lines to each achievement from the one before it: across, then up or down.
        for (i, (_, parent, _)) in crate::statistics::ACHIEVEMENTS.iter().enumerate() {
            let Some(parent) = *parent else { continue };
            let (ax, ay) = spot(i);
            let (px, py) = spot(parent);
            let (ax, ay, px, py) = (
                ax + 11. + view_x,
                ay + 11. + view_y,
                px + 11. + view_x,
                py + 11. + view_y,
            );
            let (color, alpha) = if self.done[i] {
                ([112. / 255.; 3], 1.)
            } else if self.open(i) {
                ([0., 1., 0.], if pulse > 0.6 { 1. } else { 130. / 255. })
            } else {
                ([0.; 3], 1.)
            };
            b.alpha([ax.min(px), ay, (ax - px).abs() + 1., 1.], color, alpha);
            b.alpha(
                [px, ay.min(py) + 1., 1., ((ay - py).abs() - 1.).max(0.)],
                color,
                alpha,
            );
        }
        let mut pointed = None;
        let (mx, my) = (mouse[0].floor(), mouse[1].floor());
        let over_view = mx >= view_x && my >= view_y && mx < view_x + 224. && my < view_y + 155.;
        for (i, &(.., icon, special)) in PLACES.iter().enumerate() {
            let (x, y) = spot(i);
            if !(-24. ..=224.).contains(&x) || !(-24. ..=155.).contains(&y) {
                continue;
            }
            let (x, y) = (view_x + x, view_y + y);
            let brightness = if self.done[i] {
                1.
            } else if self.open(i) {
                if pulse < 0.6 { 0.6 } else { 0.8 }
            } else {
                0.3
            };
            let start = b.mesh.vertices.len();
            b.sprite(
                [x - 2., y - 2., 26., 26.],
                [if special { 26. } else { 0. }, 202., 26., 26.],
                FRAME,
            );
            tint(b, start, [brightness; 3]);
            let start = b.mesh.vertices.len();
            b.item(
                ItemStack {
                    id: icon,
                    count: 1,
                    damage: 0,
                    enchants: Default::default(),
                },
                x + 3.,
                y + 3.,
            );
            if !self.open(i) {
                // One out of reach is drawn nearly black.
                for v in &mut b.mesh.vertices[start..] {
                    v.tint = v.tint.map(|c| c * 0.1);
                }
            }
            if over_view && mx >= x && mx <= x + 22. && my >= y && my <= y + 22. {
                pointed = Some(i);
            }
        }
        // Beta's depth test keeps all of that inside the window's opening.
        clip(
            &mut b.mesh,
            from,
            [view_x, view_y, 224., 155.].map(|v| v * b.scale),
        );
        b.sprite([x0, y0, 256., 202.], [0., 0., 256., 202.], FRAME);
        pointed
    }
    /// What GuiAchievements draws over its button: the pointed achievement's note, and the
    /// window's title. `key` is the inventory key's name.
    pub fn draw_over(
        &self,
        b: &mut Builder<'_>,
        w: f32,
        h: f32,
        mouse: [f32; 2],
        pointed: Option<usize>,
        key: &str,
    ) {
        if let Some(i) = pointed {
            let (name, parent, text) = crate::statistics::ACHIEVEMENTS[i];
            let (x, y) = (mouse[0].floor() + 12., mouse[1].floor() - 4.);
            let width = b.width(name).max(120.);
            let special = PLACES[i].3;
            let plate = |b: &mut Builder<'_>, height: f32| {
                b.alpha(
                    [x - 3., y - 3., width + 6., height + 12. + 6.],
                    [0.; 3],
                    0.75,
                );
            };
            if self.open(i) {
                let lines = wrapped(b, &text.replace("%1$s", key), width);
                let mut height = (lines.len() as f32 * 8.).max(8.);
                if self.done[i] {
                    height += 12.;
                }
                plate(b, height);
                for (line, text) in lines.iter().enumerate() {
                    b.text_plain(text, x, y + 12. + line as f32 * 8., [160. / 255.; 3]);
                }
                if self.done[i] {
                    b.text("Taken!", x, y + height + 4., [144. / 255., 144. / 255., 1.]);
                }
            } else {
                let parent = parent.map_or("", |p| crate::statistics::ACHIEVEMENTS[p].0);
                let lines = wrapped(b, &format!("Requires '{parent}'"), width);
                plate(b, (lines.len() as f32 * 8.).max(8.));
                for (line, text) in lines.iter().enumerate() {
                    b.text_plain(
                        text,
                        x,
                        y + 12. + line as f32 * 8.,
                        [112. / 255., 80. / 255., 80. / 255.],
                    );
                }
            }
            let color = match (self.open(i), special) {
                (true, true) => [1., 1., 128. / 255.],
                (true, false) => [1.; 3],
                (false, true) => [128. / 255., 128. / 255., 64. / 255.],
                (false, false) => [128. / 255.; 3],
            };
            b.text(name, x, y, color);
        }
        let (x0, y0) = Self::corner(w, h);
        b.text_plain("Achievements", x0 + 15., y0 + 5., [64. / 255.; 3]);
    }
}

/// FontRenderer.func_27278_a: words to a line while the line with the next stays narrower.
fn wrapped(b: &Builder<'_>, text: &str, width: f32) -> Vec<String> {
    let words: Vec<&str> = text.split(' ').collect();
    let mut lines = Vec::new();
    let mut next = 0;
    while next < words.len() {
        let mut line = format!("{} ", words[next]);
        next += 1;
        while next < words.len() && b.width(&format!("{line}{}", words[next])) < width {
            line.push_str(words[next]);
            line.push(' ');
            next += 1;
        }
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// Cuts the triangles added since `from` (a vertex and an index count) down to `rect`.
fn clip(mesh: &mut Mesh, from: (usize, usize), rect: [f32; 4]) {
    let bounds = [
        (0, rect[0], true),
        (0, rect[0] + rect[2], false),
        (1, rect[1], true),
        (1, rect[1] + rect[3], false),
    ];
    let triangles = mesh.indices[from.1..].as_chunks::<3>().0.to_vec();
    mesh.indices.truncate(from.1);
    for triangle in triangles {
        let mut shape: Vec<Vertex> = triangle
            .iter()
            .map(|&i| mesh.vertices[i as usize])
            .collect();
        for (axis, bound, above) in bounds {
            let inside = |v: &Vertex| {
                if above {
                    v.position[axis] >= bound
                } else {
                    v.position[axis] <= bound
                }
            };
            let mut cut = Vec::with_capacity(shape.len() + 1);
            for (i, a) in shape.iter().enumerate() {
                let c = &shape[(i + 1) % shape.len()];
                if inside(a) {
                    cut.push(*a);
                }
                if inside(a) != inside(c) {
                    let t = (bound - a.position[axis]) / (c.position[axis] - a.position[axis]);
                    let mix = |x: f32, y: f32| x + (y - x) * t;
                    cut.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position: std::array::from_fn(|k| mix(a.position[k], c.position[k])),
                        uv: std::array::from_fn(|k| mix(a.uv[k], c.uv[k])),
                        tint: std::array::from_fn(|k| mix(a.tint[k], c.tint[k])),
                        shade: mix(a.shade, c.shade),
                        ..*a
                    });
                }
            }
            shape = cut;
        }
        if shape.len() >= 3 {
            let base = mesh.vertices.len() as u32;
            for i in 1..shape.len() as u32 - 1 {
                mesh.indices.extend([base, base + i, base + i + 1]);
            }
            mesh.vertices.extend(shape);
        }
    }
}

#[cfg(test)]
mod tests;
