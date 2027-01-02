use super::*;

fn round(message: Message) {
    let mut bytes = Vec::new();
    message.write(&mut bytes).unwrap();
    assert_eq!(Message::read(&mut bytes.as_slice()).unwrap(), message);
    // Cut short anywhere, it is an error and nothing else.
    for end in 0..bytes.len() {
        assert!(Message::read(&mut &bytes[..end]).is_err());
    }
}

fn offered(id: &str) -> Offer {
    Offer {
        id: id.into(),
        name: "Gears".into(),
        version: "1.2.0".into(),
        api: (0, 11),
        size: 1234,
        hash: packs::Hash::of(id.as_bytes()),
    }
}

fn read_json(json: serde_json::Value) -> Result<Message> {
    let bytes = serde_json::to_vec(&json).unwrap();
    let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
    frame.extend(bytes);
    Message::read(&mut frame.as_slice())
}

#[test]
fn messages_read_back() {
    round(Message::Hello {
        protocol: PROTOCOL,
        version: "1.2.1".into(),
        api: (0, 11),
        name: "Steve".into(),
    });
    round(Message::Welcome {
        world: "New World".into(),
        mods: vec![offered("gears"), offered("gears.more")],
    });
    round(Message::Refused("Somebody called Steve is here.".into()));
    round(Message::Ready);
}

/// A hello of a version to come still says which it is, so that it can be answered.
#[test]
fn a_later_versions_hello_is_understood() {
    let later = read_json(json!({ "type": "hello", "protocol": 9, "who": [1, 2] })).unwrap();
    assert!(matches!(later, Message::Hello { protocol: 9, .. }));
    assert!(read_json(json!({ "type": "dance" })).is_err());
}

#[test]
fn a_hostile_host_is_refused() {
    // Says a length it does not send, and one too long to take.
    assert!(Message::read(&mut [0xff_u8; 4].as_slice()).is_err());
    assert!(Message::read(&mut [0, 0, 1, 0, b'{'].as_slice()).is_err());
    let good = Message::Welcome {
        world: "W".into(),
        mods: vec![offered("gears")],
    }
    .to_json();
    assert!(read_json(good.clone()).is_ok());
    let with = |key: &str, value: Value| {
        let mut json = good.clone();
        json["mods"][0][key] = value;
        read_json(json)
    };
    assert!(with("id", json!("../../up")).is_err());
    assert!(with("sha256", json!("../../up")).is_err());
    assert!(with("sha256", json!("é".repeat(32))).is_err());
    assert!(with("size", json!(0)).is_err());
    assert!(with("size", json!(u64::MAX)).is_err());
    assert!(with("api", json!([0])).is_err());
    assert!(with("name", json!("x".repeat(10_000))).is_err());
    let twice = Message::Welcome {
        world: "W".into(),
        mods: vec![offered("gears"), offered("gears")],
    };
    assert!(read_json(twice.to_json()).is_err());
    let many = Message::Welcome {
        world: "W".into(),
        mods: (0..65).map(|n| offered(&format!("m{n}"))).collect(),
    };
    assert!(read_json(many.to_json()).is_err());
    // What is shown of its texts cannot break the screen.
    let Ok(Message::Refused(reason)) =
        read_json(json!({ "type": "refused", "reason": "§cno\n\u{7}way" }))
    else {
        panic!()
    };
    assert_eq!(reason, "cnoway");
}

#[test]
fn names_a_player_may_have() {
    for good in ["Steve", "a", "A_1", "sixteen_letters_"] {
        assert!(valid_name(good), "{good}");
    }
    for bad in ["", "seventeen_letters", "a b", "é", "a§c", "a/b"] {
        assert!(!valid_name(bad), "{bad}");
    }
}
