//! Who a chat line is from, as far as the line itself says: a Beta server sends chat as plain
//! text, so the sender is found by their name in it. A player on the Oxide client has the Oxide
//! mark ([`OXIDE_MARK`], an omega) at the start of their lines, before any rank the server puts
//! before their name, as it is before their head in the tab list.

use crate::{chat_links::plain, hud::OXIDE_MARK, hydra_flags::ListedPlayer};

/// The most letters before the message proper that can name its sender: a rank or two and a
/// name. A line whose first `> ` or `: ` comes later says no sender.
const MAX_HEAD: usize = 64;

/// What a marked line starts with: the mark and a space.
pub const MARK: &str = "\u{e000} ";

/// `message` with the Oxide mark and a space at its start, before the sender's rank and name,
/// when the sender is one of `players` who is on the Oxide client; otherwise as it came. A mark
/// the server put in a line is taken out first, so the only mark in a line is this one.
pub fn mark_oxide_sender(message: &str, players: &[ListedPlayer]) -> String {
    let message: String = message.chars().filter(|&c| c != OXIDE_MARK).collect();
    match sender(&message, players) {
        Some((_, player)) if player.oxide() => format!("{MARK}{message}"),
        _ => message,
    }
}

/// Where in `message` (a byte offset) the name of the player it is from starts, and who of
/// `players` they are. The message proper follows the line's first `> ` or `: `, as in
/// `<Name> hi`, `[Rank] Name: hi` and `[Rank] <~Nick> hi`; the sender is the player named last
/// before it, by their name or the name chat shows for them, as a whole word and in any case. A
/// line with neither, such as a server's notice, is from nobody.
pub fn sender<'a>(message: &str, players: &'a [ListedPlayer]) -> Option<(usize, &'a ListedPlayer)> {
    // The letters as they are drawn, each with where it is in `message`: no colour codes.
    let mut visible = Vec::new();
    let mut chars = message.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '\u{a7}' {
            chars.next();
        } else {
            visible.push((at, c));
        }
    }
    let end = visible
        .windows(2)
        .position(|pair| matches!((pair[0].1, pair[1].1), ('>' | ':', ' ')))?;
    if end > MAX_HEAD {
        return None;
    }
    let head: Vec<char> = visible[..end].iter().map(|&(_, c)| c).collect();
    // The match that ends last, the longer one where two end together: (end, length, player).
    let mut best: Option<(usize, usize, &ListedPlayer)> = None;
    for player in players {
        for name in [player.name.clone(), plain(&player.display_name)] {
            let name: Vec<char> = name.chars().collect();
            if name.is_empty() || name.len() > head.len() {
                continue;
            }
            let found = (0..=head.len() - name.len()).rev().find(|&start| {
                let after = start + name.len();
                head[start..after]
                    .iter()
                    .zip(&name)
                    .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
                    && (start == 0 || !in_name(head[start - 1]))
                    && head.get(after).is_none_or(|&c| !in_name(c))
            });
            if let Some(start) = found {
                let candidate = (start + name.len(), name.len(), player);
                if best.is_none_or(|(end, length, _)| (candidate.0, candidate.1) > (end, length)) {
                    best = Some(candidate);
                }
            }
        }
    }
    best.map(|(end, length, player)| (visible[end - length].0, player))
}

/// A letter that can be part of a name, so that a name inside a longer word is not that name.
fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests;
