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

/// The links of chat lines that came `gap` apart, as (text linked, address) by line.
fn found(lines: &[String], gap: std::time::Duration) -> Vec<Vec<(String, String)>> {
    let start = web_time::Instant::now();
    let plains: Vec<String> = lines.iter().map(|line| super::plain(line)).collect();
    let arrived: Vec<_> = lines
        .iter()
        .zip(&plains)
        .enumerate()
        .map(|(i, (line, plain))| super::Line {
            plain,
            chars: line.chars().count(),
            at: start + gap * i as u32,
        })
        .collect();
    super::wrapped_links(&arrived)
        .into_iter()
        .zip(&plains)
        .map(|(links, plain)| {
            links
                .into_iter()
                .map(|(range, url)| (plain[range].to_owned(), url))
                .collect()
        })
        .collect()
}

#[test]
fn an_address_the_server_wrapped_links_whole_from_every_line() {
    let together = std::time::Duration::ZERO;
    let url = "https://example.com/gallery/album/2026/screenshots/oxide-client-far-lands.png";
    let lines = bukkit_wrap(&format!("<LeowFlow> look at this {url} haha"));
    assert_eq!(lines.len(), 2, "{lines:?}");
    let links = found(&lines, together);
    // Each line links what it holds of the address, to all of it.
    let (first, second) = (&links[0], &links[1]);
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_eq!(format!("{}{}", first[0].0, second[0].0), url);
    assert!(!first[0].0.is_empty() && !second[0].0.is_empty());
    assert_eq!((first[0].1.as_str(), second[0].1.as_str()), (url, url));

    // In colour, the server starts the next line with the colour again; and a full stop
    // after the address is no part of it.
    let lines = bukkit_wrap(&format!("§a<LeowFlow> §blook at this {url}."));
    assert!(lines[1].starts_with("§b"));
    let links = found(&lines, together);
    assert_eq!(format!("{}{}", links[0][0].0, links[1][0].0), url);
    assert_eq!(links[1][0].1, url);

    // Cut before it reads as an address at all, and one long enough for three lines.
    let pad = "x".repeat(50);
    let lines = bukkit_wrap(&format!("{pad} www.example.org/page"));
    assert!(lines[0].ends_with(" ww"), "{lines:?}");
    let links = found(&lines, together);
    assert_eq!(links[0][0].1, "https://www.example.org/page");
    assert_eq!(links[1][0].1, "https://www.example.org/page");
    let long = format!("https://example.com/{}", "abcdefghij/".repeat(12));
    let lines = bukkit_wrap(&format!("<LeowFlow> {long} end"));
    assert_eq!(lines.len(), 3, "{lines:?}");
    let links = found(&lines, together);
    assert!(
        links
            .iter()
            .all(|line| line.len() == 1 && line[0].1 == long)
    );
    assert_eq!(
        links
            .iter()
            .map(|line| line[0].0.as_str())
            .collect::<String>(),
        long
    );
}

#[test]
fn lines_of_their_own_are_not_joined() {
    let together = std::time::Duration::ZERO;
    let alone = |lines: &[&str], gap| {
        let lines: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        found(&lines, gap)
    };
    // A short line ends where its message ends: the next is another message.
    let links = alone(&["<A> see https://example.com/a", "<B>lol"], together);
    assert_eq!(links[0][0].1, "https://example.com/a");
    assert!(links[1].is_empty());
    // A full line whose next came much later, or starts after a space, is whole too.
    let url = "https://example.com/gallery/album/2026/screenshots/oxide-client-far-lands.png";
    let wrapped = bukkit_wrap(&format!("<LeowFlow> look at this {url}"));
    let cut = super::plain(&wrapped[0]);
    let cut = cut.rsplit(' ').next().unwrap();
    let late = found(&wrapped, std::time::Duration::from_secs(2));
    assert_eq!(late[0][0].0, cut);
    assert_ne!(late[0][0].1, url);
    assert!(late[1].is_empty());
    let spaced = alone(&[&wrapped[0], " and more"], together);
    assert_ne!(spaced[0][0].1, url);
    // Words that are no address stay as they were, wrapped or not.
    let prose = bukkit_wrap(&"the quick brown fox jumps over the lazy dog ".repeat(3));
    assert!(prose.len() > 1);
    assert!(found(&prose, together).iter().all(Vec::is_empty));
}
