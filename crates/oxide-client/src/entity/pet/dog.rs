//! The pet dogs: a resource pack's, and nothing of this client's own.
//!
//! A dog is drawn only from an OptiFine custom entity model for the wolf and its textures, as
//! the Better Dogs pack has them: one model (`wolf.jem`, read by `cem`) that holds every
//! breed's boxes at once, and for each skin a texture (`wolf_tame<n>.png`, a strip thousands
//! of pixels wide) that is clear everywhere but on its own breed's boxes, so that only those
//! show. `wolf_tame.properties` says which skins are which breed, by the names the pack has a
//! name tag give them.
//!
//! None of it is in the source tree or downloaded: the pack is its author's. It is read from
//! `pets/dog` in the data folder, where `import_textures` copies it from the pack's folder or
//! ZIP (`import`). Without it there are no dogs: none on the Pets screen, and another player's
//! is not drawn.
//!
//! A skin is made ready the first time it is drawn (`Pack::model`). Of the model's thousand
//! boxes it keeps the faces the skin has anything on, a few dozen, and of the texture the
//! pixels under those faces, packed onto as few of the renderer's square layers as hold them
//! (`compile`): a layer is `TEXTURE_SIDE` pixels a side, and there are few of them.

use super::{cem, folder};
use crate::emote::model::{TEXTURE_SIDE, Texture};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    collections::BTreeMap,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Whether this build has dogs at all. A debug build has; a release build has none, for the
/// pack they are drawn from is not one a release can come with or ask its players for: there
/// the pack is never read or brought in, no dog is among the choices, a dog kept in the
/// options is read as no pet, and another player's dog is no pet either. (Tests are built
/// with them whichever way they are built.)
pub const ENABLED: bool = cfg!(any(debug_assertions, test));

/// A wolf's parts, as OptiFine names them: `leg1` and `leg2` are the hind legs, right then
/// left, `leg3` and `leg4` the front ones, and `mane` the body's fore half.
pub const PARTS: [&str; 8] = [
    "head", "body", "mane", "leg1", "leg2", "leg3", "leg4", "tail",
];
/// The most skins there are: a dog's number in a status is its skin's and 99, and has to fit
/// under 251 (`Pet::number`).
pub const MAX_SKIN: u8 = 151;
/// The files in `pets/dog`: the model, which skins are which breed, and the skins.
const MODEL: &str = "wolf.jem";
const RULES: &str = "wolf_tame.properties";
/// The most pages a skin's texture is packed onto: more than this is not a dog's worth.
const MAX_PAGES: usize = 4;
/// The largest file copied from a pack: the model is a few hundred kilobytes, a skin a few.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE: u64 = 8 << 20;

/// A skin's file: the first is the wolf's own texture, the rest are numbered.
fn skin_file(skin: u8) -> String {
    if skin == 1 {
        "wolf_tame.png".to_owned()
    } else {
        format!("wolf_tame{skin}.png")
    }
}

/// A string kept for good, once: a dog's name on the Pets screen and in the options file.
/// There are no more of them than there are skins.
pub(super) fn intern(text: String) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = kept.iter().find(|kept| **kept == text) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.into_boxed_str());
    kept.push(leaked);
    leaked
}

/// A box of a node, with the faces of it a skin shows: for each page of the skin's texture
/// that has any, their rectangles there (`emote::model::CubeUv::Faces`).
pub struct Piece {
    pub cube: cem::Cube,
    pub faces: Vec<(usize, [Option<[f32; 4]>; 6])>,
}

/// A node a skin draws, or one that a node it draws hangs from.
pub struct Link {
    /// The node, in the model.
    pub node: usize,
    /// The node it hangs from, as an earlier link, or the wolf's part a part's own node is on.
    pub parent: Option<usize>,
    pub part: usize,
    pub pieces: Vec<Piece>,
}

/// A skin, ready to draw.
pub struct Model {
    pub jem: Arc<cem::Jem>,
    /// Parents before their children.
    pub links: Vec<Link>,
    /// The model's animations that move a link's node or a part.
    pub animations: Vec<cem::Animation>,
    /// The skin's texture, as much of it as is drawn, a layer to a page.
    pub pages: Vec<Arc<Texture>>,
}

/// Whether a skin has anything on a rectangle of its texture.
fn opaque(image: &RgbaImage, [x, y, w, h]: [u32; 4]) -> bool {
    let (right, bottom) = ((x + w).min(image.width()), (y + h).min(image.height()));
    (y..bottom).any(|y| (x..right).any(|x| image.get_pixel(x, y).0[3] != 0))
}

/// Rectangles of a texture put onto square pages, a shelf at a time, the tallest first.
/// Returns where each went (its page and its corner there) and how many pages there are.
fn shelve(sizes: &[[u32; 2]], side: u32) -> (Vec<(usize, [u32; 2])>, usize) {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse((sizes[index][1], sizes[index][0])));
    let mut placed = vec![(0, [0; 2]); sizes.len()];
    let (mut page, mut x, mut y, mut shelf) = (0, 0, 0, 0);
    for index in order {
        let [w, h] = sizes[index];
        if x + w > side {
            (x, y, shelf) = (0, y + shelf, 0);
        }
        if y + h > side {
            (page, x, y, shelf) = (page + 1, 0, 0, 0);
        }
        placed[index] = (page, [x, y]);
        x += w;
        shelf = shelf.max(h);
    }
    let pages = if sizes.is_empty() { 0 } else { page + 1 };
    (placed, pages)
}

/// Makes a skin ready: the faces of the model `image` has anything on, their pixels packed
/// onto pages, and the nodes and animations that draw them.
pub fn compile(jem: &Arc<cem::Jem>, image: &RgbaImage) -> Result<Model> {
    let size = [image.width() as f32, image.height() as f32];
    ensure!(
        size == jem.texture_size,
        "the texture is {} by {}, and the model's is {} by {}",
        size[0],
        size[1],
        jem.texture_size[0],
        jem.texture_size[1]
    );
    // Every face that shows, as (node, cube, face), with its rectangle on the texture: its
    // corner and its size, whichever way round it is read.
    let mut shown: Vec<((usize, usize, usize), [u32; 4])> = Vec::new();
    for (node_index, node) in jem.nodes.iter().enumerate() {
        for (cube_index, cube) in node.cubes.iter().enumerate() {
            for (face, [u, v, w, h]) in cube.faces().into_iter().enumerate() {
                let (top, w, h) = (v.min(v + h), w.abs(), h.abs());
                if u < 0. || top < 0. || w < 1. || h < 1. {
                    continue;
                }
                let rect = [u as u32, top as u32, w as u32, h as u32];
                // A face wider than a page has no page to go on.
                if rect[2] <= TEXTURE_SIDE && rect[3] <= TEXTURE_SIDE && opaque(image, rect) {
                    shown.push(((node_index, cube_index, face), rect));
                }
            }
        }
    }
    ensure!(!shown.is_empty(), "the texture shows nothing of the model");
    // Faces that share a rectangle share its place on a page.
    let mut rects: Vec<[u32; 4]> = shown.iter().map(|(_, rect)| *rect).collect();
    rects.sort_unstable();
    rects.dedup();
    let sizes: Vec<[u32; 2]> = rects.iter().map(|[_, _, w, h]| [*w, *h]).collect();
    let (placed, count) = shelve(&sizes, TEXTURE_SIDE);
    ensure!(
        count <= MAX_PAGES,
        "the texture takes {count} layers, and a dog has {MAX_PAGES}"
    );
    let mut images = vec![RgbaImage::new(TEXTURE_SIDE, TEXTURE_SIDE); count];
    for (rect, (page, at)) in rects.iter().zip(&placed) {
        let part = image::imageops::crop_imm(image, rect[0], rect[1], rect[2], rect[3]);
        image::imageops::replace(
            &mut images[*page],
            &*part,
            i64::from(at[0]),
            i64::from(at[1]),
        );
    }
    let mut pages = Vec::with_capacity(count);
    for page in &images {
        let mut png = Vec::new();
        page.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .context("a page of the texture could not be written")?;
        pages.push(Texture::from_png(&png)?);
    }
    // The nodes with a face that shows, and those they hang from, in the model's order.
    let mut needed = vec![false; jem.nodes.len()];
    for ((node, ..), _) in &shown {
        let mut at = Some(*node);
        while let Some(index) = at.filter(|index| !needed[*index]) {
            needed[index] = true;
            at = jem.nodes[index].parent;
        }
    }
    let mut slots: Vec<Option<usize>> = vec![None; jem.nodes.len()];
    let mut links: Vec<Link> = Vec::new();
    for (index, node) in jem.nodes.iter().enumerate() {
        if !needed[index] {
            continue;
        }
        let parent = node.parent.and_then(|parent| slots[parent]);
        // A part's own node says which part; every other has it from the node it hangs on.
        let part = match (node.part, parent) {
            (Some(part), _) => part,
            (None, Some(parent)) => links[parent].part,
            (None, None) => continue,
        };
        slots[index] = Some(links.len());
        let mut pieces = Vec::new();
        for (cube_index, cube) in node.cubes.iter().enumerate() {
            let mut faces: Vec<(usize, [Option<[f32; 4]>; 6])> = Vec::new();
            for (face, [_, _, _, h]) in cube.faces().into_iter().enumerate() {
                let Some((_, rect)) = shown
                    .iter()
                    .find(|(key, _)| *key == (index, cube_index, face))
                else {
                    continue;
                };
                let found = rects.binary_search(rect).expect("every shown rectangle");
                let (page, [x, y]) = placed[found];
                let (x, y, w, height) = (x as f32, y as f32, rect[2] as f32, rect[3] as f32);
                // A face read from its far row up is read so on its page too.
                let on_page = if h < 0. {
                    [x, y + height, w, -height]
                } else {
                    [x, y, w, height]
                };
                match faces.iter_mut().find(|(of, _)| *of == page) {
                    Some((_, faces)) => faces[face] = Some(on_page),
                    None => {
                        let mut list = [None; 6];
                        list[face] = Some(on_page);
                        faces.push((page, list));
                    }
                }
            }
            if !faces.is_empty() {
                pieces.push(Piece { cube: *cube, faces });
            }
        }
        links.push(Link {
            node: index,
            parent,
            part,
            pieces,
        });
    }
    let animations = jem
        .animations
        .iter()
        .filter(|animation| match animation.place {
            cem::Place::Part(_) => true,
            cem::Place::Node(node) => slots.get(node).is_some_and(Option::is_some),
        })
        .cloned()
        .collect();
    Ok(Model {
        jem: jem.clone(),
        links,
        animations,
        pages,
    })
}

/// A skin of the pack: its number, the breed it is of, and what it is called itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skin {
    pub number: u8,
    pub breed: &'static str,
    pub label: &'static str,
}

/// A breed, and its skins by their numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breed {
    pub name: &'static str,
    pub skins: Vec<u8>,
}

/// Skins sorted into their breeds: the breeds by name, those of no breed last, and each
/// breed's skins in the pack's order.
pub fn sorted(skins: &[Skin]) -> Vec<Breed> {
    let mut breeds: Vec<Breed> = Vec::new();
    for skin in skins {
        match breeds.iter_mut().find(|breed| breed.name == skin.breed) {
            Some(breed) => breed.skins.push(skin.number),
            None => breeds.push(Breed {
                name: skin.breed,
                skins: vec![skin.number],
            }),
        }
    }
    breeds.sort_by_key(|breed| (breed.name == OTHER, breed.name.to_ascii_lowercase()));
    breeds
}

/// The pack as `pets/dog` has it.
pub struct Pack {
    folder: PathBuf,
    jem: Arc<cem::Jem>,
    /// The skins there are files for, a breed's together, in the order the pack names them.
    pub skins: Vec<Skin>,
    /// The skins made ready so far; none for one that could not be.
    models: Mutex<BTreeMap<u8, Option<Arc<Model>>>>,
}

/// A breed's name from the pack's rule for it: the first of the names its expression takes
/// (`iregex:.*(border collie|collie|bc).*`), each word with a capital.
fn breed(pattern: &str) -> Option<String> {
    let names = pattern.split_once('(')?.1.split_once(')')?.0;
    let first = names.split('|').next()?.trim();
    let words: Vec<String> = first
        .split_whitespace()
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |initial| {
                initial.to_uppercase().chain(letters).collect()
            })
        })
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// What the skins no rule names a breed for are filed under.
const OTHER: &str = "Other";

/// The skins the pack's rules name, each with its breed and its own name: a breed's are
/// together, and numbered where it has several (`skins.3=6 7 8 9` with
/// `name.3=iregex:.*(lab|labrador).*` is Lab 1 to Lab 4). A skin named twice is the first
/// breed's. The pack has a breed again under its name with a `c` after it where its ears
/// are cropped (`great danec`): that one is called so.
fn skins(rules: &str) -> Vec<(u8, String, String)> {
    let mut listed: BTreeMap<u32, (Vec<u8>, Option<String>)> = BTreeMap::new();
    for line in rules.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some((what, number)) = key.trim().split_once('.') else {
            continue;
        };
        let Ok(number) = number.parse::<u32>() else {
            continue;
        };
        let rule = listed.entry(number).or_default();
        match what {
            "skins" | "textures" => {
                rule.0 = value
                    .split_whitespace()
                    .filter_map(|skin| skin.parse().ok())
                    .filter(|skin| (1..=MAX_SKIN).contains(skin))
                    .collect();
            }
            "name" => rule.1 = breed(value),
            _ => {}
        }
    }
    let names: Vec<String> = listed
        .values()
        .filter_map(|(_, name)| name.clone())
        .collect();
    let mut out: Vec<(u8, String, String)> = Vec::new();
    for (list, name) in listed.into_values() {
        let cropped = name
            .as_deref()
            .and_then(|name| name.strip_suffix('c'))
            .filter(|whole| names.iter().any(|name| name == whole))
            .map(|whole| format!("{whole} (Cropped)"));
        let breed = cropped.or(name);
        let several = list.len() > 1;
        for (index, skin) in list.into_iter().enumerate() {
            if out.iter().any(|(listed, ..)| *listed == skin) {
                continue;
            }
            let label = match &breed {
                Some(breed) if several => format!("{breed} {}", index + 1),
                Some(breed) => breed.clone(),
                None => format!("Dog {skin}"),
            };
            let breed = breed.clone().unwrap_or_else(|| OTHER.to_owned());
            out.push((skin, breed, label));
        }
    }
    out
}

fn read_image(bytes: &[u8]) -> Result<RgbaImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(64 << 20);
    reader.limits(limits);
    Ok(reader.decode().context("not a PNG")?.to_rgba8())
}

impl Pack {
    /// Reads the pack from a folder laid out as `pets/dog` is.
    pub fn load(folder: &Path) -> Result<Self> {
        let model = crate::fs::read(folder.join(MODEL)).context("there is no wolf.jem")?;
        let model = String::from_utf8(model).context("wolf.jem is not text")?;
        let jem = Arc::new(cem::Jem::parse(&model, &PARTS)?);
        ensure!(!jem.nodes.is_empty(), "wolf.jem has no parts of a wolf");
        let listed = match crate::fs::read(folder.join(RULES)) {
            Ok(rules) => skins(&String::from_utf8_lossy(&rules)),
            // No rules: whatever skins there are, by their numbers.
            Err(_) => (1..=MAX_SKIN)
                .map(|skin| (skin, OTHER.to_owned(), format!("Dog {skin}")))
                .collect(),
        };
        let skins: Vec<Skin> = listed
            .into_iter()
            .filter(|(skin, ..)| crate::fs::exists(&folder.join(skin_file(*skin))))
            .map(|(number, breed, label)| Skin {
                number,
                breed: intern(breed),
                label: intern(label),
            })
            .collect();
        ensure!(!skins.is_empty(), "there are no skins beside wolf.jem");
        Ok(Self {
            folder: folder.to_owned(),
            jem,
            skins,
            models: Mutex::new(BTreeMap::new()),
        })
    }

    /// A skin ready to draw, made so the first time it is asked for. None for one the pack
    /// has not, or whose file is no texture of the model's.
    pub fn model(&self, skin: u8) -> Option<Arc<Model>> {
        let mut models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models
            .entry(skin)
            .or_insert_with(|| {
                self.skins.iter().find(|listed| listed.number == skin)?;
                let path = self.folder.join(skin_file(skin));
                let made = crate::fs::read(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| read_image(&bytes))
                    .and_then(|image| compile(&self.jem, &image));
                match made {
                    Ok(model) => Some(Arc::new(model)),
                    Err(error) => {
                        eprintln!("Pet dog skipped ({}): {error:#}", path.display());
                        None
                    }
                }
            })
            .clone()
    }
}

static PACK: Mutex<Option<Option<Arc<Pack>>>> = Mutex::new(None);

/// The pack, read the first time it is asked for; none while `pets/dog` has none.
pub fn pack() -> Option<Arc<Pack>> {
    if !ENABLED {
        return None;
    }
    let mut pack = PACK.lock().unwrap_or_else(|e| e.into_inner());
    pack.get_or_insert_with(|| {
        // Tests do not read the player's data folder. A capture test is shown the dogs by
        // naming a pets folder in OXIDE_TEST_PETS, as it is shown the other pets' textures.
        let pets = if cfg!(test) {
            std::env::var_os("OXIDE_TEST_PETS").map(PathBuf::from)?
        } else {
            folder()
        };
        let folder = pets.join("dog");
        if !crate::fs::exists(&folder.join(MODEL)) {
            return None;
        }
        match Pack::load(&folder) {
            Ok(pack) => Some(Arc::new(pack)),
            Err(error) => {
                eprintln!("Pet dogs skipped ({}): {error:#}", folder.display());
                None
            }
        }
    })
    .clone()
}

/// Whether the dogs are kept out of what there is to choose from: in a test, whose choices
/// are this client's own whatever pets folder it is shown. A capture test of the screens the
/// dogs are chosen on asks for them with OXIDE_TEST_DOG_CHOICES, and is run by itself.
///
/// And in a build without dogs (`ENABLED`), which has none to choose.
fn hidden() -> bool {
    !ENABLED || (cfg!(test) && std::env::var_os("OXIDE_TEST_DOG_CHOICES").is_none())
}

/// The dogs there are to choose from: the pack's skins, in its order (`hidden`).
pub fn choices() -> Vec<u8> {
    if hidden() {
        return Vec::new();
    }
    pack().map_or_else(Vec::new, |pack| {
        pack.skins.iter().map(|skin| skin.number).collect()
    })
}

/// The pack's breeds, for the Dogs screen to list (`sorted`). None in a test, as `choices`
/// has none.
pub fn breeds() -> Vec<Breed> {
    if hidden() {
        return Vec::new();
    }
    pack().map_or_else(Vec::new, |pack| sorted(&pack.skins))
}

/// What a skin is called: its breed as the pack names it, or its number without the pack.
pub fn label(skin: u8) -> &'static str {
    pack()
        .and_then(|pack| {
            pack.skins
                .iter()
                .find(|listed| listed.number == skin)
                .copied()
        })
        .map_or_else(|| intern(format!("Dog {skin}")), |skin| skin.label)
}

/// A skin ready to draw (`Pack::model`).
pub fn model(skin: u8) -> Option<Arc<Model>> {
    pack()?.model(skin)
}

/// Forgets the pack, so that one copied into the folder since is read.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn forget() {
    *PACK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Where a pack keeps the wolf's model, its rules and its numbered skins, and the wolf's own
/// texture, which is the first skin.
#[cfg(not(target_arch = "wasm32"))]
const PACKED: [&str; 2] = [
    "assets/minecraft/optifine/cem/",
    "assets/minecraft/optifine/mob/wolf/",
];
#[cfg(not(target_arch = "wasm32"))]
const PACKED_FIRST: &str = "assets/minecraft/textures/entity/wolf/wolf_tame.png";

/// A pack to copy from: its folder, or its ZIP, in which it may be a folder down.
#[cfg(not(target_arch = "wasm32"))]
enum Source {
    Folder(PathBuf),
    Zip(Box<zip::ZipArchive<std::fs::File>>, String),
}

#[cfg(not(target_arch = "wasm32"))]
impl Source {
    fn open(source: &Path) -> Result<Option<Self>> {
        let model = format!("{}{MODEL}", PACKED[0]);
        if source.is_dir() {
            // The pack's own folder, or the one it was unpacked into.
            let nested = std::fs::read_dir(source)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir());
            return Ok(std::iter::once(source.to_owned())
                .chain(nested)
                .find(|root| root.join(&model).is_file())
                .map(Self::Folder));
        }
        let file = std::fs::File::open(source)
            .with_context(|| format!("Could not open {}", source.display()))?;
        let Ok(archive) = zip::ZipArchive::new(file) else {
            return Ok(None);
        };
        let root = archive
            .file_names()
            .filter_map(Result::ok)
            .find_map(|name| name.strip_suffix(model.as_str()).map(str::to_owned));
        Ok(root.map(|root| Self::Zip(Box::new(archive), root)))
    }

    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        use std::io::Read;
        let mut bytes = Vec::new();
        match self {
            Self::Folder(root) => {
                let file = std::fs::File::open(root.join(name)).ok()?;
                file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
            }
            Self::Zip(archive, root) => {
                let entry = archive.by_name(&format!("{root}{name}")).ok()?;
                entry.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
            }
        }
        Some(bytes)
    }
}

/// Copies a pack's dogs into `pets`' `dog`: the wolf's model, the rules that name its skins'
/// breeds, and every skin those name that is a texture of the model's. `source` is the pack's
/// folder or its ZIP. Returns how many skins it had: none for something that is no such pack.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn import(source: &Path, pets: &Path) -> Result<usize> {
    let Some(mut source) = Source::open(source)? else {
        return Ok(0);
    };
    let model = source
        .read(&format!("{}{MODEL}", PACKED[0]))
        .context("the pack's wolf.jem could not be read")?;
    let text = std::str::from_utf8(&model).context("the pack's wolf.jem is not text")?;
    let jem = cem::Jem::parse(text, &PARTS)?;
    ensure!(
        !jem.nodes.is_empty(),
        "the pack's wolf.jem has no parts of a wolf"
    );
    let rules = source.read(&format!("{}{RULES}", PACKED[1]));
    let listed: Vec<u8> = match &rules {
        Some(rules) => skins(&String::from_utf8_lossy(rules))
            .into_iter()
            .map(|(skin, ..)| skin)
            .collect(),
        None => (1..=MAX_SKIN).collect(),
    };
    let mut found = Vec::new();
    for skin in listed {
        let name = if skin == 1 {
            PACKED_FIRST.to_owned()
        } else {
            format!("{}{}", PACKED[1], skin_file(skin))
        };
        let Some(bytes) = source.read(&name) else {
            continue;
        };
        // A texture of another size is not the model's: it would show nothing of it.
        let size = image::ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Png)
            .into_dimensions()
            .ok()
            .map(|(width, height)| [width as f32, height as f32]);
        if size == Some(jem.texture_size) {
            found.push((skin, bytes));
        }
    }
    ensure!(
        !found.is_empty(),
        "the pack has a wolf.jem and no skins for it"
    );
    let folder = pets.join("dog");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(MODEL), &model)?;
    if let Some(rules) = &rules {
        std::fs::write(folder.join(RULES), rules)?;
    }
    for (skin, bytes) in &found {
        std::fs::write(folder.join(skin_file(*skin)), bytes)?;
    }
    Ok(found.len())
}

#[cfg(test)]
mod tests;
