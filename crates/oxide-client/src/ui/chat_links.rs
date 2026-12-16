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

/// Whether the word `line` ends with is carried on into `next`: wrapped on, with no space
/// either side of the break.
fn carried_on(line: &Line<'_>, next: &Line<'_>) -> bool {
    wrapped_on(line, next)
        && !line.plain.ends_with(char::is_whitespace)
        && !next.plain.starts_with(char::is_whitespace)
}

/// The links of each of `lines`, oldest first, as `links` finds them in one line. A Bukkit
/// server sends a long message as several chat lines and breaks it wherever a line is
/// full, in the middle of an address as anywhere else: such an address is put together
/// again here, and each of its pieces links to the whole of it.
pub fn wrapped_links(lines: &[Line<'_>]) -> Vec<Vec<(Range<usize>, String)>> {
    let mut out: Vec<_> = lines.iter().map(|line| links(line.plain)).collect();
    let mut first = 0;
    while first + 1 < lines.len() {
        // The word this line ends with, and the lines it runs on through.
        let start = lines[first].plain;
        let tail = start.rsplit(char::is_whitespace).next().unwrap_or("");
        let mut word = tail.to_owned();
        let mut pieces = vec![(first, start.len() - tail.len()..start.len())];
        let mut last = first;
        while last + 1 < lines.len() && carried_on(&lines[last], &lines[last + 1]) {
            last += 1;
            let line = lines[last].plain;
            let head = line.split(char::is_whitespace).next().unwrap_or("");
            word.push_str(head);
            pieces.push((last, 0..head.len()));
            // The word ended inside this line: it goes no further.
            if head.len() < line.len() {
                break;
            }
        }
        // One word, so one link at most.
        if pieces.len() > 1
            && let Some((range, url)) = links(&word).pop()
        {
            let mut at = 0;
            for (line, piece) in pieces {
                // What the piece seemed to link to by itself was the address cut short.
                out[line].retain(|(link, _)| link.end <= piece.start || link.start >= piece.end);
                let lo = range.start.max(at);
                let hi = range.end.min(at + piece.len());
                if lo < hi {
                    out[line].push((piece.start + lo - at..piece.start + hi - at, url.clone()));
                }
                at += piece.len();
            }
        }
        first = last.max(first + 1);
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
