use super::*;
use crate::hydra_flags::FLAG_OXIDE;

fn player(name: &str, display_name: &str, oxide: bool) -> ListedPlayer {
    ListedPlayer {
        name: name.into(),
        display_name: display_name.into(),
        flags: if oxide { FLAG_OXIDE } else { 0 },
        ping: None,
    }
}

fn players() -> Vec<ListedPlayer> {
    vec![
        player("Alice", "", true),
        player("Bob", "", false),
        player("Carol", "\u{a7}6~Caz", true),
    ]
}

/// An Oxide player's line starts with the mark and a space, before the rank and the name,
/// whatever the server's chat format is; its colour codes stay where they were.
#[test]
fn an_oxide_players_line_is_marked_before_their_name() {
    let players = players();
    let marked = |line: &str| mark_oxide_sender(line, &players);
    assert_eq!(marked("<Alice> hi"), "\u{e000} <Alice> hi");
    assert_eq!(marked("<alice> hi"), "\u{e000} <alice> hi", "in any case");
    assert_eq!(
        marked("\u{a7}7[Admin] \u{a7}cAlice\u{a7}f: hello"),
        "\u{e000} \u{a7}7[Admin] \u{a7}cAlice\u{a7}f: hello"
    );
    // By the name chat shows for them, a nickname without its colours.
    assert_eq!(marked("<~Caz> yo"), "\u{e000} <~Caz> yo");
    assert_eq!(marked("[12:30] <Alice> hi"), "\u{e000} [12:30] <Alice> hi");
}

/// Only the sender, and only one on Oxide: not another player's line, not a name in the
/// message proper or inside a longer word, and not a notice from the server.
#[test]
fn only_the_sender_of_a_line_is_marked() {
    let players = players();
    let unmarked = |line: &str| {
        assert_eq!(mark_oxide_sender(line, &players), line, "{line}");
    };
    unmarked("<Bob> hi");
    // Bob saying Alice's name, or putting it where a sender's would be.
    unmarked("<Bob> Alice: you there?");
    unmarked("<Bob> <Alice> hi");
    // A rank that names someone else: the sender is the name nearest the message.
    unmarked("[Alice's crew] Bob: hi");
    unmarked("<Alicea> hi");
    unmarked("Alice joined the game.");
    unmarked("Alice has 3 homes");
    unmarked("");
    // Further in than any sender's name.
    unmarked(&format!("{} Alice: hi", "x".repeat(70)));
    assert_eq!(
        sender("[Alice's crew] Bob: hi", &players).map(|(_, p)| p.name.as_str()),
        Some("Bob")
    );
}

/// The server cannot mark a line itself: a mark it sends is taken out.
#[test]
fn a_mark_from_the_server_is_taken_out() {
    let players = players();
    assert_eq!(
        mark_oxide_sender("\u{e000} <Bob> hi", &players),
        " <Bob> hi"
    );
    assert_eq!(
        mark_oxide_sender("<Alice\u{e000}> hi", &players),
        "\u{e000} <Alice> hi"
    );
}
