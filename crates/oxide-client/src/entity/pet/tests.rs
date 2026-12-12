use super::*;
use crate::{block, chunk::Chunk};

/// Grass at height 0 across the nine chunks about the origin, so feet stand at 1.
fn flat() -> Terrain {
    let mut terrain = Terrain::empty();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut chunk = Chunk::new();
            for x in 0..16 {
                for z in 0..16 {
                    Arc::make_mut(&mut chunk).set_block(
                        IVec3::new(cx * 16 + x, 0, cz * 16 + z),
                        block::GRASS,
                        0,
                    );
                }
            }
            terrain.chunks.insert((cx, cz), chunk);
        }
    }
    terrain
}

fn set(terrain: &mut Terrain, position: IVec3, id: u8) {
    let key = (position.x.div_euclid(16), position.z.div_euclid(16));
    Arc::make_mut(terrain.chunks.get_mut(&key).unwrap()).set_block(position, id, 0);
}

fn owner(x: f64, z: f64) -> Owner {
    Owner {
        feet: DVec3::new(x, 1., z),
        sneaking: false,
        music: false,
    }
}

const CAT_PET: Pet = Pet::Cat(Coat::Tabby);

/// Runs `ticks` ticks from `start`, a frame a tick, and returns when the last one was.
fn run(
    companion: &mut Companion,
    owner: Owner,
    terrain: &Terrain,
    start: Instant,
    ticks: u32,
) -> Instant {
    let mut now = start;
    for _ in 0..ticks {
        now += TICK;
        companion.update(CAT_PET, false, Some(owner), Some(terrain), now);
    }
    now
}

/// Runs until the cat sits, a frame a tick, and returns when that was: beside an owner who
/// stays, it has its strolls to take first.
fn until_sitting(
    companion: &mut Companion,
    owner: Owner,
    terrain: &Terrain,
    start: Instant,
) -> Instant {
    let mut now = start;
    for _ in 0..2000 {
        let sitting = |entity: &crate::entities::Entity| entity.byte(16) & 1 != 0;
        if companion.entities.tracked.get(&ID).is_some_and(sitting) {
            return now;
        }
        now = run(companion, owner, terrain, now, 1);
    }
    panic!("it never sat");
}

fn position(companion: &Companion) -> DVec3 {
    companion
        .body
        .as_ref()
        .expect("a pet in the world")
        .position
}

#[test]
fn options_keep_the_pet_by_name() {
    let seen = Pet::choices();
    assert_eq!(seen[0], Pet::None, "no pet is the first choice");
    for (index, pet) in seen.iter().enumerate() {
        assert_eq!(Pet::from_key(pet.key()), *pet);
        assert!(!seen[..index].contains(pet), "{pet:?} is there once");
        // Every pet but none has an entity to stand in a menu, young or grown.
        assert_eq!(pet.standing(false).is_some(), *pet != Pet::None);
        assert_eq!(pet.standing(true).is_some(), *pet != Pet::None);
    }
    for coat in Coat::ALL {
        assert!(seen.contains(&Pet::Cat(coat)), "{coat:?} can be chosen");
        assert_eq!(Coat::from_index(coat as u8), coat);
    }
    assert_eq!(Pet::from_key("a pet of a later version"), Pet::None);
}

/// The number a Hydra server passes on is the pet's own: no two share one, none is 0 but no
/// pet, and each comes back as the pet it was.
#[test]
fn every_pet_has_a_number_of_its_own() {
    let mut numbers = std::collections::BTreeSet::new();
    for pet in Pet::choices() {
        assert!(numbers.insert(pet.number()), "{pet:?} shares its number");
        assert_eq!(Pet::from_number(pet.number()), pet);
    }
    assert_eq!(Pet::None.number(), 0);
    // The numbers the first clients to tell of their pets sent: they are not to change.
    for (pet, number) in [
        (Pet::Cat(Coat::Ocelot), 1),
        (Pet::Cat(Coat::Tuxedo), 2),
        (Pet::Cat(Coat::Chonks), 5),
        (Pet::Pig, 16),
        (Pet::Chicken, 19),
        (Pet::Rabbit(Fur::Brown), 32),
        (Pet::Rabbit(Fur::Killer), 39),
        (Pet::Parrot(Plumage::Red), 48),
        (Pet::Parrot(Plumage::Grey), 52),
        (Pet::MiniPlayer, 64),
        (Pet::RedDragon, 73),
    ] {
        assert_eq!(pet.number(), number, "{pet:?}");
    }
    // A later client's pet is none here.
    for unknown in [6, 15, 20, 40, 53, 74, 255] {
        assert_eq!(Pet::from_number(unknown), Pet::None);
    }
}

/// The other players' pets: each appears beside its own owner and comes after them, is the
/// pet its owner chose, and is gone when its owner is.
#[test]
fn the_other_players_pets_keep_to_their_owners() {
    let terrain = flat();
    let mut others = Others::default();
    let theirs = |owner: i32, pet: Pet, at: Owner| Theirs {
        owner,
        pet,
        young: false,
        // The cat has a name, in a color, with more to it than a name may hold.
        name: if owner == 8 {
            format!("&aTibbles\u{a7}k{}", "!".repeat(40))
        } else {
            String::new()
        },
        at,
        told: None,
        look: None,
        emote: None,
    };
    let (mut here, there) = (owner(-6.5, 0.5), owner(8.5, 0.5));
    let mut now = Instant::now();
    let mut run = |others: &mut Others, here: Owner, ticks: u32| {
        for _ in 0..ticks {
            now += TICK;
            others.update(
                vec![theirs(8, CAT_PET, here), theirs(9, Pet::Pig, there)],
                &[],
                &terrain,
                now,
            );
        }
        now
    };
    let at = run(&mut others, here, 10);
    let cat = others.companion(8).expect("the first player's cat");
    let pig = others.companion(9).expect("the second player's pig");
    assert!(matches!(cat.entities.tracked[&ID].kind, Kind::Mob(CAT)));
    assert!(matches!(pig.entities.tracked[&ID].kind, Kind::Mob(90)));
    assert!(beside(position(cat), here) < 4. && beside(position(pig), there) < 4.);
    // Each is drawn under its own name, made safe to draw: the cat's in its color, without
    // the section sign its owner's client should never have sent, and no longer than a name.
    let drawn: Vec<_> = others.drawn().collect();
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0].name, format!("\u{a7}aTibblesk{}", "!".repeat(22)));
    assert_eq!(drawn[0].lift, CAT_PET.name_height(false));
    assert_eq!(drawn[1].name, "");
    let (faint, plain) = crate::nameplates::pet(
        drawn[0].entities,
        drawn[0].name,
        drawn[0].lift,
        at,
        DVec3::new(-6.5, 2., 0.5),
        glam::Vec3::NEG_Z,
        &[6; 256],
    );
    assert!(!faint.vertices.is_empty() && !plain.vertices.is_empty());
    // The first walks off: their cat comes after them, and the pig stays by the second.
    for _ in 0..40 {
        here.feet.z += 0.2;
        run(&mut others, here, 1);
    }
    let now = run(&mut others, here, 60);
    assert!(beside(position(others.companion(8).unwrap()), here) < 4.);
    assert!(beside(position(others.companion(9).unwrap()), there) < 4.);
    // The second goes out of view, or puts the pig away: it is gone, and the cat is not.
    others.update(vec![theirs(8, CAT_PET, here)], &[], &terrain, now + TICK);
    assert!(others.companion(9).is_none());
    assert!(others.companion(8).is_some());
    others.clear();
    assert_eq!(others.drawn().count(), 0);
}

/// A look from two blocks off and a block up at the middle of `bounds`: the eye, and the
/// way it looks.
fn look_at(bounds: BoundingBox) -> (DVec3, DVec3) {
    let middle = (bounds.min + bounds.max) / 2.;
    let eye = middle + DVec3::new(0., 1., -2.);
    (eye, (middle - eye).normalize())
}

/// A hand reaches a pet by its box, where it is drawn and at its size, grown or young: an
/// animal's, for the two that are people are not patted. Not from beyond its reach, and not
/// with the look turned away.
#[test]
fn a_hand_reaches_an_animal_and_not_a_person() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let mut patted = 0;
    for pet in Pet::choices().iter().copied() {
        for young in [false, true] {
            let mut companion = Companion::default();
            let mut now = Instant::now();
            for _ in 0..40 {
                now += TICK;
                companion.update(pet, young, Some(here), Some(&terrain), now);
            }
            let Some(bounds) = companion.bounds(pet, young, now) else {
                assert_eq!(pet, Pet::None, "{pet:?} is in the world");
                continue;
            };
            let (half, height) = pet.size(young);
            let drawn = companion.entities.tracked[&ID].transform(now).0;
            assert!((bounds.min - (drawn - DVec3::new(half, 0., half))).length() < 1e-9);
            assert!((bounds.size() - DVec3::new(half * 2., height, half * 2.)).length() < 1e-9);
            let (eye, look) = look_at(bounds);
            let reached = companion.reached(pet, young, (eye, look), 3., now);
            // The two that are people are not patted, and nor is a parrot, which is on
            // the wing.
            let spared = matches!(pet, Pet::MiniPlayer | Pet::Herobrine | Pet::Parrot(_));
            assert_eq!(reached.is_some(), !spared, "{pet:?}");
            assert_eq!(pet.pattable(), !spared, "{pet:?}");
            if let Some(distance) = reached {
                // Its box is met before its middle is, and not far before.
                let middle = eye.distance((bounds.min + bounds.max) / 2.);
                assert!(distance < middle && distance > middle - 1.5, "{pet:?}");
                patted += 1;
            }
            assert_eq!(
                companion.reached(pet, young, (eye, look), 0.5, now),
                None,
                "{pet:?} is out of reach"
            );
            assert_eq!(
                companion.reached(pet, young, (eye, -look), 3., now),
                None,
                "{pet:?} is behind the look"
            );
        }
    }
    // Every choice but none, the two people and the five parrots, grown and young.
    assert_eq!(patted, (Pet::choices().len() - 3 - Plumage::ALL.len()) * 2);
    // No pet in the world is not reached, whatever was chosen.
    let nowhere = Companion::default();
    let now = Instant::now();
    assert!(nowhere.bounds(CAT_PET, false, now).is_none());
    assert_eq!(
        nowhere.reached(CAT_PET, false, (DVec3::ZERO, DVec3::Z), 3., now),
        None
    );
}

/// A patted pet looks at whoever patted it, its owner or another player, and a stroll it
/// was on waits. An animal Beta has a sound for makes it, pitched up when it is young, and
/// not at every pat of a hand that stays on it.
#[test]
fn a_patted_pet_looks_at_who_patted_it() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    // Another player's eyes, four blocks off.
    let patter = DVec3::new(0.5, 2.62, 4.5);
    let mut companion = Companion {
        sights: vec![(9, patter)],
        ..Companion::default()
    };
    let mut now = Instant::now();
    // Nothing to pat yet.
    assert_eq!(companion.patted(Pet::Pig, false, Some(9), now), None);
    for _ in 0..20 {
        now += TICK;
        companion.update(Pet::Pig, false, Some(here), Some(&terrain), now);
    }
    let body = companion.body.as_mut().unwrap();
    assert_eq!(body.gaze, Gaze::Owner);
    body.stroll = Some(Stroll::To(body.position + DVec3::X));
    body.idle = 0;
    let pat = companion
        .patted(Pet::Pig, false, Some(9), now)
        .expect("a pig to pat");
    assert_eq!(pat.hearts, HEARTS);
    let voice = pat.voice.expect("a pig says something");
    assert_eq!((voice.name, voice.volume), ("mob.pig", 1.));
    assert!((0.8..=1.2).contains(&voice.pitch), "{}", voice.pitch);
    let body = companion.body.as_ref().unwrap();
    assert_eq!((body.gaze, body.gaze_for), (Gaze::Other(9), PATTED));
    assert!(body.stroll.is_none() && body.idle >= PATTED);
    // A hand that stays on it pats it again a quarter of a second on: it has only just
    // spoken, and says nothing, and its hearts have only just risen.
    assert_eq!(
        companion.patted(Pet::Pig, false, Some(9), now + TICK * 5),
        Some(Pat {
            hearts: 0,
            voice: None
        })
    );
    // It turns to them, and is still looking most of two seconds on.
    for _ in 0..PATTED - 5 {
        now += TICK;
        companion.update(Pet::Pig, false, Some(here), Some(&terrain), now);
    }
    let body = companion.body.as_ref().unwrap();
    assert_eq!(body.gaze, Gaze::Other(9));
    assert!(body.stroll.is_none());
    let eyes = body.position + DVec3::Y * Pet::Pig.size(false).1 * 0.8;
    assert!(shortest_turn(body.yaw, yaw_toward(patter - eyes)).abs() < 0.05);
    // Its owner's pat has it look at its owner, and by now it speaks again.
    let pat = companion.patted(Pet::Pig, false, None, now).unwrap();
    assert!(pat.voice.is_some());
    assert_eq!(companion.body.as_ref().unwrap().gaze, Gaze::Owner);
    // A young one speaks higher.
    now += VOICE_EVERY;
    let voice = companion
        .patted(Pet::Pig, true, None, now)
        .and_then(|pat| pat.voice)
        .expect("it speaks again");
    assert!((1.3..=1.7).contains(&voice.pitch), "{}", voice.pitch);
    // What each animal says: Beta's own sound for it; for a cat and an enderman, which Beta
    // has not, the pets' own; and nothing where there is neither.
    for (pet, name) in [
        (Pet::Pig, Some("mob.pig")),
        (Pet::Phyg, Some("mob.pig")),
        (Pet::Sheep, Some("mob.sheep")),
        (Pet::Sheepuff, Some("mob.sheep")),
        (Pet::Cow, Some("mob.cow")),
        (Pet::FlyingCow, Some("mob.cow")),
        (Pet::Chicken, Some("mob.chicken")),
        (Pet::Dog(3), Some("mob.wolf.panting")),
        (CAT_PET, Some("pet.cat.purr")),
        (Pet::Cat(Coat::Chonks), Some("pet.cat.purr")),
        (Pet::Enderman, Some("pet.enderman.idle")),
        (Pet::Ghast, Some("pet.happy_ghast.ambient")),
        (Pet::Rabbit(Fur::Brown), None),
        (Pet::Parrot(Plumage::Red), None),
        (Pet::Aerbunny, None),
        (Pet::EnderDragon, None),
    ] {
        let voice = pet.voice(false);
        assert_eq!(voice.map(|voice| voice.name), name, "{pet:?}");
        // A pet's own sound may not be there: only the ghast has another to make then.
        let fallback = voice.and_then(|voice| voice.fallback);
        assert_eq!(fallback.is_some(), pet == Pet::Ghast, "{pet:?}");
    }
    // A patted mini ghast is a happy ghast, and a young one a ghastling, with their voices;
    // where those are not to be had, it moans as Beta's ghast does, as high as it did.
    let grown = Pet::Ghast.voice(false).unwrap();
    let young = Pet::Ghast.voice(true).unwrap();
    assert_eq!(young.name, "pet.ghastling.ambient");
    assert_eq!(grown.fallback, Some(("mob.ghast.moan", 1.5)));
    assert_eq!(young.fallback, Some(("mob.ghast.moan", 1.5)));
    // The mini enderman's voice is as much higher as it is smaller, and a kitten's purr
    // is higher than a cat's.
    assert_eq!(Pet::Enderman.voice(false).unwrap().pitch, 1.5);
    assert_eq!(
        (
            CAT_PET.voice(false).unwrap().pitch,
            CAT_PET.voice(true).unwrap().pitch
        ),
        (1., 1.5)
    );
}

/// Another player's pet is patted as one's own is: the nearest under the look, by its
/// owner's entity. It looks at the player who patted it, as it looks at any player about.
#[test]
fn another_players_pet_is_patted_too() {
    let terrain = flat();
    let mut others = Others::default();
    let theirs = |owner: i32, pet: Pet, x: f64| Theirs {
        owner,
        pet,
        young: false,
        name: String::new(),
        at: self::owner(x, 0.5),
        told: None,
        look: None,
        emote: None,
    };
    // This client's player, entity 3, stands between the two owners.
    let me = (3, DVec3::new(0.5, 2.62, 0.5));
    let mut now = Instant::now();
    for _ in 0..20 {
        now += TICK;
        others.update(
            vec![theirs(7, Pet::Sheep, -6.5), theirs(8, Pet::MiniPlayer, 6.5)],
            &[me],
            &terrain,
            now,
        );
    }
    let sheep = others.bounds(7, now).expect("the first player's sheep");
    let mini = others
        .bounds(8, now)
        .expect("the second player's mini player");
    assert_eq!(
        others
            .reached(look_at(sheep), 3., now)
            .map(|(owner, _)| owner),
        Some(7)
    );
    // The mini player is a person: the look goes through it.
    assert_eq!(others.reached(look_at(mini), 3., now), None);
    let pat = others.patted(7, me.0, now).expect("a sheep to pat");
    assert_eq!(pat.hearts, HEARTS);
    assert_eq!(pat.voice.map(|voice| voice.name), Some("mob.sheep"));
    let body = others.companion(7).unwrap().body.as_ref().unwrap();
    assert_eq!(body.gaze, Gaze::Other(3));
    // A pet that is not there is not patted.
    assert_eq!(others.patted(99, me.0, now), None);
    assert!(others.bounds(99, now).is_none());
}

/// A dog is a pet as a cat is: it appears beside its owner as an entity of its own kind that
/// carries its skin, comes after them, sits down beside one who stays, and sits to be patted,
/// with a wolf's panting for what it says.
#[test]
fn a_dog_follows_and_sits_as_a_cat_does() {
    let terrain = flat();
    let mut here = owner(0.5, 0.5);
    let dog = Pet::Dog(19);
    let frames = |companion: &mut Companion, here: Owner, start: Instant, ticks: u32| {
        let mut now = start;
        for _ in 0..ticks {
            now += TICK;
            companion.update(dog, false, Some(here), Some(&terrain), now);
        }
        now
    };
    let mut companion = Companion::default();
    let mut now = frames(&mut companion, here, Instant::now(), 20);
    let entity = &companion.entities.tracked[&ID];
    assert!(matches!(entity.kind, Kind::Mob(DOG)));
    assert_eq!((entity.byte(18), entity.byte(16)), (19, 0));
    assert!(beside(position(&companion), here) < 4.);
    // Patted, it sits, and pants.
    let pat = companion.patted(dog, false, None, now).unwrap();
    assert_eq!(pat.voice.map(|voice| voice.name), Some("mob.wolf.panting"));
    now = frames(&mut companion, here, now, 1);
    assert_eq!(data(&companion, 16), 1);
    assert!(companion.pose().unwrap().0.sitting);
    // Its owner walks off: it gets up and comes after them.
    for _ in 0..60 {
        here.feet.x += 0.2;
        now = frames(&mut companion, here, now, 1);
    }
    assert_eq!(data(&companion, 16), 0);
    now = frames(&mut companion, here, now, 60);
    assert!(beside(position(&companion), here) < 4.);
    // And left to itself beside them it sits down in the end, as a cat does.
    let mut sat = false;
    for _ in 0..2000 {
        now = frames(&mut companion, here, now, 1);
        sat |= data(&companion, 16) == 1;
    }
    assert!(sat);
    // A young one is half the size, and both are a wolf's.
    assert_eq!(dog.size(false), (0.3, 0.85));
    assert_eq!(dog.size(true), (0.15, 0.425));
    assert_eq!(dog.standing(true).unwrap().1[&12], 1);
}

/// The hearts of a pat are an animal's in love: seven as it begins, and one every half
/// second while the hand stays on the pet, however often it pats. A pat after a pause is a
/// new one.
#[test]
fn a_pat_gives_a_burst_of_hearts_and_then_one_now_and_then() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let mut companion = Companion::default();
    let mut now = run(&mut companion, here, &terrain, Instant::now(), 20);
    let mut hearts = Vec::new();
    // Held for two seconds: a pat every five ticks.
    for _ in 0..9 {
        let pat = companion.patted(CAT_PET, false, None, now).unwrap();
        hearts.push(pat.hearts);
        now = run(&mut companion, here, &terrain, now, 5);
    }
    assert_eq!(hearts, [HEARTS, 0, 1, 0, 1, 0, 1, 0, 1]);
    // In Creative the pats come every four ticks: the hearts come no faster.
    now = run(&mut companion, here, &terrain, now, 40);
    let mut hearts = Vec::new();
    for _ in 0..11 {
        hearts.push(companion.patted(CAT_PET, false, None, now).unwrap().hearts);
        now = run(&mut companion, here, &terrain, now, 4);
    }
    assert_eq!(hearts, [HEARTS, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0]);
}

/// The data of the entity that draws `companion`'s pet.
fn data(companion: &Companion, index: u8) -> u8 {
    companion.entities.tracked[&ID].byte(index)
}

/// Each animal makes much of a pat in its own way, for as long as it looks at whoever
/// patted it: a cat sits down, a rabbit hops where it is, a parrot comes down and dances,
/// and the entity of every one of them says it is patted, for its model to show: a
/// chicken's wings beat, and a sheepuff and an aerbunny puff up.
#[test]
fn each_animal_makes_much_of_a_pat_in_its_own_way() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let frames = |companion: &mut Companion, pet: Pet, start: Instant, ticks: u32| {
        let mut now = start;
        for _ in 0..ticks {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        now
    };

    // A cat sits, as it would of itself after a while, and stays sat when the pat is over.
    let mut cat = Companion::default();
    let now = frames(&mut cat, CAT_PET, Instant::now(), 20);
    assert_eq!((data(&cat, 16) & 1, data(&cat, PATTED_DATA)), (0, 0));
    cat.patted(CAT_PET, false, None, now).unwrap();
    let now = frames(&mut cat, CAT_PET, now, 1);
    assert_eq!((data(&cat, 16) & 1, data(&cat, PATTED_DATA)), (1, 2));
    // Its owner's client tells the others that it sits, as of any sitting.
    assert!(cat.pose().unwrap().0.sitting);
    // Each pat is told from the last, and when they are over the entity says so.
    cat.patted(CAT_PET, false, None, now).unwrap();
    let now = frames(&mut cat, CAT_PET, now, 1);
    assert_eq!(data(&cat, PATTED_DATA), 1);
    let now = frames(&mut cat, CAT_PET, now, PATTED);
    assert_eq!((data(&cat, 16) & 1, data(&cat, PATTED_DATA)), (1, 0));
    // One that is after its owner does not stop to sit.
    let mut far = here;
    far.feet.x += 6.;
    cat.update(CAT_PET, false, Some(far), Some(&terrain), now + TICK);
    cat.patted(CAT_PET, false, None, now + TICK).unwrap();
    cat.update(CAT_PET, false, Some(far), Some(&terrain), now + TICK * 2);
    assert_eq!(data(&cat, 16) & 1, 0);

    // A rabbit hops where it is: up, and down again on the spot.
    let rabbit = Pet::Rabbit(Fur::Brown);
    let mut hopper = Companion::default();
    let mut now = frames(&mut hopper, rabbit, Instant::now(), 20);
    let from = position(&hopper);
    hopper.patted(rabbit, false, None, now).unwrap();
    let mut top = from.y;
    for _ in 0..12 {
        now = frames(&mut hopper, rabbit, now, 1);
        top = top.max(position(&hopper).y);
    }
    let landed = position(&hopper);
    assert!(top > from.y + 0.25 && top < from.y + 0.6, "{top}");
    assert!((landed - from).length() < 1e-6, "{landed} {from}");

    // A mini ghast is a happy ghast from its pat on, where it hovers, for half a minute
    // from the last pat: its entity says so, and so does what the other players are told.
    let mut ghast = Companion::default();
    let now = frames(&mut ghast, Pet::Ghast, Instant::now(), 60);
    let hovering = position(&ghast).y;
    assert!(hovering > here.feet.y + 0.9, "{hovering}");
    assert_eq!(data(&ghast, 16), 0);
    assert!(!ghast.pose().unwrap().0.dancing);
    ghast.patted(Pet::Ghast, false, None, now).unwrap();
    let now = frames(&mut ghast, Pet::Ghast, now, 1);
    assert_eq!(data(&ghast, 16), 1, "it is a happy ghast");
    assert!(ghast.pose().unwrap().0.dancing);
    // Long after it has stopped looking at who patted it, and it has not come down.
    let now = frames(&mut ghast, Pet::Ghast, now, HAPPY - 40);
    assert_eq!((data(&ghast, 16), data(&ghast, PATTED_DATA)), (1, 0));
    assert!(position(&ghast).y > here.feet.y + 0.9);
    // Another pat and it is happy for as long again; then it is as it was.
    ghast.patted(Pet::Ghast, false, None, now).unwrap();
    let now = frames(&mut ghast, Pet::Ghast, now, HAPPY - 2);
    assert_eq!(data(&ghast, 16), 1);
    let now = frames(&mut ghast, Pet::Ghast, now, 4);
    assert_eq!(data(&ghast, 16), 0);
    assert!(!ghast.pose().unwrap().0.dancing);
    let _ = now;

    // A parrot is not patted: one that were would not dance for it, as it dances to music.
    let parrot = Pet::Parrot(Plumage::Red);
    let mut bird = Companion::default();
    let now = frames(&mut bird, parrot, Instant::now(), 60);
    assert_eq!(
        bird.reached(
            parrot,
            false,
            look_at(bird.bounds(parrot, false, now).unwrap()),
            3.,
            now
        ),
        None
    );
    bird.patted(parrot, false, None, now);
    let now = frames(&mut bird, parrot, now, 30);
    assert_eq!(data(&bird, 16), 0);
    assert!(!bird.pose().unwrap().0.dancing);
    assert!(position(&bird).y > here.feet.y + 0.9);
    let _ = now;

    // The rest is the model's: patted on the ground, a chicken's wings are out from its
    // sides, and a sheepuff and an aerbunny are as broad as they are in the air.
    for pet in [Pet::Chicken, Pet::Sheepuff, Pet::Aerbunny] {
        let mut companion = Companion::default();
        let now = frames(&mut companion, pet, Instant::now(), 20);
        // The same animal at the same moments, as it is and as its entity says it is
        // patted. Several moments: a chicken's wings beat, and are not out at every one.
        let moments: Vec<Instant> = (0..10).map(|n| now + TICK * n / 10).collect();
        let drawn = |companion: &Companion| -> Vec<_> {
            moments.iter().map(|at| mesh(companion, *at).0).collect()
        };
        let plain = drawn(&companion);
        let patted = Update::Metadata {
            id: ID,
            values: Metadata::from([(PATTED_DATA, 1)]),
        };
        companion.entities.apply(patted, now).unwrap();
        let moved = plain
            .iter()
            .zip(drawn(&companion))
            .flat_map(|(plain, patted)| {
                assert_eq!(plain.vertices.len(), patted.vertices.len(), "{pet:?}");
                let pairs = plain.vertices.iter().zip(patted.vertices);
                pairs
                    .map(|(a, b)| glam::Vec3::from(a.position).distance(b.position.into()))
                    .collect::<Vec<_>>()
            })
            .fold(0_f32, f32::max);
        assert!(moved > 0.05, "{pet:?}: {moved}");
        // And a pat is what has its entity say so, for as long as it makes much of it.
        let mut companion = Companion::default();
        let now = frames(&mut companion, pet, Instant::now(), 20);
        companion.patted(pet, false, None, now).unwrap();
        let now = frames(&mut companion, pet, now, PATTED - 1);
        assert_ne!(data(&companion, PATTED_DATA), 0, "{pet:?}");
        frames(&mut companion, pet, now, 2);
        assert_eq!(data(&companion, PATTED_DATA), 0, "{pet:?}");
    }
}

/// Another player's pet that their client moves makes much of a pat on this screen too,
/// as far as that can be shown without moving it: a cat that stays where it is sits for as
/// long as the pat lasts, whatever is told of it, and then is as it is told again.
#[test]
fn a_pet_that_is_led_still_shows_a_pat() {
    let terrain = flat();
    let mut others = Others::default();
    let here = owner(0.5, 0.5);
    let mut now = Instant::now();
    let mut frames = |others: &mut Others, ticks: u32| {
        for _ in 0..ticks {
            now += TICK;
            let theirs = Theirs {
                owner: 8,
                pet: CAT_PET,
                young: false,
                name: String::new(),
                at: here,
                // Standing two blocks off, and staying there.
                told: Some(told_at(2., 1., sync::STILL)),
                look: None,
                emote: None,
            };
            others.update(vec![theirs], &[], &terrain, now);
        }
        now
    };
    let at = frames(&mut others, 5);
    let seat = position(others.companion(8).unwrap());
    assert_eq!(data(others.companion(8).unwrap(), 16) & 1, 0);
    others.patted(8, 3, at).unwrap();
    frames(&mut others, 1);
    let cat = others.companion(8).unwrap();
    assert_eq!(data(cat, 16) & 1, 1, "it sits to the pat");
    assert_ne!(data(cat, PATTED_DATA), 0);
    assert_eq!(position(cat), seat, "where its owner's client has it");
    frames(&mut others, PATTED);
    let cat = others.companion(8).unwrap();
    assert_eq!((data(cat, 16) & 1, data(cat, PATTED_DATA)), (0, 0));
}

fn pose_at(position: DVec3) -> sync::Pose {
    sync::Pose {
        position,
        yaw: 0.,
        pitch: 0.,
        sitting: false,
        sneaking: false,
        sprinting: false,
        dancing: false,
        still: false,
    }
}

/// What is told of a pet is how far it is from where its owner stood, in 32nds of a block,
/// with where it looks and what it does: enough to draw it by, and nothing of where in the
/// world that is.
#[test]
fn a_pets_state_is_told_from_where_its_owner_stood() {
    use std::f32::consts::PI;
    let pose = sync::Pose {
        yaw: 1.5 * PI,
        pitch: -0.2,
        sitting: true,
        still: true,
        ..pose_at(DVec3::new(10.5, 64., -3.25))
    };
    let from = DVec3::new(9.5, 64., -1.25);
    let told = sync::Told::of(&pose, from).expect("beside its owner");
    assert_eq!(told.offset, [32, 0, -64]);
    // Three quarters of a turn is a quarter back.
    assert_eq!((told.yaw, told.pitch), (-64, -8));
    assert_eq!(told.bits, sync::SITTING | sync::STILL);
    assert!(told.still() && told.within_reach());
    // The same pet comes of it, beside wherever its owner is seen.
    let back = told.pose(from);
    assert_eq!(back.position, pose.position);
    assert!(shortest_turn(back.yaw, pose.yaw).abs() < 0.02);
    assert!((back.pitch - pose.pitch).abs() < 0.02);
    assert!(back.sitting && back.still && !back.sneaking && !back.sprinting && !back.dancing);
    assert_eq!(
        told.pose(DVec3::new(100., 70., 100.)).position,
        DVec3::new(101., 70., 98.)
    );
    // Each of the rest has its bit.
    let bits = |pose: sync::Pose| sync::Told::of(&pose, pose.position).unwrap().bits;
    let still = pose_at(DVec3::ZERO);
    assert_eq!(bits(still), 0);
    assert_eq!(
        bits(sync::Pose {
            sneaking: true,
            ..still
        }),
        sync::SNEAKING
    );
    assert_eq!(
        bits(sync::Pose {
            sprinting: true,
            ..still
        }),
        sync::SPRINTING
    );
    assert_eq!(
        bits(sync::Pose {
            dancing: true,
            ..still
        }),
        sync::DANCING
    );
    // Sixteen blocks off is as far as a pet is told of; further is not told at all, and what
    // another client tells of further is not believed.
    let far = |blocks: f64| sync::Told::of(&pose_at(DVec3::new(0., blocks, 0.)), DVec3::ZERO);
    assert_eq!(far(-16.).unwrap().offset, [0, -sync::REACH, 0]);
    assert!(far(16.02).is_none() && far(-40.).is_none());
    let beyond = sync::Told {
        offset: [0, 0, sync::REACH + 1],
        ..told
    };
    assert!(!beyond.within_reach());
}

/// The owner's client tells of its pet when what there is to tell has changed, ten times a
/// second at most, and counts the pet's place from where the player stood a moment before
/// the pet's tick: where the others see them about then.
#[test]
fn the_owners_client_tells_of_its_pet_as_it_changes() {
    let mut sender = sync::Sender::default();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let cat = (CAT_PET, false);
    // The player walks east, a block every quarter of a second, a frame every 10 ms.
    let feet = |ms: u64| DVec3::new(ms as f64 * 0.004, 1., 0.5);
    let pet = |x: f64| pose_at(DVec3::new(x, 1., 0.5));
    for ms in (0..400).step_by(10) {
        assert!(sender.due(cat, None, feet(ms), at(ms)).is_none(), "no pet");
    }
    // A pet at 5, in a tick at 400 ms: the player stood at 1 at 250 ms, four blocks back.
    let told = sender
        .due(cat, Some((pet(5.), at(400))), feet(400), at(400))
        .expect("a pet to tell of");
    assert_eq!(told.offset, [128, 0, 0]);
    // It is due until it is told, and then no more while it is the same.
    assert_eq!(
        sender.due(cat, Some((pet(5.), at(400))), feet(400), at(400)),
        Some(told)
    );
    sender.sent(told, cat, at(400));
    assert!(
        sender
            .due(cat, Some((pet(5.), at(400))), feet(400), at(400))
            .is_none()
    );
    // It has moved, and so has the player: too soon at 450 ms, told at 500, from where the
    // player stood at 350.
    assert!(
        sender
            .due(cat, Some((pet(5.5), at(450))), feet(450), at(450))
            .is_none()
    );
    let next = sender
        .due(cat, Some((pet(6.), at(500))), feet(500), at(500))
        .expect("a tenth of a second on");
    assert_eq!(next.offset, [147, 0, 0]);
    sender.sent(next, cat, at(500));
    // A pet's tick is behind the frame it is told in: its place is counted from the tick.
    let late = sender
        .due(cat, Some((pet(6.), at(550))), feet(600), at(600))
        .expect("the player went on");
    assert_eq!(late.offset, [141, 0, 0], "from where they stood at 400 ms");
    sender.sent(late, cat, at(600));
    // Another pet in the same place is another thing to tell.
    let pig = (Pet::Pig, false);
    let same = Some((pet(6.), at(550)));
    assert!(sender.due(cat, same, feet(600), at(600)).is_none());
    assert_eq!(sender.due(pig, same, feet(600), at(700)), Some(late));
    sender.sent(late, pig, at(700));
    // Taken far off, as by a command, the player is seen there at once: the pet that came
    // with them is counted from there.
    let away = DVec3::new(500., 1., 0.5);
    let beside = Some((pose_at(away + DVec3::X), at(800)));
    let there = sender.due(pig, beside, away, at(800)).expect("it came");
    assert_eq!(there.offset, [32, 0, 0]);
    sender.sent(there, pig, at(800));
    // Left behind for a tick, it is too far to tell of.
    let behind = Some((pet(6.), at(900)));
    assert!(sender.due(pig, behind, away, at(900)).is_none());
    // Without a pet there is nothing to tell, and the next is told of from the start.
    assert!(sender.due(pig, None, away, at(1000)).is_none());
    assert_eq!(sender.due(pig, beside, away, at(1010)), Some(there));
}

fn told_at(x: f64, z: f64, bits: u8) -> sync::Told {
    sync::Told {
        offset: [(x * sync::UNIT) as i16, 0, (z * sync::UNIT) as i16],
        yaw: 64,
        pitch: 0,
        bits,
    }
}

/// A pet its owner's client tells of is drawn where that says, not moved here. One that stays
/// is held where it is while its owner walks about it, and one nothing is told of any longer
/// follows its owner on its own again.
#[test]
fn a_pet_that_is_told_of_is_drawn_where_it_is_told() {
    let terrain = flat();
    let mut others = Others::default();
    let mut here = owner(0.5, 0.5);
    let their = |at: Owner, told: Option<sync::Told>| Theirs {
        owner: 8,
        pet: CAT_PET,
        young: false,
        name: String::new(),
        at,
        told,
        look: None,
        emote: None,
    };
    let mut now = Instant::now();
    let mut frame = |others: &mut Others, at: Owner, told: Option<sync::Told>| {
        now += TICK;
        others.update(vec![their(at, told)], &[], &terrain, now);
        position(others.companion(8).expect("their cat"))
    };
    // Two blocks east of its owner and one south, sitting, looking a quarter turn round.
    let seat = here.feet + DVec3::new(2., 0., 1.);
    let sitting = sync::SITTING | sync::STILL;
    for _ in 0..5 {
        assert_eq!(
            frame(&mut others, here, Some(told_at(2., 1., sitting))),
            seat
        );
    }
    let cat = others.companion(8).unwrap();
    assert_eq!(cat.entities.tracked[&ID].byte(16), 5, "sitting");
    let body = cat.body.as_ref().unwrap();
    assert!((body.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
    // Its owner walks off. What is told of the cat is counted from where they stood at
    // another moment than they are seen at here, which is two ticks out: it stays all the
    // same, since it is said to.
    for _ in 0..10 {
        here.feet.x += 0.2;
        let told = told_at(seat.x - (here.feet.x + 0.4), 1., sitting);
        assert_eq!(frame(&mut others, here, Some(told)), seat);
    }
    // They stop. It had shuffled a quarter of a block meanwhile: once they have stood a
    // while, what is told is right, and it is put there.
    let shuffled = seat + DVec3::X * 0.25;
    let told = told_at(shuffled.x - here.feet.x, 1., sitting);
    assert_eq!(frame(&mut others, here, Some(told)), seat);
    for _ in 0..6 {
        frame(&mut others, here, Some(told));
    }
    assert_eq!(frame(&mut others, here, Some(told)), shuffled);
    // It gets up and comes after them: wherever it is told to be, at once, creeping or
    // running as it is told.
    let near = frame(&mut others, here, Some(told_at(1., 0.5, sync::SPRINTING)));
    assert_eq!(near, here.feet + DVec3::new(1., 0., 0.5));
    let cat = others.companion(8).unwrap();
    assert_eq!(cat.entities.tracked[&ID].byte(16), 4, "up again");
    assert_eq!(cat.entities.tracked[&ID].byte(0) & 8, 8, "running");
    // Its owner is taken far off, and it with them: it appears there.
    here.feet.x += 20.;
    let far = frame(&mut others, here, Some(told_at(1., 0.5, 0)));
    assert_eq!(far, here.feet + DVec3::new(1., 0., 0.5));
    // Nothing is told of it any more: it follows its owner here, as it did before any was.
    here.feet.z += 8.;
    for _ in 0..100 {
        frame(&mut others, here, None);
    }
    let alone = frame(&mut others, here, None);
    assert!(beside(alone, here) < 4., "{alone}");
    assert_ne!(alone, far);
}

/// One frame on both screens: the owner's client moves the pet and tells of it, and another
/// player's draws it from that.
#[allow(clippy::too_many_arguments)]
fn on_both_screens(
    own: &mut Companion,
    sender: &mut sync::Sender,
    others: &mut Others,
    told: &mut Option<sync::Told>,
    here: Owner,
    terrain: &Terrain,
    now: Instant,
) -> (DVec3, DVec3) {
    own.update(CAT_PET, false, Some(here), Some(terrain), now);
    let cat = (CAT_PET, false);
    if let Some(due) = sender.due(cat, own.pose(), here.feet, now) {
        sender.sent(due, cat, now);
        *told = Some(due);
    }
    let theirs = Theirs {
        owner: 8,
        pet: CAT_PET,
        young: false,
        name: String::new(),
        at: here,
        told: *told,
        look: None,
        emote: None,
    };
    others.update(vec![theirs], &[], terrain, now);
    (
        position(own),
        position(others.companion(8).expect("the cat on the other screen")),
    )
}

/// The point of it all: a pet is in the same place, doing the same, on its owner's screen and
/// on another player's. While it moves the other screen is a moment behind; once it stays,
/// the two agree to the 32nd of a block it is told in.
#[test]
fn everyone_sees_a_pet_where_its_owner_does() {
    let terrain = flat();
    let (mut own, mut sender, mut others) = (
        Companion::default(),
        sync::Sender::default(),
        Others::default(),
    );
    let mut told = None;
    let mut here = owner(0.5, 0.5);
    let mut now = Instant::now();
    let sitting = |companion: &Companion| {
        let seated = |entity: &crate::entities::Entity| entity.byte(16) & 1 != 0;
        companion.entities.tracked.get(&ID).is_some_and(seated)
    };
    // Its owner stays: it strolls about them and sits down, on both screens.
    let mut furthest: f64 = 0.;
    let mut ticks = 0;
    while !sitting(&own) {
        now += TICK;
        let (mine, theirs) = on_both_screens(
            &mut own,
            &mut sender,
            &mut others,
            &mut told,
            here,
            &terrain,
            now,
        );
        furthest = furthest.max(mine.distance(theirs));
        ticks += 1;
        assert!(ticks < 2000, "it never sat");
    }
    assert!(furthest < 0.5, "a moment behind at most: {furthest}");
    for _ in 0..10 {
        now += TICK;
        on_both_screens(
            &mut own,
            &mut sender,
            &mut others,
            &mut told,
            here,
            &terrain,
            now,
        );
    }
    let theirs = others.companion(8).unwrap();
    assert!(sitting(theirs), "it sits there too");
    assert!(position(&own).distance(position(theirs)) < 0.03);
    let (mine, there) = (own.body.as_ref().unwrap(), theirs.body.as_ref().unwrap());
    assert!(shortest_turn(mine.yaw, there.yaw).abs() < 0.02);
    // The owner walks off and stops: it comes after them on both screens, and where it
    // stops is the same on both.
    for _ in 0..60 {
        here.feet.x += 0.2;
        now += TICK;
        let (mine, theirs) = on_both_screens(
            &mut own,
            &mut sender,
            &mut others,
            &mut told,
            here,
            &terrain,
            now,
        );
        assert!(mine.distance(theirs) < 2., "{mine} {theirs}");
    }
    assert!(!sitting(others.companion(8).unwrap()), "up on both");
    let mut stayed = 0;
    let mut ticks = 0;
    while stayed < 10 {
        now += TICK;
        on_both_screens(
            &mut own,
            &mut sender,
            &mut others,
            &mut told,
            here,
            &terrain,
            now,
        );
        stayed = if own.pose().is_some_and(|(pose, _)| pose.still) {
            stayed + 1
        } else {
            0
        };
        ticks += 1;
        assert!(ticks < 2000, "it never stopped");
    }
    let (mine, theirs) = (position(&own), position(others.companion(8).unwrap()));
    assert!(beside(mine, here) < 4.);
    assert!(mine.distance(theirs) < 0.03, "{mine} {theirs}");
}

/// Another player's mini player is that player over again, as one's own is oneself: it is
/// drawn in their look and plays the emote they play, in time with them.
#[test]
fn another_players_mini_player_plays_their_emote_in_their_skin() {
    use crate::emote::Playing;
    let terrain = flat();
    let mut others = Others::default();
    let look = |layer| {
        Some(crate::player_appearance::Look {
            layer,
            cape: false,
            modern: true,
            slim: false,
        })
    };
    let clip = Arc::new(
        crate::emote::Clip::parse(
            "wave",
            r#"{"format": 1, "length": 40, "fade_in": 4, "bones": {
                "right_arm": {"rot": [{"t": 0, "v": [-170, 0, 0]}, {"t": 20, "v": [-170, 0, 40]}]}
            }}"#,
        )
        .unwrap(),
    );
    let mut now = Instant::now();
    let playing = Playing::new(clip.clone(), now);
    let theirs = |emote: Option<&Playing>| {
        vec![
            Theirs {
                owner: 8,
                pet: Pet::MiniPlayer,
                young: false,
                name: String::new(),
                at: owner(-6.5, 0.5),
                told: None,
                look: look(6),
                emote: emote.cloned(),
            },
            Theirs {
                owner: 9,
                pet: Pet::MiniPlayer,
                young: false,
                name: String::new(),
                at: owner(8.5, 0.5),
                told: None,
                look: look(11),
                emote: None,
            },
        ]
    };
    for _ in 0..10 {
        now += TICK;
        others.update(theirs(Some(&playing)), &[], &terrain, now);
    }
    let emote = |others: &Others, owner| {
        others.companion(owner).unwrap().entities.tracked[&ID]
            .emote
            .clone()
    };
    let mirrored = emote(&others, 8).expect("it plays its owner's emote");
    assert!(Arc::ptr_eq(&mirrored.clip, &clip));
    assert_eq!(mirrored.pose(now).weight, playing.pose(now).weight);
    assert!(emote(&others, 9).is_none(), "only its own owner's");
    // Each is drawn in its own owner's skin: the look comes with the entities to draw.
    let looks: Vec<u32> = others
        .drawn()
        .map(|pet| pet.look.expect("its owner's look").layer)
        .collect();
    assert_eq!(looks, [6, 11]);
    for pet in others.drawn() {
        upright::set_owner_look(pet.look);
        let layer = pet.look.unwrap().layer;
        let mesh = crate::entity_mesh::build_world_appearance(
            pet.entities,
            now,
            0.,
            None,
            DVec3::ZERO,
            glam::Vec3::NEG_Z,
            None,
        );
        assert!(!mesh.vertices.is_empty());
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.mode == 15. && v.tile == layer)
        );
    }
    upright::set_owner_look(None);
    // Their owner stops: so does it.
    now += TICK;
    others.update(theirs(None), &[], &terrain, now);
    assert!(emote(&others, 8).is_none());
}

#[test]
fn names_take_their_colors_from_ampersands() {
    assert_eq!(name_text("Tom"), "Tom");
    assert_eq!(name_text("&6Sir &bTom&r!"), "\u{a7}6Sir \u{a7}bTom\u{a7}f!");
    // Capital codes too; an ampersand before anything else is itself.
    assert_eq!(name_text("&CTom & Jerry &x &"), "\u{a7}cTom & Jerry &x &");
    // A section sign cannot be typed in, and a name is no longer than the limit.
    assert_eq!(
        name_text(
            "  T\u{a7}aom
 "
        ),
        "Taom"
    );
    assert_eq!(clean_name(&"&a".repeat(40)).chars().count(), NAME_LENGTH);
    assert_eq!(name_text(""), "");
}

#[test]
fn farm_animals_are_pets_too() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    for (pet, mob) in [
        (Pet::Pig, 90),
        (Pet::Sheep, 91),
        (Pet::Cow, 92),
        (Pet::Chicken, 93),
    ] {
        assert_eq!(Pet::from_key(pet.key()), pet);
        let mut companion = Companion::default();
        let mut now = Instant::now();
        for _ in 0..SIT_AFTER + 5 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        let entity = &companion.entities.tracked[&ID];
        assert!(matches!(entity.kind, Kind::Mob(id) if id == mob));
        // Only a cat sits, and a sheep keeps its white wool.
        assert_eq!((entity.byte(16), entity.byte(12)), (0, 0), "{pet:?}");
        let (grown, height) = mesh(&companion, now);
        assert!(!grown.vertices.is_empty());
        // It comes after its owner as the cat does.
        let away = owner(9.5, 0.5);
        for _ in 0..150 {
            now += TICK;
            companion.update(pet, false, Some(away), Some(&terrain), now);
        }
        assert!(position(&companion).distance(away.feet) <= FOLLOW_TO + 0.1);
        assert_eq!(companion.entities.tracked[&ID].byte(0), 0);

        // Young, it is lower, and its name hangs lower with it.
        for _ in 0..3 {
            now += TICK;
            companion.update(pet, true, Some(away), Some(&terrain), now);
        }
        assert_eq!(companion.entities.tracked[&ID].byte(12), 1);
        let (young, small) = mesh(&companion, now);
        assert_eq!(young.vertices.len(), grown.vertices.len());
        assert!(small < height * 0.9, "{pet:?}: {small} {height}");
        assert!(pet.name_height(true) < pet.name_height(false));
        assert!(
            pet.name_height(true) > small,
            "{pet:?}: {small} {height} {}",
            pet.name_height(true)
        );

        // Another choice is another animal where this one stood.
        let stood = position(&companion);
        now += TICK;
        companion.update(CAT_PET, false, Some(away), Some(&terrain), now);
        assert!(matches!(
            companion.entities.tracked[&ID].kind,
            Kind::Mob(CAT)
        ));
        assert!(position(&companion).distance(stood) < 0.5);
    }
}

/// How far to the side of its owner a pet is.
fn beside(position: DVec3, owner: Owner) -> f64 {
    (position.x - owner.feet.x).hypot(position.z - owner.feet.z)
}

#[test]
fn a_flying_pet_keeps_off_its_owners_head() {
    let terrain = flat();
    for pet in [Pet::Ghast, Pet::Phyg, Pet::FlyingCow] {
        let mut companion = Companion::default();
        let mut now = Instant::now();
        let mut nearest = f64::MAX;
        // The owner stands, runs off, stops dead, walks straight back at it, and stops again:
        // all the while it stays out to their side.
        let mut owner = owner(0.5, 0.5);
        for tick in 0..900 {
            match tick {
                100..=160 => owner.feet.x += 0.3,
                400..=480 => {
                    // Toward wherever the pet is, at a walk.
                    let to = position(&companion) - owner.feet;
                    owner.feet += DVec3::new(to.x, 0., to.z).normalize_or_zero() * 0.2;
                }
                _ => {}
            }
            now += TICK;
            companion.update(pet, false, Some(owner), Some(&terrain), now);
            nearest = nearest.min(beside(position(&companion), owner));
        }
        assert!(nearest > 0.95, "{pet:?} came within {nearest} of its owner");
        let rest = position(&companion);
        assert!((beside(rest, owner) - KEEP).abs() < 0.3, "{pet:?}: {rest}");
        assert!(
            (rest.y - owner.feet.y - HOVER).abs() <= BOB + 0.1,
            "{pet:?}"
        );
    }
}

#[test]
fn the_aethers_animals_are_pets() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    for (pet, mob, boxes) in [
        // A pig or a cow, and four halves of wings.
        (Pet::Phyg, PHYG, 6 + 4),
        (Pet::FlyingCow, FLYING_COW, 9 + 4),
        // A sheep and its wool.
        (Pet::Sheepuff, SHEEPUFF, 6 + 6),
        (Pet::Aerbunny, AERBUNNY, 12),
    ] {
        assert_eq!(Pet::from_key(pet.key()), pet);
        let mut companion = Companion::default();
        let mut now = Instant::now();
        for _ in 0..60 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        let entity = &companion.entities.tracked[&ID];
        assert!(matches!(entity.kind, Kind::Mob(id) if id == mob));
        let (model, height) = mesh(&companion, now);
        assert_eq!(model.vertices.len(), boxes * 24, "{pet:?}");
        // Each is drawn from layers of its own, not from Beta's skins.
        assert!(
            model
                .vertices
                .iter()
                .all(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        );
        let flies = position(&companion).y > 1.5;
        assert_eq!(flies, pet.flies(), "{pet:?}");
        assert!(pet.name_height(false) > height - position(&companion).y as f32 + 1.);
    }
    // The two that fly are mini: narrower than the pig is long, wings and all.
    assert!(Pet::Phyg.size(false).1 < Pet::Pig.size(false).1);
    // The sheepuff and the aerbunny float down, as the chicken does.
    assert!(Pet::Sheepuff.floats() && Pet::Aerbunny.floats() && !Pet::Pig.floats());
    // Each has a sheet, plain when the mod's own is not there.
    let sheets = Sheet::ALL.map(sheet);
    assert!(sheets.iter().all(|s| s.pixels.dimensions() == (64, 64)));
    assert_ne!(sheets[0].key, sheets[1].key);
}

#[test]
fn a_mini_ghast_flies_beside_its_owner() {
    let mut terrain = flat();
    let here = owner(0.5, 0.5);
    assert_eq!(Pet::from_key(Pet::Ghast.key()), Pet::Ghast);
    let fly = |companion: &mut Companion, owner: Owner, terrain: &Terrain, from, ticks| {
        let mut now = from;
        for _ in 0..ticks {
            now += TICK;
            companion.update(Pet::Ghast, false, Some(owner), Some(terrain), now);
        }
        now
    };
    let mut companion = Companion::default();
    let now = fly(&mut companion, here, &terrain, Instant::now(), 100);
    let entity = &companion.entities.tracked[&ID];
    assert!(matches!(entity.kind, Kind::Mob(MINI_GHAST)));
    // It hangs in the air beside its owner's shoulder, bobbing, and never lands.
    let hovering = position(&companion);
    let level = here.feet.y + HOVER;
    assert!((hovering.y - level).abs() <= BOB + 0.1, "{hovering}");
    assert!((beside(hovering, here) - KEEP).abs() < 0.3, "{hovering}");
    let now = fly(&mut companion, here, &terrain, now, 16);
    assert_ne!(position(&companion).y, hovering.y, "it bobs");

    // It is small: Beta's ghast is four and a half blocks across, this well under one.
    let (model, _) = mesh(&companion, now);
    let (low, high) = model
        .vertices
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), v| {
            (l.min(v.position[0]), h.max(v.position[0]))
        });
    assert!(high - low < 1., "{low} {high}");
    assert_eq!(model.vertices.len(), 10 * 24, "a body and nine tentacles");

    // The owner goes off behind a wall three high: it flies after them, over it.
    for z in -6..7 {
        for y in 1..4 {
            set(&mut terrain, IVec3::new(5, y, z), block::GRASS);
        }
    }
    let away = owner(10.5, 0.5);
    let now = fly(&mut companion, away, &terrain, now, 200);
    let reached = position(&companion);
    assert!(
        reached.distance(away.feet + DVec3::Y * HOVER) < 2.6,
        "{reached}"
    );
    assert!((reached.y - level).abs() <= BOB + 0.2, "{reached}");

    // An owner high in the air has it beside them all the same.
    let above = Owner {
        feet: DVec3::new(-10.5, 40., 0.5),
        sneaking: false,
        music: false,
    };
    fly(&mut companion, above, &terrain, now, 3);
    assert!(position(&companion).distance(above.feet) < 4.);
}

#[test]
fn a_chicken_flutters_down() {
    let terrain = flat();
    let fall = |pet| {
        let mut body = Body::new(DVec3::new(0.5, 12., 0.5), owner(0.5, 0.5));
        body.grounded = false;
        let mut ticks = 0;
        while !body.grounded && ticks < 400 {
            body.tick(
                pet,
                false,
                owner(0.5, 0.5),
                &terrain,
                &[],
                &mut Chance::default(),
            );
            ticks += 1;
        }
        assert_eq!(body.position.y, 1.);
        ticks
    };
    assert!(fall(Pet::Chicken) > fall(Pet::Pig) * 2);
}

#[test]
fn the_older_cats_are_looked_for_first() {
    for name in ["1.2.5", "1.6.4", "1.13", "1.13.2"] {
        assert!(classic_version(name), "{name}");
    }
    for name in [
        "b1.7.3",
        "1.1",
        "1.14.4",
        "1.21.5",
        "25w18a",
        "fabric-loader-0.19.3-26.1.2",
    ] {
        assert!(!classic_version(name), "{name}");
    }
}

#[test]
fn every_coat_has_a_texture_of_its_own() {
    let textures = Coat::ALL.map(texture);
    for (i, a) in textures.iter().enumerate() {
        assert_eq!(a.pixels.dimensions(), (64, 64));
        // The face is opaque and has eyes unlike the fur about them.
        assert_eq!(a.pixels.get_pixel(7, 12)[3], 255);
        assert_ne!(a.pixels.get_pixel(5, 12), a.pixels.get_pixel(7, 12));
        for b in &textures[i + 1..] {
            assert_ne!(a.key, b.key);
        }
    }
}

#[test]
fn textures_come_out_of_a_jar() -> Result<()> {
    use std::io::Write;
    let root = std::env::temp_dir().join(format!("oxide-pet-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;
    let png = |width, height| {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([9, 8, 7, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    let jar = root.join("game.jar");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&jar)?);
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        // Release 1.6's place, the one before it, and a sheet that is no cat's.
        (
            "assets/minecraft/textures/entity/cat/black.png",
            png(64, 32),
        ),
        ("mob/ozelot.png", png(128, 64)),
        ("assets/minecraft/textures/entity/cat/red.png", png(64, 64)),
        ("terrain.png", png(16, 16)),
        // The Aether mod's ZIP keeps its own under Jar; one of them here is no sheet.
        ("Jar/aether/mobs/aerbunny.png", png(64, 32)),
        ("Jar/aether/mobs/Mob_FlyingPigWings.png", png(64, 32)),
        ("Jar/aether/mobs/sheepuff.png", png(128, 128)),
    ] {
        writer.start_file(name, options)?;
        writer.write_all(&bytes)?;
    }
    writer.finish()?;
    let pets = root.join("pets");
    let folder = pets.join("cat");
    assert_eq!(import_into(&jar, &pets)?, 4);
    assert!(pets.join("aether/aerbunny.png").is_file());
    assert!(pets.join("aether/Mob_FlyingPigWings.png").is_file());
    assert!(!pets.join("aether/sheepuff.png").exists());
    assert_eq!(std::fs::read(folder.join("black.png"))?, png(64, 32));
    assert!(folder.join("ocelot.png").is_file());
    assert!(!folder.join("red.png").exists());
    assert!(wide_texture(&png(64, 64)).is_err());

    // A Beta jar has no cats, and something that is no archive says so.
    let beta = root.join("beta.jar");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&beta)?);
    writer.start_file("terrain.png", options)?;
    writer.write_all(&png(16, 16))?;
    writer.finish()?;
    assert!(import_into(&beta, &pets).is_err());
    assert!(import_into(&folder.join("black.png"), &pets).is_err());
    std::fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn appears_beside_its_owner_and_comes_after_them() {
    let terrain = flat();
    let mut companion = Companion::default();
    let start = Instant::now();
    let now = run(&mut companion, owner(0.5, 0.5), &terrain, start, 1);
    let first = position(&companion);
    assert_eq!(first.y, 1.);
    assert!(first.distance(DVec3::new(0.5, 1., 0.5)) < 1.5, "{first}");
    let entity = &companion.entities.tracked[&ID];
    assert!(matches!(entity.kind, Kind::Mob(CAT)));
    assert_eq!(entity.byte(18), Coat::Tabby as u8);
    assert_eq!(entity.byte(16), 4, "tamed, on its feet");
    assert_eq!(entity.byte(12), 0);

    // The owner walks off eight blocks: it runs after them, then walks, then stops near.
    let away = owner(8.5, 0.5);
    let now = run(&mut companion, away, &terrain, now, 4);
    assert_eq!(companion.entities.tracked[&ID].byte(0), 8, "it sprints");
    let now = run(&mut companion, away, &terrain, now, 120);
    let near = position(&companion);
    let distance = near.distance(away.feet);
    assert!(distance <= FOLLOW_TO + 0.1 && distance > 0.5, "{distance}");
    assert_eq!(near.y, 1.);
    assert_eq!(companion.entities.tracked[&ID].byte(0), 0);
    // The entity that draws it has caught up with it.
    let (drawn, _) = companion.entities.tracked[&ID].transform(now);
    assert!(drawn.distance(near) < 0.05, "{drawn} {near}");
}

#[test]
fn creeps_beside_a_sneaking_owner() {
    let terrain = flat();
    let mut companion = Companion::default();
    let now = run(&mut companion, owner(0.5, 0.5), &terrain, Instant::now(), 1);
    let sneaking = Owner {
        sneaking: true,
        music: false,
        ..owner(5.5, 0.5)
    };
    run(&mut companion, sneaking, &terrain, now, 3);
    assert_eq!(companion.entities.tracked[&ID].byte(0), 2);
}

#[test]
fn sits_while_its_owner_stays() {
    let terrain = flat();
    let mut companion = Companion::default();
    let here = owner(0.5, 0.5);
    let start = Instant::now();
    let now = run(&mut companion, here, &terrain, start, SIT_AFTER);
    assert_eq!(companion.entities.tracked[&ID].byte(16) & 1, 0);
    // It has a stroll to take first, and sits where that has brought it: never far off.
    let first = position(&companion);
    let now = until_sitting(&mut companion, here, &terrain, now);
    assert!(now.duration_since(start) > TICK * (SIT_AFTER + STROLL_AFTER.0));
    assert_eq!(companion.entities.tracked[&ID].byte(16), 5, "sitting");
    let seat = position(&companion);
    assert!(seat.distance(first) > 0.5, "{first} {seat}");
    assert!(seat.distance(here.feet) < FOLLOW_FROM, "{seat}");
    // There it stays for as long as its owner does.
    let now = run(&mut companion, here, &terrain, now, 1000);
    assert_eq!(companion.entities.tracked[&ID].byte(16), 5, "sitting still");
    assert_eq!(position(&companion), seat);
    run(&mut companion, owner(6.5, 0.5), &terrain, now, 2);
    assert_eq!(companion.entities.tracked[&ID].byte(16), 4, "up again");
    assert!(position(&companion).x > seat.x);
}

/// How far `companion`'s pet got from where it was and from its owner, over `ticks` ticks,
/// and how many strolls it began; with it, when the last tick was. `resting`, it is at no
/// time after its owner.
fn wander(
    companion: &mut Companion,
    pet: Pet,
    owner: Owner,
    terrain: &Terrain,
    (start, ticks): (Instant, u32),
    resting: bool,
) -> (f64, f64, u32, Instant) {
    let from = position(companion);
    let (mut roamed, mut strayed, mut strolls, mut now) = (0_f64, 0_f64, 0, start);
    for _ in 0..ticks {
        let strolled = companion.body.as_ref().unwrap().stroll.is_some();
        now += TICK;
        companion.update(pet, false, Some(owner), Some(terrain), now);
        let body = companion.body.as_ref().unwrap();
        assert!(
            !resting || body.gait == Gait::Rest,
            "{pet:?} is after its owner"
        );
        strolls += u32::from(body.stroll.is_some() && !strolled);
        // Across the ground: one in the air bobs where it is.
        roamed = roamed.max(beside(
            body.position,
            Owner {
                feet: from,
                ..owner
            },
        ));
        strayed = strayed.max(beside(body.position, owner));
    }
    (roamed, strayed, strolls, now)
}

#[test]
fn strolls_beside_an_owner_who_stays_and_then_settles() {
    let terrain = flat();
    for pet in [
        CAT_PET,
        Pet::Pig,
        Pet::Chicken,
        Pet::Rabbit(Fur::Brown),
        Pet::Enderman,
        Pet::Ghast,
        Pet::Parrot(Plumage::ALL[0]),
    ] {
        let mut companion = Companion::default();
        let here = owner(0.5, 0.5);
        let mut now = Instant::now();
        // It appears, and one that flies finds its place.
        for _ in 0..60 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        // No stroll yet: it has only just appeared.
        let (roamed, _, strolls, now) =
            wander(&mut companion, pet, here, &terrain, (now, 100), true);
        assert_eq!(strolls, 0, "{pet:?}");
        assert!(roamed < 0.5, "{pet:?} went {roamed}");
        // Then a stroll, near its owner all the while, and no more after that.
        let (roamed, strayed, strolls, now) =
            wander(&mut companion, pet, here, &terrain, (now, 600), true);
        assert_eq!(strolls, 1, "{pet:?}");
        assert!(roamed > 0.75, "{pet:?} went {roamed}");
        assert!(strayed < FOLLOW_FROM, "{pet:?} strayed {strayed}");
        let (roamed, _, strolls, now) =
            wander(&mut companion, pet, here, &terrain, (now, 800), true);
        assert_eq!(strolls, 0, "{pet:?}");
        // One on the ground stays where it is; one in the air only bobs.
        assert!(roamed < 0.5, "{pet:?} went {roamed}");

        // Its owner walks off and stops: it comes after them, and has its strolls again,
        // one to three of them.
        let there = owner(8.5, 0.5);
        let (_, _, early, now) = wander(&mut companion, pet, there, &terrain, (now, 150), false);
        assert!(beside(position(&companion), there) < FOLLOW_FROM, "{pet:?}");
        let (_, strayed, strolls, now) =
            wander(&mut companion, pet, there, &terrain, (now, 1300), true);
        assert!((1..=3).contains(&(early + strolls)), "{pet:?}: {strolls}");
        assert!(strayed < FOLLOW_FROM, "{pet:?} strayed {strayed}");
        let (roamed, _, strolls, _) =
            wander(&mut companion, pet, there, &terrain, (now, 600), true);
        assert_eq!(strolls, 0, "{pet:?}");
        assert!(roamed < 0.5, "{pet:?} went {roamed}");
        if !pet.flies() {
            assert_eq!(position(&companion).y, 1., "{pet:?}");
        }
    }
}

#[test]
fn a_stroll_keeps_to_the_floor_it_is_on() {
    // A platform five across over nothing, with a wall along one side and water along
    // another: wherever it strolls, it stays up there, dry.
    let mut terrain = flat();
    for x in -8..9_i32 {
        for z in -8..9_i32 {
            if x.abs() > 2 || z.abs() > 2 {
                set(&mut terrain, IVec3::new(x, 0, z), block::AIR);
            }
        }
    }
    for z in -2..3 {
        set(&mut terrain, IVec3::new(-2, 1, z), block::GRASS);
        set(&mut terrain, IVec3::new(2, 0, z), block::WATER_STILL);
    }
    for pet in [CAT_PET, Pet::Rabbit(Fur::Brown), Pet::Sheep] {
        let mut companion = Companion::default();
        let here = owner(0.5, 0.5);
        let mut now = Instant::now();
        let mut strolls = 0;
        for round in 0..8 {
            // Each time its owner steps aside and back, it has strolls to take again.
            let aside = Owner {
                feet: DVec3::new(0.5, 1., if round % 2 == 0 { -0.5 } else { 1.5 }),
                ..here
            };
            for _ in 0..3 {
                now += TICK;
                companion.update(pet, false, Some(aside), Some(&terrain), now);
            }
            let body = companion.body.as_mut().unwrap();
            (body.strolls, body.idle) = (3, 0);
            for _ in 0..500 {
                let strolled = companion.body.as_ref().unwrap().stroll.is_some();
                now += TICK;
                companion.update(pet, false, Some(here), Some(&terrain), now);
                let body = companion.body.as_ref().unwrap();
                strolls += u32::from(body.stroll.is_some() && !strolled);
                let at = body.position;
                // A rabbit's hop takes it no higher than a hop does.
                assert!((1. ..1.5).contains(&at.y), "{pet:?} left the floor at {at}");
                assert!(pet.hops() || at.y == 1., "{pet:?} left the floor at {at}");
                assert!(
                    at.x > -1. && at.x < 2. && at.z.abs() < 3.,
                    "{pet:?} at {at}"
                );
            }
        }
        assert!(strolls > 4, "{pet:?} took {strolls} strolls");
    }
}

#[test]
fn looks_at_a_mob_nearby_now_and_then() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    // Whether the pet's look is on what `yaw` and `pitch` are, near enough.
    let facing = |body: &Body, to: DVec3| {
        shortest_turn(body.yaw, yaw_toward(to)).abs() < 0.05
            && (body.pitch + to.y.atan2(to.x.hypot(to.z)) as f32).abs() < 0.05
    };
    for pet in [CAT_PET, Pet::Cow, Pet::Ghast] {
        let (_, height) = pet.size(false);
        let eyes = |body: &Body| body.position + DVec3::Y * height * 0.8;
        // A zombie's eyes four blocks off, and those of something too far away to see.
        let zombie = DVec3::new(0.5, 2.6, 4.5);
        let far = DVec3::new(30.5, 2.6, 0.5);
        let mut companion = Companion {
            sights: vec![(7, zombie), (8, far)],
            ..Companion::default()
        };
        let mut now = Instant::now();
        let (mut owner_ticks, mut zombie_ticks, mut away_ticks) = (0, 0, 0);
        let (mut met, mut watched) = (false, false);
        for tick in 0..3000 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
            let body = companion.body.as_ref().unwrap();
            if body.stroll.is_some() {
                continue;
            }
            match body.gaze {
                Gaze::Owner => {
                    owner_ticks += 1;
                    // Its owner first, for a while.
                    assert!(tick >= WATCH_FIRST || (zombie_ticks, away_ticks) == (0, 0));
                    let to = here.feet + DVec3::Y * 1.62 - eyes(body);
                    met |= pet.flies() || facing(body, to);
                }
                Gaze::Other(id) => {
                    assert_eq!(id, 7, "{pet:?} looks at what is out of sight");
                    zombie_ticks += 1;
                    watched |= pet.flies() || facing(body, zombie - eyes(body));
                }
                Gaze::Away(yaw) => {
                    away_ticks += 1;
                    assert!(pet.flies() || body.pitch.abs() < 0.7);
                    let _ = yaw;
                }
            }
        }
        assert!(owner_ticks > 600, "{pet:?}: {owner_ticks}");
        assert!(zombie_ticks > 200, "{pet:?}: {zombie_ticks}");
        assert!(away_ticks > 60, "{pet:?}: {away_ticks}");
        assert!(met && watched, "{pet:?}: {met} {watched}");
        // The entity that draws it looks where it does.
        let body = companion.body.as_ref().unwrap();
        let (_, drawn) = companion.entities.tracked[&ID].transform(now);
        assert!(shortest_turn(drawn, body.yaw).abs() < 0.2, "{pet:?}");

        // With nobody about it still looks away from its owner at times, at nothing; and
        // one it was looking at who goes is looked at no longer.
        companion.sights.clear();
        let mut away_ticks = 0;
        for _ in 0..2000 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
            let body = companion.body.as_ref().unwrap();
            assert!(!matches!(body.gaze, Gaze::Other(_)), "{pet:?}");
            away_ticks += u32::from(matches!(body.gaze, Gaze::Away(_)));
        }
        assert!(away_ticks > 60, "{pet:?}: {away_ticks}");
    }
}

#[test]
fn the_mobs_and_players_about_are_what_it_may_look_at() {
    let now = Instant::now();
    let mut entities = Entities::default();
    let spawn = |id, kind, x: f64| Update::Spawn {
        id,
        kind,
        position: DVec3::new(x, 1., 0.5),
        yaw: 0.,
        pitch: 0.,
        metadata: Metadata::new(),
    };
    for update in [
        spawn(2, Kind::Mob(90), 3.5),
        spawn(3, Kind::Player("Steve".into()), -4.5),
        // Not a dropped item, nor a pig a long way off, nor the player's own entity.
        spawn(
            4,
            Kind::Item {
                id: 1,
                damage: 0,
                count: 1,
            },
            1.5,
        ),
        spawn(5, Kind::Mob(90), 40.5),
        spawn(6, Kind::Player("Owner".into()), 0.5),
    ] {
        entities.apply(update, now).unwrap();
    }
    entities.own_id = Some(6);
    let seen = sights(&entities, DVec3::new(0.5, 1., 0.5), now);
    let ids: Vec<i32> = seen.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [2, 3]);
    // Their eyes: most of the way up a pig's 0.9 and a player's 1.8.
    assert!((seen[0].1 - DVec3::new(3.5, 1.765, 0.5)).length() < 1e-6);
    assert!((seen[1].1 - DVec3::new(-4.5, 2.53, 0.5)).length() < 1e-6);
}

#[test]
fn appears_beside_an_owner_who_left_it_behind() {
    let terrain = flat();
    let mut companion = Companion::default();
    let now = run(
        &mut companion,
        owner(-10.5, 0.5),
        &terrain,
        Instant::now(),
        1,
    );
    let far = owner(10.5, 0.5);
    let now = run(&mut companion, far, &terrain, now, 1);
    assert!(position(&companion).distance(far.feet) < 1.5);
    // It is a new entity there, not the old one sliding across.
    let (drawn, _) = companion.entities.tracked[&ID].transform(now);
    assert!(drawn.distance(far.feet) < 1.5, "{drawn}");

    // An owner up in the air has nowhere beside them: it stays, and runs along below.
    let above = Owner {
        feet: DVec3::new(-10.5, 30., 0.5),
        sneaking: false,
        music: false,
    };
    let before = position(&companion);
    run(&mut companion, above, &terrain, now, 20);
    let after = position(&companion);
    assert_eq!(after.y, 1.);
    assert!(after.x < before.x - 2., "{before} {after}");
}

#[test]
fn jumps_a_block_and_walks_up_a_slab() {
    for (id, top) in [(block::GRASS, 2.), (block::SLAB, 1.5)] {
        let mut terrain = flat();
        // A wall across its way, and the ground beyond as high.
        for x in 3..12 {
            for z in -4..5 {
                set(&mut terrain, IVec3::new(x, 1, z), id);
            }
        }
        let mut companion = Companion::default();
        let now = run(&mut companion, owner(0.5, 0.5), &terrain, Instant::now(), 1);
        let beyond = Owner {
            feet: DVec3::new(8.5, top, 0.5),
            sneaking: false,
            music: false,
        };
        run(&mut companion, beyond, &terrain, now, 80);
        let reached = position(&companion);
        assert!((reached.y - top).abs() < 1e-6, "{id}: {reached}");
        assert!(
            reached.distance(beyond.feet) <= FOLLOW_TO + 0.1,
            "{reached}"
        );
    }
}

#[test]
fn swims() {
    let mut terrain = flat();
    // A pool three deep and wide, floored, between it and its owner.
    for x in 3..7 {
        for z in -3..4 {
            set(&mut terrain, IVec3::new(x, 0, z), block::WATER_STILL);
        }
    }
    let mut companion = Companion::default();
    let now = run(&mut companion, owner(0.5, 0.5), &terrain, Instant::now(), 1);
    let across = owner(10.5, 0.5);
    run(&mut companion, across, &terrain, now, 200);
    let reached = position(&companion);
    assert!(
        reached.distance(across.feet) <= FOLLOW_TO + 0.1,
        "{reached}"
    );
}

#[test]
fn there_is_no_pet_without_a_choice_an_owner_or_a_world() {
    let terrain = flat();
    let mut companion = Companion::default();
    let here = owner(0.5, 0.5);
    let now = run(&mut companion, here, &terrain, Instant::now(), 2);
    assert_eq!(companion.entities.tracked.len(), 1);
    companion.update(Pet::None, false, Some(here), Some(&terrain), now);
    assert!(companion.entities.tracked.is_empty());
    run(&mut companion, here, &terrain, now, 2);
    companion.update(CAT_PET, false, None, Some(&terrain), now);
    assert!(companion.entities.tracked.is_empty());
    companion.update(CAT_PET, false, Some(here), None, now);
    assert!(companion.entities.tracked.is_empty());
    // Where the world has not arrived, it waits to appear.
    let nowhere = owner(500.5, 0.5);
    run(&mut companion, nowhere, &terrain, now, 2);
    assert!(companion.entities.tracked.is_empty());
}

/// The mesh of the pet as it stands in `companion`, and its height.
fn mesh(companion: &Companion, now: Instant) -> (crate::mesh::Mesh, f32) {
    let mesh = crate::entity_mesh::build_world_appearance(
        &companion.entities,
        now,
        0.,
        None,
        DVec3::ZERO,
        glam::Vec3::NEG_Z,
        None,
    );
    let top = mesh
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MIN, f32::max);
    (mesh, top - 1.)
}

#[test]
fn is_drawn_as_the_ocelot_model() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let mut companion = Companion::default();
    let now = run(&mut companion, here, &terrain, Instant::now(), 2);
    let (standing, height) = mesh(&companion, now);
    // Eleven boxes: the head's four, the body, the tail's two and four legs.
    assert_eq!(standing.vertices.len(), 11 * 24);
    assert!(
        standing
            .vertices
            .iter()
            .all(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
    );
    // The sheet is 64 by 32 on a square layer: its rows fill the whole height.
    let (low, high) = standing
        .vertices
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), v| {
            (low.min(v.uv[1]), high.max(v.uv[1]))
        });
    assert!(low >= 0. && high <= 1. && high > 0.8, "{low} {high}");
    // The ears' tips are 12 pixels up a model drawn at four fifths: 0.6 of a block.
    assert!((height - 12. / 16. * 0.8).abs() < 0.02, "{height}");
    let lowest = standing
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MAX, f32::min);
    assert!(
        (lowest - 1.).abs() < 0.02,
        "its paws are on the ground: {lowest}"
    );

    // Sitting, its body rears up; young, it is smaller with a head large for it.
    let now = until_sitting(&mut companion, here, &terrain, now);
    let (sitting, sat) = mesh(&companion, now);
    assert_eq!(sitting.vertices.len(), standing.vertices.len());
    assert!(sat > height + 0.05, "{sat} {height}");
    let mut young = Companion::default();
    let mut then = now;
    for _ in 0..2 {
        then += TICK;
        young.update(CAT_PET, true, Some(here), Some(&terrain), then);
    }
    assert_eq!(young.entities.tracked[&ID].byte(12), 1);
    let (_, small) = mesh(&young, then);
    assert!(
        small < height * 0.75 && small > height * 0.5,
        "{small} {height}"
    );
}

#[test]
fn the_dragons_are_pets() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let mut tiles = Vec::new();
    for (pet, mob) in [
        (Pet::EnderDragon, ENDER_DRAGON),
        (Pet::RedDragon, RED_DRAGON),
    ] {
        assert_eq!(Pet::from_key(pet.key()), pet);
        assert!(pet.flies() && !pet.floats());
        let mut companion = Companion::default();
        let mut now = Instant::now();
        // While it still looks at its owner: turning to look elsewhere, it banks.
        for _ in 0..WATCH_FIRST - 5 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        let entity = &companion.entities.tracked[&ID];
        assert!(matches!(entity.kind, Kind::Mob(id) if id == mob));
        // Its ticks have left it a trail to curve its neck and tail along.
        assert!(entity.mob_animation.dragon().is_some());
        // It keeps beside its owner's shoulder, as the ghast does.
        let rest = position(&companion);
        assert!((rest.y - here.feet.y - HOVER).abs() <= BOB + 0.1, "{pet:?}");
        let (model, top) = mesh(&companion, now);
        // ModelDragon's 61 boxes, drawn from layers of its own.
        assert!(model.vertices.len() > 61 * 24, "{pet:?}");
        assert!(
            model
                .vertices
                .iter()
                .all(|v| v.mode == 15. && v.tile >= crate::emote::model::layers::FIRST)
        );
        // Mini: about two blocks from wing to wing, and its name clear of its back.
        let reach = |axis: usize| {
            let at = model.vertices.iter().map(|v| v.position[axis]);
            at.clone().fold(f32::MIN, f32::max) - at.fold(f32::MAX, f32::min)
        };
        let widest = reach(0).max(reach(2));
        assert!((1.2..2.8).contains(&widest), "{pet:?} is {widest} across");
        assert!(pet.name_height(false) > top - rest.y as f32 + 1.);
        tiles.push(model.vertices[0].tile);
    }
    // The red dragon is drawn from textures of its own.
    assert_ne!(tiles[0], tiles[1]);
    // A young one is smaller, and its name sits lower.
    assert!(dragon::SCALE.1 < dragon::SCALE.0);
    assert!(Pet::RedDragon.name_height(true) < Pet::RedDragon.name_height(false));
}

#[test]
fn dragons_textures_come_out_of_a_minecraft_jar() {
    use std::io::Write;
    let sheet = |side: u32| {
        let image = image::RgbaImage::from_pixel(side, side, image::Rgba([9, 9, 9, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    let home = std::env::temp_dir().join(format!("oxide-pet-dragon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    // Release 1.6 and later keep them under assets; 1.0 to 1.5 under mob, by other names.
    for (name, files) in [
        (
            "new.jar",
            [
                "assets/minecraft/textures/entity/enderdragon/dragon.png",
                "assets/minecraft/textures/entity/enderdragon/dragon_eyes.png",
            ],
        ),
        (
            "old.jar",
            [
                "mob/enderdragon/ender.png",
                "mob/enderdragon/ender_eyes.png",
            ],
        ),
    ] {
        let jar = home.join(name);
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        for file in files {
            writer
                .start_file(file, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(&sheet(256)).unwrap();
        }
        // A texture that is not a dragon's sheet is not taken for one.
        writer
            .start_file(
                "assets/minecraft/textures/entity/cat/black.png",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(&sheet(256)).unwrap();
        writer.finish().unwrap();
        let pets = home.join(name).with_extension("pets");
        assert_eq!(import_into(&jar, &pets).unwrap(), 2, "{name}");
        for file in dragon::FILES {
            assert_eq!(
                std::fs::read(pets.join("dragon").join(file)).unwrap(),
                sheet(256)
            );
        }
        assert!(!pets.join("cat").exists());
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_rabbits_are_pets() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    for (index, fur) in Fur::ALL.into_iter().enumerate() {
        let pet = Pet::Rabbit(fur);
        assert_eq!(Pet::from_key(pet.key()), pet);
        assert!(pet.hops() && !pet.flies() && !pet.floats());
        for young in [false, true] {
            let mut companion = Companion::default();
            let mut now = Instant::now();
            for _ in 0..40 {
                now += TICK;
                companion.update(pet, young, Some(here), Some(&terrain), now);
            }
            let entity = &companion.entities.tracked[&ID];
            assert!(matches!(entity.kind, Kind::Mob(RABBIT)));
            assert_eq!(usize::from(entity.byte(18)), index);
            assert_eq!(entity.byte(12) != 0, young);
            // It stands on the ground beside its owner.
            assert!((position(&companion).y - 1.).abs() < 1e-6, "{fur:?}");
            // ModelRabbit's twelve boxes, drawn from its fur's half of a layer.
            let (model, top) = mesh(&companion, now);
            assert_eq!(model.vertices.len(), 12 * 24, "{fur:?}");
            let lower = index % 2 == 1;
            for vertex in &model.vertices {
                assert!(vertex.mode == 15. && vertex.tile >= crate::emote::model::layers::FIRST);
                assert_eq!(vertex.uv[1] > 0.5, lower, "{fur:?} at {:?}", vertex.uv);
            }
            // Its ears are 17 pixels up, less the tilt of a head that looks up at its owner;
            // a young one's head sits five pixels lower.
            let ears = if young { 0.6..0.8 } else { 0.9..1.1 };
            assert!(ears.contains(&top), "{fur:?} is {top} tall");
            assert!(pet.name_height(young) > top + 0.3);
        }
    }
    assert_eq!(Pet::Rabbit(Fur::Killer).label(), "Killer Bunny");
    assert_eq!(Pet::from_key("rabbit_salt"), Pet::Rabbit(Fur::Salt));
}

#[test]
fn a_rabbit_goes_in_hops_and_keeps_up() {
    let terrain = flat();
    let pet = Pet::Rabbit(Fur::Brown);
    // Beside an owner who walks, and one who sprints.
    for (pace, reach) in [(0.216, 6.), (0.28, 9.)] {
        let mut companion = Companion::default();
        let mut now = Instant::now();
        // Well inside the world the test has: at its edge a pet appears beside its owner.
        let mut here = owner(-10.5, 0.5);
        for _ in 0..20 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        let (mut hops, mut aloft, mut was_up, mut furthest) = (0, 0, false, 0_f64);
        let mut last = position(&companion);
        for _ in 0..120 {
            here.feet.x += pace;
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
            let at = position(&companion);
            let up = at.y > 1.001;
            hops += u32::from(up && !was_up);
            aloft += u32::from(up);
            was_up = up;
            furthest = furthest.max((here.feet - at).length());
            // It gets there by hopping, never by appearing there.
            assert!(
                (at - last).length() < 1.,
                "{pace}: from {last} to {at}, its owner at {}",
                here.feet
            );
            // A hop, not a leap: it does not rise half a block.
            assert!(at.y < 1.6, "{pace}: {}", at.y);
            last = at;
        }
        assert!(hops >= 8, "{pace}: {hops} hops");
        assert!(aloft >= 60, "{pace}: {aloft} ticks in the air");
        assert!(furthest < reach, "{pace}: {furthest} behind");
        // Its entity is in the air with it, for its legs to stretch.
        let entity = &companion.entities.tracked[&ID];
        assert!(entity.mob_animation.hop(1.) >= 0.);
    }
    // Its owner stopped, it comes up to them and then keeps to the ground.
    let mut companion = Companion::default();
    let here = owner(0.5, 0.5);
    let mut now = Instant::now();
    for _ in 0..100 {
        now += TICK;
        companion.update(pet, false, Some(here), Some(&terrain), now);
    }
    let rest = position(&companion);
    for _ in 0..40 {
        now += TICK;
        companion.update(pet, false, Some(here), Some(&terrain), now);
        assert_eq!(position(&companion), rest);
    }
    assert!((rest.y - 1.).abs() < 1e-6);
}

#[test]
fn a_rabbit_leaps_up_a_block() {
    let mut terrain = flat();
    // A wall a block high across its way, and its owner on the far side of it, up on it.
    for z in -4..=4 {
        for x in 4..=12 {
            set(&mut terrain, IVec3::new(x, 1, z), block::STONE);
        }
    }
    let pet = Pet::Rabbit(Fur::White);
    let mut companion = Companion::default();
    let mut now = Instant::now();
    let start = owner(0.5, 0.5);
    for _ in 0..20 {
        now += TICK;
        companion.update(pet, false, Some(start), Some(&terrain), now);
    }
    let above = Owner {
        feet: DVec3::new(8.5, 2., 0.5),
        sneaking: false,
        music: false,
    };
    let mut hopped = false;
    for _ in 0..80 {
        now += TICK;
        companion.update(pet, false, Some(above), Some(&terrain), now);
        let at = position(&companion);
        hopped |= at.y > 1.1 && at.x < 4.5;
    }
    let at = position(&companion);
    assert!(hopped, "it left the ground on its way");
    assert!((at.y - 2.).abs() < 1e-6 && at.x > 4., "it is at {at}");
}

#[test]
fn rabbits_textures_come_out_of_a_minecraft_jar() {
    use std::io::Write;
    let sheet = |width: u32, height: u32| {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([9, 9, 9, 255]));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    let home = std::env::temp_dir().join(format!("oxide-pet-rabbit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let jar = home.join("1.8.9.jar");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    for fur in Fur::ALL {
        let name = format!("assets/minecraft/textures/entity/rabbit/{}", fur.file());
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        // One is not a rabbit's sheet, and is left where it is.
        let bytes = if fur == Fur::Gold {
            sheet(64, 64)
        } else {
            sheet(64, 32)
        };
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
    let pets = home.join("pets");
    assert_eq!(import_into(&jar, &pets).unwrap(), 7);
    for fur in Fur::ALL {
        let copied = pets.join("rabbit").join(fur.file());
        assert_eq!(copied.is_file(), fur != Fur::Gold, "{fur:?}");
    }
    assert!(!pets.join("cat").exists() && !pets.join("dragon").exists());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn herobrine_and_the_enderman_are_pets() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let extent = |model: &crate::mesh::Mesh, vertices: std::ops::Range<usize>, axis: usize| {
        let at = model.vertices[vertices].iter().map(|v| v.position[axis]);
        (
            at.clone().fold(f32::MAX, f32::min),
            at.fold(f32::MIN, f32::max),
        )
    };
    let stand = |pet: Pet, young: bool| {
        let mut companion = Companion::default();
        let mut now = Instant::now();
        for _ in 0..40 {
            now += TICK;
            companion.update(pet, young, Some(here), Some(&terrain), now);
        }
        // It walks, and stands on the ground beside its owner.
        assert!((position(&companion).y - 1.).abs() < 1e-6, "{pet:?}");
        let (model, top) = mesh(&companion, now);
        (companion, model, top)
    };

    // The mini Herobrine: the player's model, head and headwear, torso, and two arms and two
    // legs, half a player's 1.8 blocks high. Without its skin it wears the default one.
    let pet = Pet::Herobrine;
    assert_eq!(Pet::from_key(pet.key()), pet);
    assert!(!pet.flies() && !pet.hops() && !pet.floats());
    let (companion, grown, top) = stand(pet, false);
    assert!(matches!(
        companion.entities.tracked[&ID].kind,
        Kind::Mob(HEROBRINE)
    ));
    assert_eq!(grown.vertices.len(), 7 * 24);
    assert!(grown.vertices.iter().all(|v| v.mode == 3.));
    // 0.9375 of a block, and a little more for a head tilted up at its owner.
    assert!((0.93..1.).contains(&top), "{top}");
    assert!(pet.name_height(false) > top);

    // The baby: the same boxes, its body half the size and its head nearly as large as before,
    // sitting on the body.
    let (_, baby, baby_top) = stand(pet, true);
    assert_eq!(baby.vertices.len(), grown.vertices.len());
    let (body, head) = upright::BABY;
    // An edge of a box is as long as the box is large, however it is turned.
    let edge = |model: &crate::mesh::Mesh, first: usize| {
        let at = |i: usize| glam::Vec3::from_array(model.vertices[i].position);
        (at(first) - at(first + 2)).length()
    };
    let (head_part, body_part) = (0..24, 48..72);
    let head_ratio = edge(&baby, head_part.start) / edge(&grown, head_part.start);
    let body_ratio = edge(&baby, body_part.start) / edge(&grown, body_part.start);
    assert!((head_ratio - head).abs() < 1e-3, "head {head_ratio}");
    assert!((body_ratio - body).abs() < 1e-3, "body {body_ratio}");
    // The head turns about the middle of its underside, which is its fourth face: that is at
    // the top of the torso, neither sunk into it nor afloat, however the head is tilted.
    let underside = &baby.vertices[head_part.start + 12..head_part.start + 16];
    let neck = underside.iter().map(|v| v.position[1]).sum::<f32>() / 4. - 1.;
    let shoulders = extent(&baby, body_part, 1).1 - 1.;
    assert!((neck - shoulders).abs() < 0.01, "{neck} over {shoulders}");
    assert!(baby_top < top * 0.75 && baby_top > top * 0.5, "{baby_top}");
    assert!(pet.name_height(true) > baby_top);

    // The mini enderman: its head, its jaw, its body and four long limbs, and its eyes again
    // over the head, unlit. Half an enderman's 2.9 blocks.
    let pet = Pet::Enderman;
    assert_eq!(Pet::from_key(pet.key()), pet);
    let (companion, grown, top) = stand(pet, false);
    assert!(matches!(
        companion.entities.tracked[&ID].kind,
        Kind::Mob(ENDERMAN)
    ));
    assert_eq!(grown.vertices.len(), 8 * 24);
    let glowing: Vec<_> = grown.vertices.iter().filter(|v| v.mode == 44.).collect();
    assert_eq!(glowing.len(), 24);
    // Its skin is the upper half of its layer and its eyes the lower.
    assert!(glowing.iter().all(|v| v.uv[1] >= 0.5 && v.tint == [1.; 3]));
    assert!(
        grown
            .vertices
            .iter()
            .filter(|v| v.mode == 15.)
            .all(|v| v.uv[1] <= 0.5 && v.tile >= crate::emote::model::layers::FIRST)
    );
    assert!((top - 1.4).abs() < 0.06, "{top}");
    assert!(pet.name_height(false) > top);
    let (_, _, young_top) = stand(pet, true);
    assert!((young_top / top - 0.6).abs() < 0.05, "{young_top}");
}

#[test]
fn the_parrots_are_pets_that_fly() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    for (index, plumage) in Plumage::ALL.into_iter().enumerate() {
        let pet = Pet::Parrot(plumage);
        assert_eq!(Pet::from_key(pet.key()), pet);
        assert!(pet.flies() && pet.dances() && !pet.hops());
        let mut companion = Companion::default();
        let mut now = Instant::now();
        for _ in 0..80 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        let entity = &companion.entities.tracked[&ID];
        assert!(matches!(entity.kind, Kind::Mob(PARROT)));
        assert_eq!(usize::from(entity.byte(18)), index);
        // With no music it keeps beside its owner's shoulder, in the air, and does not dance.
        assert_eq!(entity.byte(16), 0);
        let rest = position(&companion);
        assert!(
            (rest.y - here.feet.y - HOVER).abs() <= BOB + 0.1,
            "{plumage:?}"
        );
        // ModelParrot's eleven boxes, its crest two flat sides, from its corner of a layer.
        let (model, _) = mesh(&companion, now);
        assert_eq!(model.vertices.len(), 10 * 24 + 2 * 4, "{plumage:?}");
        let (_, corner) = parrot::texture(plumage);
        let [left, top] = corner.map(|c| f32::from(c) / 64.);
        for vertex in &model.vertices {
            assert!(vertex.mode == 15. && vertex.tile >= crate::emote::model::layers::FIRST);
            let [u, v] = vertex.uv;
            assert!(
                u >= left && u <= left + 0.5 && v >= top && v <= top + 0.5,
                "{plumage:?} at {:?}",
                vertex.uv
            );
        }
    }
}

#[test]
fn a_parrot_comes_down_and_dances_while_there_is_music() {
    let terrain = flat();
    let pet = Pet::Parrot(Plumage::Red);
    let quiet = owner(0.5, 0.5);
    let music = Owner {
        music: true,
        ..quiet
    };
    let mut companion = Companion::default();
    let mut now = Instant::now();
    let mut run = |companion: &mut Companion, owner: Owner, ticks: u32| {
        for _ in 0..ticks {
            now += TICK;
            companion.update(pet, false, Some(owner), Some(&terrain), now);
        }
        now
    };
    let dancing = |companion: &Companion| companion.entities.tracked[&ID].byte(16) == 1;
    // In the quiet it hovers by its owner's shoulder.
    run(&mut companion, quiet, 100);
    assert!(!dancing(&companion));
    assert!(position(&companion).y > quiet.feet.y + 1.);
    // The music starts: it comes down to the ground beside them and dances there.
    run(&mut companion, music, 160);
    assert!(dancing(&companion));
    let down = position(&companion);
    assert!((down.y - quiet.feet.y).abs() < 0.05, "it is at {down}");
    let beside = (down.x - quiet.feet.x).hypot(down.z - quiet.feet.z);
    assert!((1. ..3.5).contains(&beside), "it is {beside} away");
    // Dancing, its head, body, wings and tail are moved about, as they are not at rest.
    let at = run(&mut companion, music, 1);
    let (first, _) = mesh(&companion, at);
    let at = run(&mut companion, music, 1);
    let (second, _) = mesh(&companion, at);
    assert_eq!(first.vertices.len(), second.vertices.len());
    assert!(
        first
            .vertices
            .iter()
            .zip(&second.vertices)
            .any(|(a, b)| a.position != b.position)
    );
    // Its owner walks off: it stops dancing and flies after them, up at their shoulder again.
    let mut away = music;
    for _ in 0..60 {
        away.feet.x += 0.2;
        run(&mut companion, away, 1);
    }
    assert!(!dancing(&companion));
    assert!(position(&companion).y > away.feet.y + 0.6);
    // They stop and the music is still playing: it comes down and dances again; when the
    // music ends it goes back up.
    run(&mut companion, away, 200);
    assert!(dancing(&companion));
    let quiet_again = Owner {
        music: false,
        ..away
    };
    run(&mut companion, quiet_again, 120);
    assert!(!dancing(&companion));
    assert!(position(&companion).y > away.feet.y + 1.);
    // The others do not dance, whatever plays.
    let mut ghast = Companion::default();
    for _ in 0..100 {
        now += TICK;
        ghast.update(Pet::Ghast, false, Some(music), Some(&terrain), now);
    }
    assert_eq!(ghast.entities.tracked[&ID].byte(16), 0);
    assert!(position(&ghast).y > music.feet.y + 1.);
}

#[test]
fn the_mini_player_wears_its_owners_skin_and_plays_their_emote_with_them() {
    use crate::emote::{Clip, Playing};
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let pet = Pet::MiniPlayer;
    assert_eq!(Pet::from_key(pet.key()), pet);
    assert_eq!(pet.label(), "Mini Me");
    assert!(!pet.flies() && !pet.hops() && !pet.floats() && !pet.dances());
    let mut companion = Companion::default();
    let mut now = Instant::now();
    for _ in 0..40 {
        now += TICK;
        companion.update(pet, false, Some(here), Some(&terrain), now);
    }
    assert!(matches!(
        companion.entities.tracked[&ID].kind,
        Kind::Mob(MINI_PLAYER)
    ));
    // The player's model, half a player's height, standing on the ground by its owner.
    assert!((position(&companion).y - 1.).abs() < 1e-6);
    let (plain, top) = mesh(&companion, now);
    assert_eq!(plain.vertices.len(), 7 * 24);
    assert!((0.93..1.).contains(&top), "{top}");
    assert!(pet.name_height(false) > top);
    // Before the game has its owner's skin it wears the default one.
    assert!(upright::owner_look().is_none());
    assert!(plain.vertices.iter().all(|v| v.mode == 3.));
    // With it, every face is drawn from the layer its owner's own skin is drawn from.
    upright::set_owner_look(Some(crate::player_appearance::Look {
        layer: 6,
        cape: false,
        modern: true,
        slim: false,
    }));
    let (skinned, _) = mesh(&companion, now);
    assert!(skinned.vertices.len() >= plain.vertices.len());
    assert!(
        skinned
            .vertices
            .iter()
            .all(|v| v.mode == 15. && v.tile == 6)
    );

    // Its owner plays an emote: it plays the same one, begun at the same moment.
    let clip = Arc::new(
        Clip::parse(
            "wave",
            r#"{"format": 1, "length": 40, "fade_in": 4, "bones": {
                "right_arm": {"rot": [{"t": 0, "v": [-170, 0, 0]}, {"t": 20, "v": [-170, 0, 40]}]},
                "root": {"pos": [{"t": 0, "v": [0, 3, 0]}]}
            }}"#,
        )
        .unwrap(),
    );
    let started = now;
    let playing = Playing::new(clip.clone(), started);
    companion.mirror_emote(pet, Some(&playing));
    let mirrored = companion.entities.tracked[&ID]
        .emote
        .clone()
        .expect("the mini player plays it");
    assert!(Arc::ptr_eq(&mirrored.clip, &clip));
    // In time with them: at any moment the two are at the same place in it, to the bit.
    for ticks in [0, 3, 10, 25] {
        let at = started + TICK * ticks;
        let (ours, theirs) = (mirrored.pose(at), playing.pose(at));
        assert_eq!(ours.weight, theirs.weight, "{ticks}");
        for bone in [
            crate::emote::Bone::RightArm,
            crate::emote::Bone::Head,
            crate::emote::Bone::Torso,
        ] {
            assert_eq!(ours.bone(bone).rot, theirs.bone(bone).rot, "{ticks}");
        }
    }
    // And it is drawn playing it: its arm is up, where at rest it hangs.
    let at = started + TICK * 10;
    let (waving, _) = mesh(&companion, at);
    assert_eq!(waving.vertices.len(), skinned.vertices.len());
    assert!(
        waving
            .vertices
            .iter()
            .zip(&skinned.vertices)
            .any(|(a, b)| (a.position[1] - b.position[1]).abs() > 0.1)
    );
    // The frames after carry it on: the game hands the emote over each frame.
    now = at;
    companion.update(pet, false, Some(here), Some(&terrain), now);
    companion.mirror_emote(pet, Some(&playing));
    assert!(companion.entities.tracked[&ID].emote.is_some());
    // Its owner stops: it fades out with them, and is done when they are.
    let mut stopping = playing.clone();
    stopping.stop(now);
    companion.mirror_emote(pet, Some(&stopping));
    let ours = companion.entities.tracked[&ID].emote.clone().unwrap();
    assert!(ours.stopping());
    assert_eq!(
        ours.finished(now + TICK * 40),
        stopping.finished(now + TICK * 40)
    );
    companion.mirror_emote(pet, None);
    assert!(companion.entities.tracked[&ID].emote.is_none());
    let (rest, _) = mesh(&companion, now);
    assert_eq!(rest.vertices.len(), skinned.vertices.len());

    // No other pet plays its owner's emote.
    let mut cat = Companion::default();
    for _ in 0..10 {
        now += TICK;
        cat.update(CAT_PET, false, Some(here), Some(&terrain), now);
    }
    cat.mirror_emote(CAT_PET, Some(&playing));
    assert!(cat.entities.tracked[&ID].emote.is_none());
    // Nor is there anything to hand it to when there is no pet.
    Companion::default().mirror_emote(pet, Some(&playing));
    upright::set_owner_look(None);

    // The baby: the same boxes, with the small body and the large head.
    let mut baby = Companion::default();
    for _ in 0..40 {
        now += TICK;
        baby.update(pet, true, Some(here), Some(&terrain), now);
    }
    let (young, young_top) = mesh(&baby, now);
    assert_eq!(young.vertices.len(), plain.vertices.len());
    assert!(
        young_top < top * 0.75 && young_top > top * 0.5,
        "{young_top}"
    );
}

#[test]
fn the_enderman_gives_off_portal_particles() {
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let run = |pet: Pet, young: bool, ticks: u32| {
        let mut companion = Companion::default();
        let mut now = Instant::now();
        // It appears, and what it gave off before it stood where it stands is put by.
        for _ in 0..40 {
            now += TICK;
            companion.update(pet, young, Some(here), Some(&terrain), now);
        }
        companion.take_particles();
        for _ in 0..ticks {
            now += TICK;
            companion.update(pet, young, Some(here), Some(&terrain), now);
        }
        let at = position(&companion);
        (companion, at)
    };
    for young in [false, true] {
        // EntityEnderman.onLivingUpdate: two a tick.
        let (mut companion, at) = run(Pet::Enderman, young, 10);
        let particles = companion.take_particles();
        assert_eq!(particles.len(), 20);
        // Taken, they are gone until the next tick.
        assert!(companion.take_particles().is_empty());
        let (half, height) = Pet::Enderman.size(young);
        let scale = height / 2.9;
        let (mut left, mut right, mut low, mut high) = (0, 0, 0, 0);
        for (end, start) in &particles {
            // Each ends in the enderman's box, a quarter of its block lower, and starts no
            // further off than its size allows: to the side, and from above.
            let from = *end - at;
            assert!(
                from.x.abs() <= half + 1e-9 && from.z.abs() <= half + 1e-9,
                "{from}"
            );
            assert!((-0.25 * scale..=height).contains(&from.y), "{from}");
            assert!(start.x.abs() <= scale && start.z.abs() <= scale, "{start}");
            assert!((-scale..=0.).contains(&start.y), "{start}");
            left += usize::from(from.x < 0.);
            right += usize::from(from.x > 0.);
            low += usize::from(from.y < height / 2.);
            high += usize::from(from.y > height / 2.);
        }
        // They are all about it, not in one place.
        assert!(left > 2 && right > 2 && low > 2 && high > 2);
        // No more wait to be taken than a few ticks give.
        let (mut companion, _) = run(Pet::Enderman, young, 200);
        assert_eq!(companion.take_particles().len(), PARTICLES_KEPT);
    }
    // No other pet gives any off, and an enderman's go when it does.
    for pet in [Pet::Herobrine, Pet::MiniPlayer, CAT_PET, Pet::Ghast] {
        let (mut companion, _) = run(pet, false, 10);
        assert!(companion.take_particles().is_empty(), "{pet:?}");
    }
    let (mut companion, _) = run(Pet::Enderman, false, 5);
    companion.clear();
    assert!(companion.take_particles().is_empty());
}

/// Until `pets.zip` has brought his coat, Mr Chonks is drawn as a cat without its texture is:
/// in plain colors, white and ginger.
#[test]
fn mr_chonks_without_his_coat_is_plain_white_and_ginger() {
    let plain = drawn(Coat::Chonks);
    assert_eq!(plain.pixels.dimensions(), (64, 64));
    let at = |x: u32, y: u32| plain.pixels.get_pixel(x, y * 2).0;
    let white = |[r, g, b, a]: [u8; 4]| a == 255 && r > 215 && g > 210 && b > 195;
    let ginger = |p: [u8; 4]| {
        let [r, g, b, a] = p.map(i32::from);
        a == 255 && r > 190 && r > g + 30 && g > b + 25
    };
    let count =
        |x: std::ops::Range<u32>, y: std::ops::Range<u32>, wanted: &dyn Fn([u8; 4]) -> bool| {
            y.flat_map(|y| x.clone().map(move |x| (x, y)))
                .filter(|&(x, y)| wanted(at(x, y)))
                .count()
        };
    // His body, at (20, 0) and twenty by twenty-two unfolded: white, with four ginger blobs
    // and nothing else. His belly, four by sixteen at (26, 6), is white all over.
    let (gingers, whites) = (count(20..40, 0..22, &ginger), count(20..40, 0..22, &white));
    assert_eq!(gingers + whites, 20 * 22);
    assert_eq!(gingers, 4 * 9);
    assert_eq!(count(26..30, 6..22, &white), 4 * 16);
    // His ears and the far half of his tail are ginger; the near half and his legs are white.
    assert_eq!(count(0..6, 10..13, &ginger), 6 * 3);
    assert_eq!(count(4..8, 15..24, &ginger), 4 * 9);
    assert_eq!(count(0..4, 15..24, &white), 4 * 9);
    assert_eq!(count(40..48, 0..12, &white), 8 * 12);
    // His eyes, either side of his face, are neither.
    for x in [5, 9] {
        assert!(!white(at(x, 6)) && !ginger(at(x, 6)), "{:?}", at(x, 6));
    }
    // It is not the coat painted for him, which tests draw him in.
    assert_ne!(plain.pixels, texture(Coat::Chonks).pixels);
    assert_ne!(plain.key, texture(Coat::Chonks).key);
    // The other cats' plain coats are what tests draw them in.
    assert_eq!(drawn(Coat::Tabby).pixels, texture(Coat::Tabby).pixels);
}

#[test]
fn mr_chonks_is_a_cat_of_his_own() {
    let pet = Pet::Cat(Coat::Chonks);
    assert_eq!(pet.label(), "Mr Chonks");
    assert_eq!(Pet::from_key(pet.key()), pet);
    // He is one of the cats, the last of them, and DataWatcher 18 says which.
    assert!(pet.same_kind(CAT_PET));
    assert_eq!(pet.variants().last(), Some(&pet));
    assert_eq!(Coat::from_index(Coat::Chonks as u8), Coat::Chonks);
    // His coat is Oxide's own: no jar has it, so none is looked in for it.
    assert!(!Coat::MOJANG.contains(&Coat::Chonks));

    // His coat is the painted sheet in the client's assets, 64 by 32, its rows doubled onto
    // a square layer.
    let texture = texture(Coat::Chonks);
    assert_eq!(texture.pixels.dimensions(), (64, 64));
    let at = |x: u32, y: u32| texture.pixels.get_pixel(x, y * 2).0;
    let white = |[r, g, b, a]: [u8; 4]| a == 255 && r > 215 && g > 210 && b > 195;
    let ginger = |p: [u8; 4]| {
        let [r, g, b, a] = p.map(i32::from);
        a == 255 && r > 190 && r > g + 30 && g > b + 25
    };
    // Yellow, pale or dark: as much red as green, and little blue.
    let yellow = |p: [u8; 4]| {
        let [r, g, b, a] = p.map(i32::from);
        a == 255 && (r - g).abs() < 12 && g > b + 40
    };
    let count =
        |x: std::ops::Range<u32>, y: std::ops::Range<u32>, wanted: &dyn Fn([u8; 4]) -> bool| {
            y.flat_map(|y| x.clone().map(move |x| (x, y)))
                .filter(|&(x, y)| wanted(at(x, y)))
                .count()
        };
    let painted = |p: [u8; 4]| p[3] == 255;
    // His head, at (0, 0) and twenty by nine unfolded: yellow eyes in the row under his
    // brow, ginger over the top of it, and white the rest.
    assert!(count(0..20, 6..7, &yellow) >= 2);
    assert_eq!(count(0..20, 0..6, &yellow) + count(0..20, 7..9, &yellow), 0);
    let (head_ginger, head_white) = (count(0..20, 0..9, &ginger), count(0..20, 0..9, &white));
    assert!(
        head_ginger >= 8 && head_white > head_ginger * 3,
        "{head_ginger} {head_white}"
    );
    // Under his eyes his face, five by four at (5, 5), is white.
    assert_eq!(count(5..10, 7..9, &white), 10);
    // His tail's two halves, at (0, 15) and eight by nine: ginger and white both, in rings.
    let (tail_ginger, tail_white) = (count(0..8, 15..24, &ginger), count(0..8, 15..24, &white));
    assert!(
        tail_ginger >= 12 && tail_white >= 12,
        "{tail_ginger} {tail_white}"
    );
    // His body, at (20, 0) and forty by twenty-two unfolded, is mainly white, with ginger
    // in blobs. His belly, four by sixteen at (26, 6), is white under his chest; behind
    // that, the blobs on his flank reach round onto it.
    let body = count(20..40, 0..22, &painted);
    let (gingers, whites) = (count(20..40, 0..22, &ginger), count(20..40, 0..22, &white));
    assert!(body > 400, "{body}");
    assert!(gingers >= 10 && whites > gingers * 4, "{gingers} {whites}");
    assert_eq!(count(26..30, 6..14, &white), 32);
    let (belly_ginger, belly_white) = (
        count(26..30, 14..22, &ginger),
        count(26..30, 14..22, &white),
    );
    assert!(
        belly_ginger >= 8 && belly_white >= 8,
        "{belly_ginger} {belly_white}"
    );
    // His legs are white.
    assert_eq!(count(40..48, 2..12, &white), 80);

    // The model: ModelOcelot's eleven boxes, the body the fifth of them.
    let terrain = flat();
    let here = owner(0.5, 0.5);
    let stand = |pet: Pet| {
        let mut companion = Companion::default();
        let mut now = Instant::now();
        for _ in 0..2 {
            now += TICK;
            companion.update(pet, false, Some(here), Some(&terrain), now);
        }
        mesh(&companion, now).0
    };
    let (chonks, tabby) = (stand(pet), stand(CAT_PET));
    assert_eq!(chonks.vertices.len(), 11 * 24);
    assert_eq!(tabby.vertices.len(), 11 * 24);
    let body = |model: &crate::mesh::Mesh| -> Vec<glam::Vec3> {
        model.vertices[4 * 24..5 * 24]
            .iter()
            .map(|v| glam::Vec3::from_array(v.position))
            .collect()
    };
    // From corner to far corner his body is 6 by 16 by 6 pixels, where a cat's is 4 by 16
    // by 6, both drawn at four fifths.
    let across = |corners: &[glam::Vec3]| {
        corners
            .iter()
            .flat_map(|a| corners.iter().map(move |b| a.distance(*b)))
            .fold(0., f32::max)
    };
    let pixels = |w: f32, h: f32, d: f32| (w * w + h * h + d * d).sqrt() / 16. * 0.8;
    assert!((across(&body(&tabby)) - pixels(4., 16., 6.)).abs() < 1e-3);
    assert!((across(&body(&chonks)) - pixels(6., 16., 6.)).abs() < 1e-3);
    // His belly is as far off the ground as a cat's, which his paws stand on.
    let lowest = |corners: &[glam::Vec3]| corners.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let (his, theirs) = (lowest(&body(&chonks)), lowest(&body(&tabby)));
    assert!((his - theirs).abs() < 1e-4, "{his} {theirs}");
    assert!(his > 1.05, "{his}");
    let paws = chonks
        .vertices
        .iter()
        .map(|v| v.position[1])
        .fold(f32::MAX, f32::min);
    assert!((paws - 1.).abs() < 0.02, "{paws}");
    // His back is where theirs is.
    let highest = |corners: &[glam::Vec3]| corners.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    assert!((highest(&body(&chonks)) - highest(&body(&tabby))).abs() < 0.03);
    // His legs sit just outside his body, as a cat's do outside its own. The back legs are
    // the eighth and ninth boxes, two pixels wide each and a tenth of one proud of the body
    // on either side: 4.2 pixels from outside to outside on a cat, 6.2 on him. The front
    // legs, the last two boxes, are a fifth proud: 4.4 and 6.4.
    let spread = |model: &crate::mesh::Mesh, boxes: std::ops::Range<usize>| {
        let legs: Vec<glam::Vec3> = model.vertices[boxes.start * 24..boxes.end * 24]
            .iter()
            .map(|v| glam::Vec3::from_array(v.position))
            .collect();
        across(&legs)
    };
    assert!((spread(&tabby, 7..9) - pixels(4.2, 6., 2.)).abs() < 1e-3);
    assert!((spread(&chonks, 7..9) - pixels(6.2, 6., 2.)).abs() < 1e-3);
    assert!((spread(&tabby, 9..11) - pixels(4.4, 10., 2.)).abs() < 1e-3);
    assert!((spread(&chonks, 9..11) - pixels(6.4, 10., 2.)).abs() < 1e-3);
    // And his front legs come a fifth of a pixel over his back, as a cat's do: the highest
    // of them is that much above the highest of his body.
    let top = |model: &crate::mesh::Mesh, boxes: std::ops::Range<usize>| {
        model.vertices[boxes.start * 24..boxes.end * 24]
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max)
    };
    let over = |model: &crate::mesh::Mesh| top(model, 9..11) - top(model, 4..5);
    let fifth = 0.2 / 16. * 0.8;
    assert!((over(&tabby) - fifth).abs() < 1e-3, "{}", over(&tabby));
    assert!((over(&chonks) - fifth).abs() < 1e-3, "{}", over(&chonks));
}
