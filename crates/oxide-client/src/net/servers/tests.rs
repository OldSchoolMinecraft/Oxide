use super::*;
#[test]
fn the_legacy_tracker_adds_no_servers() {
    let directory = crate::server_directory::parse_api(
        r#"{"error":false,"servers":[
            {"serverIP":"os-mc.net","serverPort":25565,"onlinePlayers":12},
            {"serverIP":"alphaplace.net","serverPort":25565,"onlinePlayers":8},
            {"serverIP":"saved.net","numericalIP":"127.0.0.2","serverPort":25565},
            {"serverIP":"unrequested.net","serverPort":25565,"onlinePlayers":100}
        ]}"#,
    )
    .unwrap();
    let mut browser = Browser::default();
    browser.saved = vec![Server::new("Saved", "127.0.0.2")];
    let (tx, rx) = mpsc::channel();
    browser.receiver = Some(rx);
    tx.send(metadata(
        Some(&directory),
        &[],
        &browser.featured,
        &browser.saved,
    ))
    .unwrap();
    assert!(browser.poll());
    assert_eq!(browser.len(), 3);
    assert_eq!(
        browser
            .entries()
            .map(|s| s.address.as_str())
            .collect::<Vec<_>>(),
        vec!["os-mc.net", "alphaplace.net", "127.0.0.2"]
    );
    assert!(
        browser
            .statuses
            .iter()
            .all(|s| matches!(s, Status::Profile(_)))
    );
}
fn online() -> Vec<crate::hydra_list::Listed> {
    crate::hydra_list::parse(
        r#"{"success":true,"servers":[
            {"name":"Old School","address":"oldschoolminecraft.net:25565","online":9,"max":100},
            {"name":"Mine too","address":"saved.net:25566","online":2,"max":10},
            {"name":"\u00a7New\nserver","address":"new.net:25565","description":"Hello",
             "version":"b1.7.3","online":3,"max":20},
            {"name":"","address":"[2001:db8::7]:25566","online":0,"max":5},
            {"name":"Again","address":"new.net:25565","online":3,"max":20},
            {"name":"No port","address":"bad.net"},
            {"name":"A page","address":"http://bad.net:80"},
            {"name":"No address"}
        ]}"#,
    )
    .unwrap()
}
#[test]
fn hydra_servers_are_listed_after_saved_ones_and_once() {
    let directory = crate::server_directory::parse_api(
        r#"{"error":false,"servers":[
            {"serverIP":"os-mc.net","serverPort":25565,"onlinePlayers":12},
            {"serverIP":"new.net","serverPort":25565,"onlinePlayers":1,
             "players":[{"username":"Alice"}]}
        ]}"#,
    )
    .unwrap();
    let mut browser = Browser::default();
    browser.saved = vec![Server::new("Saved", "Saved.net:25566")];
    let reply = metadata(
        Some(&directory),
        &online(),
        &browser.featured,
        &browser.saved,
    );
    let (tx, rx) = mpsc::channel();
    browser.receiver = Some(rx);
    tx.send(reply).unwrap();
    assert!(browser.poll());
    let rows: Vec<_> = browser
        .entries()
        .map(|s| (s.name.as_str(), s.address.as_str()))
        .collect();
    assert_eq!(
        rows[2..],
        [
            ("Saved", "Saved.net:25566"),
            ("Newserver", "new.net"),
            ("[2001:db8::7]:25566", "[2001:db8::7]:25566"),
        ]
    );
    assert_eq!(browser.statuses.len(), browser.len());
    // They are ordinary rows: no star, and not the player's to edit.
    for i in 3..5 {
        assert!(browser.is_listed(i) && !browser.is_featured(i));
        assert_eq!(browser.saved_index(i), None);
    }
    assert!(!browser.is_listed(2) && !browser.is_listed(5));

    let profile = |i: usize| match &browser.statuses[i] {
        Status::Profile(profile) => profile.clone(),
        other => panic!("{i}: {other:?}"),
    };
    // The tracker knows this one, so its answer stands.
    assert_eq!((profile(0).online, profile(0).hydra), (12, false));
    // A saved server the tracker does not know is known to be online all the same.
    assert_eq!((profile(2).online, profile(2).hydra), (2, true));
    // A listed one speaks for itself, and the tracker adds who is on.
    let new = profile(3);
    assert_eq!((new.online, new.max, new.hydra), (3, 20, true));
    assert_eq!(
        (new.version.as_str(), new.description.as_str()),
        ("b1.7.3", "Hello")
    );
    assert_eq!(new.players, ["Alice"]);
}
#[test]
fn each_list_does_without_the_other() {
    let featured = featured();
    let reply = metadata(None, &online(), &featured, &[]);
    assert_eq!(reply.listed.len(), 3);
    assert!(matches!(reply.statuses[1], Status::Unavailable));
    assert!(matches!(&reply.statuses[4], Status::Profile(p) if p.hydra));
    let reply = metadata(None, &[], &featured, &[]);
    assert!(reply.listed.is_empty() && reply.statuses.len() == 2);
    assert!(crate::hydra_list::parse("<html>").is_err());
    assert!(crate::hydra_list::parse(r#"{"success":false}"#).is_err());
}
#[test]
fn featured_server_address_is_preserved() {
    let featured = featured();
    assert_eq!(featured[0].address, "os-mc.net");
    assert_eq!(featured[1].address, "alphaplace.net");
    assert_eq!(
        featured.iter().map(|s| s.version).collect::<Vec<_>>(),
        [None, Some(crate::protocol::Version::Beta11)]
    );
}
#[test]
fn endpoints() {
    assert_eq!(address(" os-mc.net ").unwrap(), "os-mc.net:25565");
    assert_eq!(address("localhost:25566").unwrap(), "localhost:25566");
    assert_eq!(address("::1").unwrap(), "[::1]:25565");
    assert_eq!(address("[::1]:25566").unwrap(), "[::1]:25566");
    for bad in [
        "",
        "host:0",
        "host:65536",
        "http://host",
        "host name",
        "[bad]",
    ] {
        assert!(address(bad).is_err(), "{bad}");
    }
}
#[test]
fn persistence_and_corruption() {
    let dir = std::env::temp_dir().join(format!("oxide-servers-{}", std::process::id()));
    let path = dir.join("servers.json");
    assert!(load(&path).unwrap().is_empty());
    let mut rows = vec![Server::new("Test", "localhost:25566")];
    save(&path, &rows).unwrap();
    assert_eq!(load(&path).unwrap(), rows);
    rows[0].name = "Edited".into();
    rows[0].version = Some(crate::protocol::Version::Beta11);
    save(&path, &rows).unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains(r#""version": "b1.1_02""#)
    );
    assert_eq!(load(&path).unwrap(), rows);
    save(&path, &[]).unwrap();
    assert!(load(&path).unwrap().is_empty());
    fs::write(
        &path,
        br#"[{"name":"Legacy entry","address":"localhost","ping":true}]"#,
    )
    .unwrap();
    let migrated = load(&path).unwrap();
    save(&path, &migrated).unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("ping"));
    fs::write(&path, b"broken").unwrap();
    assert!(load(&path).is_err());
    fs::remove_dir_all(dir).unwrap();
}
