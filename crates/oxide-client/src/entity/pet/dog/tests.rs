use super::*;
use image::Rgba;

/// A model made for these tests: a body with two boxes side by side on the texture, and a
/// head with one. Each "breed" paints one of the body's boxes.
const MODEL: &str = r#"{
    "textureSize": [200, 32],
    "models": [
        {
            "part": "body", "id": "body", "invertAxis": "xy", "translate": [0, -10, -2],
            "submodels": [
                {"id": "first", "invertAxis": "xy", "translate": [0, 10, 2],
                 "boxes": [{"coordinates": [-3, -7, -3, 6, 9, 6], "textureOffset": [0, 0]}]},
                {"id": "second", "invertAxis": "xy", "translate": [0, 10, 2],
                 "boxes": [{"coordinates": [-2, -6, -2, 4, 8, 4], "textureOffset": [100, 2]}],
                 "submodels": [{"id": "tip", "invertAxis": "xy", "translate": [0, 1, 0],
                                "boxes": [{"coordinates": [0, 0, 0, 1, 2, 1],
                                           "textureOffset": [150, 0]}]}]}
            ],
            "animations": [{
                "first.rx": "sin(age)", "second.rx": "sin(age)", "tip.rz": "1",
                "body.ry": "0"
            }]
        },
        {
            "part": "head", "id": "head", "invertAxis": "xy", "translate": [-1, -10.5, 7],
            "boxes": [{"coordinates": [-2, 7.5, -9, 6, 6, 4], "textureOffset": [60, 0]}]
        }
    ]
}"#;

fn jem() -> Arc<cem::Jem> {
    Arc::new(cem::Jem::parse(MODEL, &PARTS).unwrap())
}

/// A texture of the model's size with `rects` painted, each in a color of its own.
fn painted(rects: &[[u32; 4]]) -> RgbaImage {
    let mut image = RgbaImage::new(200, 32);
    for (index, [x, y, w, h]) in rects.iter().enumerate() {
        for py in *y..y + h {
            for px in *x..x + w {
                let shade = (px * 7 + py * 13) as u8;
                image.put_pixel(
                    px,
                    py,
                    Rgba([index as u8 * 60 + 40, shade, 255 - shade, 255]),
                );
            }
        }
    }
    image
}

/// A skin keeps of the model what it has anything on: the boxes it paints and the nodes
/// they hang from, the animations of those, and the pixels under their faces, which are
/// where the faces say on the pages.
#[test]
fn a_skin_keeps_the_boxes_it_paints() {
    let jem = jem();
    // The first box's whole unfolding (24 by 15), and the tip's (4 by 3).
    let skin = painted(&[[0, 0, 24, 15], [150, 0, 4, 3]]);
    let model = compile(&jem, &skin).unwrap();
    let names: Vec<&str> = model
        .links
        .iter()
        .map(|link| jem.nodes[link.node].id.as_str())
        .collect();
    // `second` has nothing painted and is kept all the same: the tip hangs from it.
    assert_eq!(names, ["body", "first", "second", "tip"]);
    let parents: Vec<Option<usize>> = model.links.iter().map(|link| link.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(0), Some(2)]);
    assert!(model.links.iter().all(|link| link.part == 1));
    let pieces: Vec<usize> = model.links.iter().map(|link| link.pieces.len()).collect();
    assert_eq!(pieces, [0, 1, 0, 1]);
    // The head's animation-less node is gone, and so is nothing else's animation.
    assert_eq!(model.animations.len(), 4);
    assert_eq!(model.pages.len(), 1);
    // Every face of the first box shows, and each is on the page what it was on the skin.
    let (page, faces) = &model.links[1].pieces[0].faces[0];
    assert_eq!(*page, 0);
    let source = jem.nodes[1].cubes[0].faces();
    for (face, on_page) in faces.iter().enumerate() {
        let [x, y, w, h] = on_page.expect("a painted face");
        let [u, v, width, height] = source[face];
        assert_eq!((w, h), (width, height), "face {face}");
        let (top, from) = (y.min(y + h) as u32, v.min(v + height) as u32);
        for dy in 0..h.abs() as u32 {
            for dx in 0..w as u32 {
                assert_eq!(
                    model.pages[0].pixels.get_pixel(x as u32 + dx, top + dy),
                    skin.get_pixel(u as u32 + dx, from + dy),
                    "face {face} at {dx}, {dy}"
                );
            }
        }
    }
    // The underside is still read from its far row up.
    assert!(faces[3].unwrap()[3] < 0.);

    // Another skin, another box: the head's alone, and none of the body's animations'
    // nodes but the part itself.
    let skin = painted(&[[60, 0, 20, 10]]);
    let model = compile(&jem, &skin).unwrap();
    assert_eq!(model.links.len(), 1);
    assert_eq!((model.links[0].part, model.links[0].pieces.len()), (0, 1));
    assert_eq!(model.animations.len(), 1, "the body's own turn alone");
    // A face with nothing on it is not drawn: only the front of the first box is painted.
    let skin = painted(&[[6, 6, 6, 9]]);
    let model = compile(&jem, &skin).unwrap();
    let (_, faces) = &model.links[1].pieces[0].faces[0];
    let drawn: Vec<bool> = faces.iter().map(Option::is_some).collect();
    assert_eq!(drawn, [false, false, false, false, true, false]);

    // A skin with nothing on the model, or of another size, is none of its skins.
    assert!(compile(&jem, &RgbaImage::new(200, 32)).is_err());
    assert!(compile(&jem, &painted(&[[190, 20, 5, 5]])).is_err());
    assert!(compile(&jem, &RgbaImage::from_pixel(64, 32, Rgba([255; 4]))).is_err());
}

/// More than a page's worth of faces goes onto a second page, and no two overlap.
#[test]
fn rectangles_are_shelved_onto_as_many_pages_as_they_need() {
    let sizes: Vec<[u32; 2]> = (0..24).map(|n| [10 + n % 7, 20 + n % 11]).collect();
    let (placed, pages) = shelve(&sizes, 64);
    assert!((2..=4).contains(&pages), "{pages}");
    for (index, (page, [x, y])) in placed.iter().enumerate() {
        let [w, h] = sizes[index];
        assert!(x + w <= 64 && y + h <= 64 && *page < pages);
        for (other, (other_page, [ox, oy])) in placed.iter().enumerate().skip(index + 1) {
            let [ow, oh] = sizes[other];
            let apart = page != other_page
                || x + w <= *ox
                || ox + ow <= *x
                || y + h <= *oy
                || oy + oh <= *y;
            assert!(apart, "{index} and {other} overlap");
        }
    }
    assert_eq!(shelve(&[], 64), (Vec::new(), 0));
    assert_eq!(shelve(&[[64, 64], [64, 64]], 64).1, 2);
}

/// The pack's rules name its breeds: the first name a rule's expression takes, with the
/// skins numbered where a breed has several.
#[test]
fn breeds_are_named_as_the_packs_rules_name_them() {
    let rules = "skins.1=1 2 3\nname.1=iregex:.*(wolf).*\nCollarColors.1=black\n\n\
                 skins.2=38 39\nname.2=iregex:.*(border collie|collie|bc).*\nweights.2=1 1 \n\
                 skins.13=33\nname.13=iregex:.*(bull terrier|walter).*\n\
                 skins.12=33 34\nname.12=iregex:.*(bull terrier).*\n\
                 skins.20=200 0 7\n\
                 not a rule\nskins.x=5\n";
    let listed = skins(rules);
    let expected = [
        (1, "Wolf 1"),
        (2, "Wolf 2"),
        (3, "Wolf 3"),
        (38, "Border Collie 1"),
        (39, "Border Collie 2"),
        (33, "Bull Terrier 1"),
        (34, "Bull Terrier 2"),
        // A rule with no name, and skins past what a status can hold left out.
        (7, "Dog 7"),
    ];
    let labels: Vec<(u8, &str)> = listed
        .iter()
        .map(|(n, _, label)| (*n, label.as_str()))
        .collect();
    assert_eq!(labels, expected);
    // Each is of its rule's breed, and those of no breed are filed together.
    let breeds: Vec<&str> = listed.iter().map(|(_, breed, _)| breed.as_str()).collect();
    assert_eq!(
        breeds,
        [
            "Wolf",
            "Wolf",
            "Wolf",
            "Border Collie",
            "Border Collie",
            "Bull Terrier",
            "Bull Terrier",
            "Other"
        ]
    );
    // A breed the pack has again with its ears cropped is called so, and the Dogs screen
    // lists the breeds by name with the others last.
    let rules = "skins.1=4 5\nname.1=iregex:.*(great danec|gdc).*\n\
                 skins.2=1 2\nname.2=iregex:.*(great dane|gd).*\n\
                 skins.3=9\nname.3=iregex:.*(beagle).*\nskins.4=1 2 3 4 5 9\n";
    let skins: Vec<Skin> = skins(rules)
        .into_iter()
        .map(|(number, breed, label)| Skin {
            number,
            breed: intern(breed),
            label: intern(label),
        })
        .collect();
    let labels: Vec<&str> = skins.iter().map(|skin| skin.label).collect();
    assert_eq!(
        labels,
        [
            "Great Dane (Cropped) 1",
            "Great Dane (Cropped) 2",
            "Great Dane 1",
            "Great Dane 2",
            "Beagle",
            "Dog 3"
        ]
    );
    let breeds: Vec<(&str, Vec<u8>)> = sorted(&skins)
        .into_iter()
        .map(|breed| (breed.name, breed.skins))
        .collect();
    assert_eq!(
        breeds,
        [
            ("Beagle", vec![9]),
            ("Great Dane", vec![1, 2]),
            ("Great Dane (Cropped)", vec![4, 5]),
            ("Other", vec![3]),
        ]
    );
    assert_eq!(
        breed("iregex:.*(st bernard|bernard).*").as_deref(),
        Some("St Bernard")
    );
    assert_eq!(breed("no brackets"), None);
}

/// A folder of this test's own, emptied first.
#[cfg(not(target_arch = "wasm32"))]
fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("oxide-dog-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[cfg(not(target_arch = "wasm32"))]
fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// A pack's dogs are copied out of its folder, laid out as a resource pack is, and read
/// back: the model, the rules, and the skins the rules name that are the model's.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dogs_come_out_of_a_packs_folder() -> Result<()> {
    let root = scratch("pack");
    let pack = root.join("A Pack");
    let cem_folder = pack.join("assets/minecraft/optifine/cem");
    let wolf = pack.join("assets/minecraft/optifine/mob/wolf");
    let first = pack.join("assets/minecraft/textures/entity/wolf");
    for folder in [&cem_folder, &wolf, &first] {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(cem_folder.join("wolf.jem"), MODEL)?;
    std::fs::write(
        wolf.join("wolf_tame.properties"),
        "skins.1=1 2\nname.1=iregex:.*(wolf).*\nskins.2=3 4 5\nname.2=iregex:.*(corgi).*\n",
    )?;
    std::fs::write(
        first.join("wolf_tame.png"),
        png(&painted(&[[0, 0, 24, 15]])),
    )?;
    std::fs::write(
        wolf.join("wolf_tame2.png"),
        png(&painted(&[[60, 0, 20, 10]])),
    )?;
    std::fs::write(
        wolf.join("wolf_tame3.png"),
        png(&painted(&[[100, 2, 16, 12]])),
    )?;
    // One that is no texture of the model's, and one the rules name that is not there.
    std::fs::write(wolf.join("wolf_tame4.png"), png(&RgbaImage::new(64, 32)))?;
    let pets = root.join("pets");
    // The pack's own folder, or the one it was unpacked into.
    assert_eq!(import(&root, &pets)?, 3);
    assert_eq!(import(&pack, &pets)?, 3);
    let read = Pack::load(&pets.join("dog"))?;
    let listed: Vec<(u8, &str)> = read.skins.iter().map(|s| (s.number, s.label)).collect();
    assert_eq!(listed, [(1, "Wolf 1"), (2, "Wolf 2"), (3, "Corgi 1")]);
    // Each skin is made ready once, and is the breed it paints.
    let wolf = read.model(1).expect("the first skin");
    assert!(Arc::ptr_eq(&wolf, &read.model(1).unwrap()));
    assert_eq!(wolf.links.len(), 2);
    assert_eq!(read.model(3).expect("the corgi").links.len(), 2);
    assert!(read.model(4).is_none() && read.model(9).is_none());
    // What is no pack has no dogs, and is not an error: it may be another pet's textures.
    let empty = scratch("empty");
    assert_eq!(import(&empty, &pets)?, 0);
    assert!(Pack::load(&empty).is_err());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&empty);
    Ok(())
}

/// A dog is kept by its skin's number: in the options, and in what a Hydra server passes on.
#[test]
fn a_dog_is_kept_by_its_skins_number() {
    use crate::pet::Pet;
    for skin in [1, 2, 77, MAX_SKIN] {
        let dog = Pet::Dog(skin);
        assert_eq!(Pet::from_key(dog.key()), dog);
        assert_eq!(dog.number(), 99 + skin);
        assert_eq!(Pet::from_number(dog.number()), dog);
        assert_eq!(dog.kind_label(), "Dog");
        assert!(dog.pattable() && dog.standing(false).is_some());
    }
    assert_eq!(Pet::Dog(17).key(), "dog_17");
    // A skin past what a status holds is no pet to tell of, and no key means one.
    assert_eq!(Pet::Dog(MAX_SKIN + 1).number(), 0);
    for key in ["dog_0", "dog_200", "dog_", "dog_x", "dog"] {
        assert_eq!(Pet::from_key(key), Pet::None, "{key}");
    }
    assert_eq!(Pet::from_number(99), Pet::None);
    assert_eq!(Pet::from_number(251), Pet::None);
    // Without the pack a dog still has a name to be listed by.
    assert_eq!(Pet::Dog(17).label(), "Dog 17");
    // Tests' choices are this client's own: the dogs are the pack's.
    assert!(!Pet::choices().iter().any(|pet| matches!(pet, Pet::Dog(_))));
}

/// A release build has no dogs: one kept in the options, or told of by another player's
/// client, is no pet there. A debug build, and a test, has them.
#[test]
fn a_build_without_dogs_reads_a_dog_as_no_pet() {
    use crate::pet::Pet;
    // Tests are built with the dogs, whichever way they are built.
    const _: () = assert!(ENABLED);
    for skin in [1, 17, MAX_SKIN] {
        let (key, number) = (format!("dog_{skin}"), 99 + skin);
        assert_eq!(Pet::dog_of_key(&key, true), Some(Pet::Dog(skin)));
        assert_eq!(Pet::dog_of_number(number, true), Some(Pet::Dog(skin)));
        assert_eq!(Pet::dog_of_key(&key, false), None);
        assert_eq!(Pet::dog_of_number(number, false), None);
    }
    // What is no dog's key or number is none's either way.
    for dogs in [true, false] {
        assert_eq!(Pet::dog_of_key("tabby", dogs), None);
        assert_eq!(Pet::dog_of_key("dog_0", dogs), None);
        assert_eq!(Pet::dog_of_number(48, dogs), None);
        assert_eq!(Pet::dog_of_number(251, dogs), None);
    }
}

/// The Better Dogs pack itself, where `OXIDE_TEST_DOG_PACK` names its folder or its ZIP:
/// every skin its rules name is brought in and made ready.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "needs the Better Dogs pack: OXIDE_TEST_DOG_PACK names its folder or ZIP"]
fn the_better_dogs_pack_is_read_whole() -> Result<()> {
    let source = PathBuf::from(std::env::var_os("OXIDE_TEST_DOG_PACK").context("no pack")?);
    // OXIDE_TEST_PETS, where it is set, is where the dogs are left for a capture test.
    let pets = std::env::var_os("OXIDE_TEST_PETS").map_or_else(|| scratch("real"), PathBuf::from);
    let count = import(&source, &pets)?;
    let pack = Pack::load(&pets.join("dog"))?;
    assert_eq!(pack.skins.len(), count);
    println!(
        "{count} skins; {} nodes, {} animations",
        pack.jem.nodes.len(),
        pack.jem.animations.len()
    );
    let mut most = (0, 0, 0);
    for skin in &pack.skins {
        let model = pack
            .model(skin.number)
            .with_context(|| format!("skin {} ({}) is not made ready", skin.number, skin.label))?;
        let pieces: usize = model.links.iter().map(|link| link.pieces.len()).sum();
        println!(
            "{:>3} {:<28} {} pages, {} nodes, {pieces} boxes, {} animations",
            skin.number,
            skin.label,
            model.pages.len(),
            model.links.len(),
            model.animations.len()
        );
        most = (
            most.0.max(model.pages.len()),
            most.1.max(model.links.len()),
            most.2.max(pieces),
        );
    }
    println!("most: {} pages, {} nodes, {} boxes", most.0, most.1, most.2);
    Ok(())
}
