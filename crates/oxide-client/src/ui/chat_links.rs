use std::ops::Range;
use web_time::{Duration, Instant};

pub fn plain(text: &str) -> String {
    let mut chars = text.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}
/// The colours `line` draws the visible bytes in `range` with, as runs: a link
/// keeps the colour of its text, and changes where a colour code splits it.
pub fn colors(line: &str, range: Range<usize>) -> Vec<(Range<usize>, [f32; 3])> {
    let mut runs: Vec<(Range<usize>, [f32; 3])> = Vec::new();
    let mut color = [1.; 3];
    let mut at = 0;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            if let Some(code) = chars.next() {
                color = crate::hud::formatting_color(code.to_digit(16).unwrap_or(15) as u8, false);
            }
            continue;
        }
        let next = at + c.len_utf8();
        if at >= range.start && next <= range.end {
            match runs.last_mut() {
                Some((run, last)) if *last == color => run.end = next,
                _ => runs.push((at..next, color)),
            }
        }
        at = next;
    }
    runs
}
pub fn links(text: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let token = word
            .trim_end()
            .trim_end_matches(['.', ',', '!', '?', ')', ']', '}', ';', ':']);
        let token = token.trim_start_matches(['(', '[', '{', '<']);
        let start = at + word.find(token).unwrap_or(0);
        let candidate = if token.starts_with("www.") {
            format!("https://{token}")
        } else {
            token.to_owned()
        };
        if let Some(url) = web_url(&candidate) {
            out.push((start..start + token.len(), url));
        }
        at += word.len();
    }
    out
}
/// A chat line as the server sent it.
pub struct Line<'a> {
    /// Its text without the colour codes (`plain`).
    pub plain: &'a str,
    /// How many characters it has with them.
    pub chars: usize,
    /// When it came.
    pub at: Instant,
}

/// The lines of one wrapped message come in one tick of the server; this allows for a
/// slow connection between them.
const WRAP_WINDOW: Duration = Duration::from_millis(500);
/// CraftBukkit's TextWrapper: CHAT_WINDOW_WIDTH and CHAT_STRING_LENGTH.
const WRAP_WIDTH: u32 = 320;
const WRAP_CHARS: usize = 119;

/// The width TextWrapper counts for a character: Beta's default font's, whichever font
/// this client draws in. A character the font has past ASCII is taken as six wide.
fn server_width(c: char) -> u32 {
    match c {
        '!' | ',' | '.' | ':' | ';' | 'i' | '|' => 2,
        '\'' | '`' | 'l' => 3,
        ' ' | 'I' | '[' | ']' | 't' => 4,
        '"' | '(' | ')' | '*' | '<' | '>' | 'f' | 'k' | '{' | '}' => 5,
        '@' | '~' => 7,
        _ => 6,
    }
}

/// Whether `next` is `line` carried on by the server's wrapping: the two came together
/// and `line` had no room for the character `next` starts with (or for a colour code
/// before it). The server breaks only where a line is full, so two messages of their own
/// are not taken for one. Put end to end, the two are the message as it was sent.
pub fn wrapped_on(line: &Line<'_>, next: &Line<'_>) -> bool {
    let Some(first) = next.plain.chars().next() else {
        return false;
    };
    let full = line.chars + 2 > WRAP_CHARS
        || line.plain.chars().map(server_width).sum::<u32>() + server_width(first) >= WRAP_WIDTH;
    full && !line.plain.is_empty() && next.at.saturating_duration_since(line.at) <= WRAP_WINDOW
}

/// The colour code a line leaves on: its last, or white's.
fn last_color(line: &str) -> char {
    let mut color = 'f';
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            color = chars.next().unwrap_or(color);
        }
    }
    color
}

/// Whether `next` is drawn as the rest of `line`, both as the server sent them (`wrapped_on`
/// has found them to fit). TextWrapper starts a line it carries on with the colour the one
/// before left on, unless that is white, so a line that starts otherwise is a message of its
/// own. So is what follows a ruler, a row of dashes made to fill the line.
fn drawn_on(line: &str, plain: &str, next: &str) -> bool {
    let color = last_color(line);
    let colored = if matches!(color, 'f' | 'F') {
        // A line full of characters rather than width can break before a colour code.
        !next.starts_with('§') || line.chars().count() + 2 > WRAP_CHARS
    } else {
        next.strip_prefix('§')
            .is_some_and(|rest| rest.starts_with(color))
    };
    let mut end = plain.trim_end().chars().rev();
    let ruler = end.next().is_some_and(|c| {
        !c.is_alphanumeric() && end.by_ref().take(3).filter(|&e| e == c).count() == 3
    });
    colored && !ruler
}

/// The messages `lines` are, oldest first, each with when its last line came. A Bukkit server
/// cuts a long message into lines for a chat of Beta's width, in the middle of a word or an
/// address as anywhere else; they are put together again here for this chat's own width. The
/// Oxide mark a line may start with (`chat_sender::MARK`) was never the server's: it takes no
/// room in the line, and only a message's first line has one.
pub fn joined<'a>(
    lines: impl IntoIterator<Item = &'a (String, Instant)>,
) -> Vec<(String, Instant)> {
    use crate::chat_sender::MARK;
    let mut out: Vec<(String, Instant)> = Vec::new();
    let mut before: Option<(&str, String, Instant)> = None;
    for (line, at) in lines {
        let sent = line.strip_prefix(MARK).unwrap_or(line);
        let visible = plain(sent);
        let carries_on = sent.len() == line.len()
            && before.as_ref().is_some_and(|(last, last_plain, last_at)| {
                wrapped_on(
                    &Line {
                        plain: last_plain,
                        chars: last.chars().count(),
                        at: *last_at,
                    },
                    &Line {
                        plain: &visible,
                        chars: sent.chars().count(),
                        at: *at,
                    },
                ) && drawn_on(last, last_plain, sent)
            });
        match out.last_mut() {
            Some((message, time)) if carries_on => {
                message.push_str(line);
                *time = *at;
            }
            _ => out.push((line.clone(), *at)),
        }
        before = Some((sent, visible, *at));
    }
    out
}
pub fn web_url(text: &str) -> Option<String> {
    if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}
pub fn open(text: &str) -> anyhow::Result<()> {
    let url = web_url(text).ok_or_else(|| anyhow::anyhow!("Unsupported website address"))?;
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url).spawn()?;
    Ok(())
}
#[cfg(test)]
pub(crate) mod tests;
