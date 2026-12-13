//! The mods' log: what scripts printed and what went wrong in them, kept for `/mods log`
//! and written to the terminal as it arrives.

use std::collections::VecDeque;

use super::mod_events::Level;

const LINES: usize = 500;
/// A line is cut to this many bytes, so one mod cannot fill the log with a single call.
const LINE_BYTES: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub level: Level,
    /// The mod's id, or `host` for the host's own lines.
    pub source: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Console {
    lines: VecDeque<Line>,
}

impl Console {
    pub fn push(&mut self, level: Level, source: &str, text: &str) {
        let mut text = text.to_owned();
        if text.len() > LINE_BYTES {
            let mut end = LINE_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("...");
        }
        match level {
            Level::Info => println!("[mod {source}] {text}"),
            Level::Warn => eprintln!("[mod {source}] warning: {text}"),
            Level::Error => eprintln!("[mod {source}] error: {text}"),
        }
        self.lines.push_back(Line {
            level,
            source: source.to_owned(),
            text,
        });
        while self.lines.len() > LINES {
            self.lines.pop_front();
        }
    }

    /// The last `count` lines, oldest first; only `source`'s when one is given.
    pub fn tail(&self, count: usize, source: Option<&str>) -> Vec<&Line> {
        let mut lines: Vec<_> = self
            .lines
            .iter()
            .rev()
            .filter(|line| source.is_none_or(|source| line.source == source))
            .take(count)
            .collect();
        lines.reverse();
        lines
    }
}
