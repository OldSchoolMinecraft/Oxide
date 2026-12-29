#[test]
fn links_reject_schemes_and_formatting() {
    let text = super::plain(
        "§aSee https://example.com/test, www.example.org. javascript:alert(1) file:///tmp/a",
    );
    let links = super::links(&text);
    assert_eq!(links.len(), 2);
    assert_eq!(&text[links[0].0.clone()], "https://example.com/test");
    assert_eq!(links[1].1, "https://www.example.org/");
    assert!(super::web_url("https://user:pass@example.com").is_none());
    assert!(super::web_url("https://example.com\n").is_none());
}

#[test]
fn link_colors_follow_codes_before_and_inside_the_link() {
    let (white, green, red) = ([1.; 3], [1. / 3., 1., 1. / 3.], [1., 1. / 3., 1. / 3.]);
    assert_eq!(super::colors("see a.io", 4..8), [(4..8, white)]);
    assert_eq!(super::colors("§asee a.io now", 4..8), [(4..8, green)]);
    assert_eq!(
        super::colors("§asee a§c.io§f now", 4..8),
        [(4..5, green), (5..8, red)]
    );
}

/// CraftBukkit's TextWrapper.wrapText as the server runs it on every chat line it sends,
/// its slips included: the lines one message reaches a client as.
pub(crate) fn bukkit_wrap(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let (mut color, mut width, mut length) = ('f', 0, 0);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' && chars.peek().is_some() {
            if length + 2 > 119 {
                out.push(String::new());
                length = 0;
                if !matches!(color, 'f' | 'F') {
                    out.last_mut().unwrap().extend(['§', color]);
                    length += 2;
                }
            }
            color = chars.next().unwrap();
            out.last_mut().unwrap().extend(['§', color]);
            length += 2;
            continue;
        }
        let wide = super::server_width(c);
        if length + 1 > 119 || width + wide >= 320 {
            out.push(String::new());
            length = 0;
            if !matches!(color, 'f' | 'F') {
                out.last_mut().unwrap().extend(['§', color]);
                length += 2;
            }
            width = wide;
        } else {
            width += wide;
        }
        out.last_mut().unwrap().push(c);
        length += 1;
    }
    out
}

/// The messages chat lines that came `gap` apart are drawn as.
fn joined(lines: &[String], gap: std::time::Duration) -> Vec<String> {
    let start = web_time::Instant::now();
    let arrived: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| (line.clone(), start + gap * i as u32))
        .collect();
    super::joined(&arrived)
        .into_iter()
        .map(|(message, _)| message)
        .collect()
}

#[test]
fn a_message_the_server_wrapped_is_whole_again() {
    let together = std::time::Duration::ZERO;
    let long = format!("https://example.com/{}", "abcdefghij/".repeat(12));
    for (message, count) in [
        (
            "<LeowFlow> the quick brown fox jumps over the lazy dog and goes home again".into(),
            2,
        ),
        // In colour, the server starts the next line with the colour again.
        (
            "§a<LeowFlow> §bthe quick brown fox jumps over the lazy dog and goes home again".into(),
            2,
        ),
        (format!("<LeowFlow> {long} end"), 3),
    ] {
        let lines = bukkit_wrap(&message);
        assert_eq!(lines.len(), count, "{lines:?}");
        let whole = joined(&lines, together);
        assert_eq!(whole.len(), 1, "{whole:?}");
        assert_eq!(super::plain(&whole[0]), super::plain(&message));
        // The mark is the client's: the line is as full, and the message as whole, with it.
        let mut marked = lines.clone();
        marked[0].insert_str(0, crate::chat_sender::MARK);
        let whole = joined(&marked, together);
        assert_eq!(whole.len(), 1, "{whole:?}");
        assert!(whole[0].starts_with(crate::chat_sender::MARK));
    }
    let whole = joined(&bukkit_wrap(&format!("<LeowFlow> {long} end")), together);
    let links = super::links(&super::plain(&whole[0]));
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].1, long);
}

#[test]
fn lines_of_their_own_are_not_joined() {
    let together = std::time::Duration::ZERO;
    let alone = |lines: &[&str], gap| {
        let lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        assert_eq!(joined(&lines, gap), lines);
    };
    // A short line ends where its message ends: the next is another message.
    alone(&["<A> see https://example.com/a", "<B>lol"], together);
    let wrapped =
        bukkit_wrap("<LeowFlow> the quick brown fox jumps over the lazy dog and goes home again");
    let full = wrapped[0].as_str();
    // A full line whose next came much later.
    alone(&[full, &wrapped[1]], std::time::Duration::from_secs(2));
    // One whose next starts in a colour the server would not have carried on.
    alone(&[full, "§eBob joined the game"], together);
    alone(&[&format!("§a{full}"), "Bob joined the game"], together);
    // One whose next is marked as from an Oxide player.
    let marked = format!("{}<Alice> hi", crate::chat_sender::MARK);
    alone(&[full, &marked], together);
    // A ruler as wide as the chat, over a list of the server's.
    alone(&[&"-".repeat(53), "Online: Alice, Bob"], together);
    // A nearly full line that only the mark would fill.
    let short = format!("{}<Alice> {}", crate::chat_sender::MARK, "n".repeat(44));
    alone(&[&short, "hi"], together);
}
