use super::*;
use crate::hydra::channel::{ClientStatus, client_status, voice_state};

/// A guest whose game says something new of itself ten thousand times a second knocks nobody
/// off the hub, and the others are told only how it ended up.
#[test]
fn a_flood_of_changes_is_told_a_few_times_a_second() {
    let hub = Hub::new();
    let (mine, theirs) = Stream::pair();
    hub.join(1, "Ann", mine, None).unwrap();
    let (mine, quiet) = Stream::pair();
    hub.join(2, "Bob", mine, None).unwrap();
    let mut loud = theirs.clone();
    for n in 0..10_000 {
        let status = ClientStatus {
            classic_walk: n % 2 == 0,
            pet: 0,
            pet_young: false,
            pet_name: "",
        };
        loud.write_all(&client_status("oxide", "1", status).unwrap())
            .unwrap();
        loud.write_all(&voice_state(n % 2 == 0)).unwrap();
    }
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        hub.update([(1, DVec3::ZERO), (2, DVec3::ZERO)].into_iter());
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(lock(&hub.members).all.len(), 2);
    drop(hub);
    let mut read = BufReader::new(quiet);
    let mut told = 0;
    while let Ok(Some(frame)) = channel::read_frame(&mut read, channel::MAX_FRAME) {
        told += usize::from(frame.kind == channel::PLAYER_STATUS);
    }
    assert!((1..=12).contains(&told), "{told}");
}

/// A pet's place comes in the same moment as the pet, and is not lost on the others.
#[test]
fn a_new_pet_is_told_before_where_it_is() {
    let hub = Hub::new();
    let (mine, mut ann) = Stream::pair();
    hub.join(1, "Ann", mine, None).unwrap();
    let (mine, bob) = Stream::pair();
    hub.join(2, "Bob", mine, None).unwrap();
    let status = ClientStatus {
        classic_walk: false,
        pet: 1,
        pet_young: false,
        pet_name: "Mia",
    };
    let told = says::read_pet_state(&Frame {
        kind: channel::PET_STATE,
        payload: vec![0; 9],
    })
    .unwrap();
    ann.write_all(&client_status("oxide", "1", status).unwrap())
        .unwrap();
    ann.write_all(&channel::pet_state(told)).unwrap();
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        hub.update([(1, DVec3::ZERO), (2, DVec3::ZERO)].into_iter());
        thread::sleep(Duration::from_millis(5));
    }
    drop(hub);
    let mut read = BufReader::new(bob);
    let mut kinds = Vec::new();
    while let Ok(Some(frame)) = channel::read_frame(&mut read, channel::MAX_FRAME) {
        kinds.push(frame.kind);
    }
    let last = |kind| kinds.iter().rposition(|k| *k == kind);
    assert!(
        last(channel::PET_STATE) > last(channel::PLAYER_STATUS),
        "{kinds:?}"
    );
}
