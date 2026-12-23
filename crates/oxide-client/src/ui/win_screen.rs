//! Release 1.0's end of the game (GuiWinGame), which goes by when the player leaves the End by
//! the dragon's portal: the poem and the credits, rolling up the screen.
//!
//! The words are Mojang's and are not in Oxide: they are read out of the player's own Release
//! 1.0 jar. With no jar there is nothing to show, and the player goes straight home.

use crate::{biome::JavaRandom, hud::Builder, mesh::Mesh};

/// The width the text is set in, and the height of a line of it.
const WIDE: f32 = 274.;
const LINE: f32 = 12.;
/// GuiWinGame.field_41043_e: GUI pixels a tick.
const SPEED: f32 = 0.5;

/// One paragraph as it is written, and the lines it is set in.
struct Paragraph {
    lines: Vec<String>,
    centred: bool,
}

pub struct WinScreen {
    text: Vec<Paragraph>,
    /// updateCounter, with the partial tick.
    ticks: f32,
    /// When it was last moved on.
    pub last: web_time::Instant,
}

/// `line` with the scrambled word §f§k§a§b of the poem made of eight to three X, as GuiWinGame
/// does, and the player's name put in.
fn worded(line: &str, player: &str, random: &mut JavaRandom) -> String {
    let mut line = line.replace("PLAYERNAME", player).replace('\t', "    ");
    while let Some(at) = line.find(SCRAMBLED) {
        let x = "X".repeat(random.int(4) + 3);
        line.replace_range(at..at + SCRAMBLED.len(), &format!("§f§k{x}"));
    }
    line
}
const SCRAMBLED: &str = "§f§k§a§b";

/// FontRenderer's word wrap: lines no wider than `WIDE`, each going on in the colour the last
/// one ended in.
fn wrap(text: &str, b: &Builder<'_>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut style = String::new();
    for word in text.split(' ') {
        let joined = if line.is_empty() {
            format!("{style}{word}")
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && b.width(&joined) > WIDE {
            lines.push(std::mem::take(&mut line));
            line = format!("{style}{word}");
        } else {
            line = joined;
        }
        let mut chars = word.chars();
        while let Some(c) = chars.next() {
            if c == '§'
                && let Some(code) = chars.next()
            {
                if code.is_ascii_hexdigit() {
                    style.clear();
                }
                style.extend(['§', code]);
            }
        }
    }
    lines.push(line);
    lines
}

/// The §k of a line, which is every letter after it till the next colour, as other letters.
fn scramble(line: &str, random: &mut JavaRandom) -> String {
    let mut out = String::new();
    let mut hidden = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            match chars.next() {
                Some('k') => hidden = true,
                Some(code) => {
                    hidden = false;
                    out.extend(['§', code]);
                }
                None => {}
            }
        } else if hidden && c != ' ' {
            out.push(char::from(b'A' + random.int(26) as u8));
        } else {
            out.push(c);
        }
    }
    out
}

impl WinScreen {
    /// The text of the player's jar, or `None` without one.
    pub fn from_jar(player: &str, glyph_widths: &[u8; 256]) -> Option<Self> {
        let read = crate::assets::late_textures::text;
        let (poem, credits) = (read("title/win.txt")?, read("title/credits.txt")?);
        Some(Self::of(&poem, &credits, player, glyph_widths))
    }

    fn of(poem: &str, credits: &str, player: &str, glyph_widths: &[u8; 256]) -> Self {
        let b = Builder {
            mesh: Mesh::default(),
            scale: 1.,
            glyph_widths,
        };
        let mut random = JavaRandom::new(8_124_371);
        let mut text = Vec::new();
        let mut add = |line: &str| {
            let (line, centred) = match line.strip_prefix("[C]") {
                Some(line) => (line, true),
                None => (line, false),
            };
            text.push(Paragraph {
                lines: if centred {
                    vec![line.to_owned()]
                } else {
                    wrap(line, &b)
                },
                centred,
            });
        };
        for part in [poem, credits] {
            for line in part.lines() {
                let line = worded(line, player, &mut random);
                // An empty line is as high as two.
                if line.is_empty() {
                    add("");
                }
                add(&line);
            }
            if std::ptr::eq(part, poem) {
                (0..16).for_each(|_| add(""));
            }
        }
        Self {
            text,
            ticks: 0.,
            last: web_time::Instant::now(),
        }
    }

    fn length(&self) -> f32 {
        self.text.iter().map(|p| p.lines.len() as f32 * LINE).sum()
    }

    /// GuiWinGame.updateScreen, for a screen `height` GUI pixels high: whether it is over.
    pub fn advance(&mut self, seconds: f32, height: f32) -> bool {
        self.ticks += seconds * 20.;
        self.ticks > (self.length() + height * 2. + 24.) / SPEED
    }

    /// GuiWinGame.drawScreen: the dirt behind it going up at half the pace, which comes out of
    /// the dark and goes back into it, the title, and the text.
    pub fn build(&self, size: (u32, u32), glyph_widths: &[u8; 256]) -> Mesh {
        let (scale, (w, h)) = crate::hud::gui_size(size);
        let mut b = Builder {
            mesh: Mesh::default(),
            scale,
            glyph_widths,
        };
        let end = (self.length() + h * 2. + 24.) / SPEED;
        let light = (self.ticks * 0.02).min((end - 20. - self.ticks) * 0.005);
        let light = light.clamp(0., 1.).powi(2) * 96. / 255.;
        let up = (self.ticks * 0.5 * SPEED) % 64.;
        b.solid([0., 0., w, h], [0.; 3]);
        let mut y = -up;
        while y < h {
            let mut x = 0.;
            while x < w {
                // gui/background.png, the fifth of the UI's sheets.
                let uv = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]];
                b.quad([x, y, 64., 64.], uv, 24., 0, [light; 3]);
                x += 64.;
            }
            y += 64.;
        }
        let left = (w / 2.).floor() - (WIDE / 2.).floor();
        let mut y = h + 50. - self.ticks * SPEED;
        if y + 44. > 0. {
            b.sprite([left, y, 155., 44.], [0., 0., 155., 44.], 25.);
            b.sprite([left + 155., y, 155., 44.], [0., 45., 155., 44.], 25.);
        }
        y += 200.;
        // The last line stops in the middle of the screen.
        let length = self.length();
        let last = self.text.last().map_or(0., |p| p.lines.len() as f32 * LINE);
        y = y.max((h / 2. - last / 2.) - (length - last));
        let beat = (self.ticks / 4.) as i64;
        for (i, paragraph) in self.text.iter().enumerate() {
            for line in &paragraph.lines {
                if y + LINE + 8. > 0. && y < h {
                    let seed = (i as i64).wrapping_mul(4_238_972_211).wrapping_add(beat);
                    let line = scramble(line, &mut JavaRandom::new(seed));
                    let x = if paragraph.centred {
                        left + ((WIDE - b.width(&line)) / 2.).floor()
                    } else {
                        left
                    };
                    b.text(&line, x, y, [1.; 3]);
                }
                y += LINE;
            }
        }
        // misc/vignette.png over it all.
        b.sprite([0., 0., w, h], [0., 0., 256., 256.], 49.);
        b.mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_win_screen_sets_its_text_and_rolls_it_by() {
        let widths = [6; 256];
        // Words of this test's own: the game's are in the player's jar and nowhere else.
        let long = "§2wide ".repeat(30);
        let poem = format!("[C]middle\n\nhello PLAYERNAME §f§k§a§b.\n{}", long.trim_end());
        let mut screen = WinScreen::of(&poem, "thanks\tall", "Someone", &widths);
        let lines: Vec<&String> = screen.text.iter().flat_map(|p| &p.lines).collect();
        assert_eq!(lines[0], "middle");
        assert!(screen.text[0].centred && !screen.text[1].centred);
        assert_eq!((lines[1].as_str(), lines[2].as_str()), ("", ""));
        assert!(lines[3].starts_with("hello Someone §f§kXXX"), "{}", lines[3]);
        assert!(!lines[3].contains("§a§b"));
        // Thirty words of five letters: nine to a line.
        assert_eq!(screen.text[4].lines.len(), 4);
        assert!(screen.text[4].lines[1].starts_with("§2"));
        assert_eq!(lines.last().unwrap().as_str(), "thanks    all");

        let hidden = scramble("a §f§kXX b§2c", &mut JavaRandom::new(1));
        assert!(hidden.starts_with("a §f") && hidden.ends_with("§2c"), "{hidden}");
        assert_eq!(hidden.chars().count(), "a §fXX b§2c".chars().count());

        // It is empty at first, shows its text on the way, and ends.
        let count = |screen: &WinScreen| screen.build((854, 480), &widths).vertices.len();
        let first = count(&screen);
        assert!(!screen.advance(30., 240.));
        assert!(count(&screen) > first);
        let mut seconds = 30.;
        while !screen.advance(1., 240.) {
            seconds += 1.;
            assert!(seconds < 200.);
        }
        let length = screen.length();
        assert!((seconds * 20. - (length + 504.) / 0.5).abs() < 60., "{seconds}");
    }
}
