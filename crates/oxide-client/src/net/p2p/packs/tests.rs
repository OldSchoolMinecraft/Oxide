use std::io::Cursor;

use super::*;
use crate::mod_pack::tests::{scratch, write_mod};

/// The host's side of a request, answered at once: what is written is read by `serve`.
struct Wire<'a> {
    shelf: &'a Shelf,
    allowance: &'a AtomicU64,
    asked: Vec<u8>,
    answer: Option<Cursor<Vec<u8>>>,
    /// Lets this much through and then ends; changes this byte of the answer.
    cut: usize,
    spoil: Option<usize>,
}

struct Ends(Cursor<Vec<u8>>, Vec<u8>);

impl Read for Ends {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Write for Ends {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.1.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Write for Wire<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.asked.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Read for Wire<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.answer.is_none() {
            let mut ends = Ends(Cursor::new(self.asked.clone()), Vec::new());
            let _ = self.shelf.serve(&mut ends, self.allowance);
            let mut bytes = ends.1;
            bytes.truncate(self.cut);
            if let Some(byte) = self.spoil.and_then(|at| bytes.get_mut(at)) {
                *byte ^= 1;
            }
            self.answer = Some(Cursor::new(bytes));
        }
        self.answer.as_mut().unwrap().read(buffer)
    }
}

struct Scene {
    root: PathBuf,
    shelf: Shelf,
    cache: Cache,
    allowance: AtomicU64,
}

impl Scene {
    fn new(name: &str) -> Self {
        let root = scratch(name);
        let folder = write_mod(&root, "gears", "", "return {}");
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        // Enough for several pieces, and nothing that packs down.
        let noise: Vec<u8> = (0..200_000_u32)
            .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        std::fs::write(folder.join("assets/a.ogg"), noise).unwrap();
        let shelf = Shelf::new(&[Pack::open(&folder).unwrap()]).unwrap();
        let allowance = AtomicU64::new(shelf.allowance());
        let cache = Cache::new(&root);
        Self {
            root,
            shelf,
            cache,
            allowance,
        }
    }

    fn wire(&self, cut: usize, spoil: Option<usize>) -> Wire<'_> {
        Wire {
            shelf: &self.shelf,
            allowance: &self.allowance,
            asked: Vec::new(),
            answer: None,
            cut,
            spoil,
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_pack_is_fetched_once_and_kept() {
    let scene = Scene::new("packs-fetch");
    let offer = &scene.shelf.offers[0];
    assert!(scene.cache.get(offer).is_none());
    let mut seen = Vec::new();
    let bytes = scene
        .cache
        .fetch(offer, || Ok(scene.wire(usize::MAX, None)), |n| seen.push(n))
        .unwrap();
    assert_eq!(seen.first(), Some(&0));
    assert_eq!(seen.last(), Some(&offer.size));
    assert!(seen.is_sorted());
    assert_eq!(scene.cache.get(offer).unwrap(), bytes);
    assert_eq!(open(offer, &bytes).unwrap().manifest.id, "gears");
    // Changed on the disk since, it is not run.
    let path = scene.cache.path(offer.hash);
    let mut spoiled = bytes.clone();
    spoiled[100] ^= 1;
    std::fs::write(&path, spoiled).unwrap();
    assert!(scene.cache.get(offer).is_none());
}

#[test]
fn a_broken_download_carries_on() {
    let scene = Scene::new("packs-resume");
    let offer = &scene.shelf.offers[0];
    let half = offer.size as usize / 2;
    let fetched = |cut, spoil| {
        let mut first = None;
        let result = scene.cache.fetch(
            offer,
            || Ok(scene.wire(cut, spoil)),
            |n| {
                first.get_or_insert(n);
            },
        );
        (result.is_ok(), first)
    };
    assert_eq!(fetched(half, None), (false, Some(0)));
    assert_eq!(fetched(usize::MAX, None), (true, Some(half as u64)));
    assert!(scene.cache.get(offer).is_some());
}

#[test]
fn a_pack_that_is_not_what_was_listed_is_thrown_away() {
    let scene = Scene::new("packs-spoiled");
    let offer = &scene.shelf.offers[0];
    let spoiled = scene
        .cache
        .fetch(offer, || Ok(scene.wire(usize::MAX, Some(500))), |_| {});
    assert!(spoiled.is_err());
    assert!(!scene.cache.part(offer.hash).exists());
    assert!(!scene.cache.path(offer.hash).exists());
    // A bad piece left by an earlier visit costs that piece, not the download.
    scene
        .allowance
        .store(scene.shelf.allowance(), Ordering::Relaxed);
    std::fs::write(scene.cache.part(offer.hash), vec![7; 1000]).unwrap();
    scene
        .cache
        .fetch(offer, || Ok(scene.wire(usize::MAX, None)), |_| {})
        .unwrap();
    // The host's word about the pack has to hold as well as its hash.
    let bytes = scene.cache.get(offer).unwrap();
    let other = Offer {
        id: "other".into(),
        ..offer.clone()
    };
    assert!(open(&other, &bytes).is_err());
}

#[test]
fn a_host_serves_only_its_mods_and_only_so_often() {
    let scene = Scene::new("packs-serve");
    let ask = |hash: Hash, from: u64| {
        let mut request = hash.0.to_vec();
        request.extend(from.to_be_bytes());
        let mut ends = Ends(Cursor::new(request), Vec::new());
        scene
            .shelf
            .serve(&mut ends, &scene.allowance)
            .map(|_| ends.1.len() as u64)
            .ok()
    };
    let offer = &scene.shelf.offers[0];
    assert_eq!(ask(Hash([0; 32]), 0), None);
    assert_eq!(ask(offer.hash, offer.size + 1), None);
    assert_eq!(ask(offer.hash, u64::MAX), None);
    assert_eq!(ask(offer.hash, offer.size), Some(0));
    assert_eq!(ask(offer.hash, 10), Some(offer.size - 10));
    assert_eq!(ask(offer.hash, 0), Some(offer.size));
    assert_eq!(ask(offer.hash, 0), None);
}

#[test]
fn the_cache_clears_out_only_its_own_oldest() {
    let scene = Scene::new("packs-tidy");
    let root = scene.root.join("cache");
    std::fs::create_dir_all(&root).unwrap();
    let hashes: Vec<Hash> = (0..4_u8).map(|n| Hash::of(&[n])).collect();
    for (age, hash) in hashes.iter().enumerate() {
        let path = scene.cache.path(*hash);
        std::fs::write(&path, [0; 100]).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(1000 - age as u64))
            .unwrap();
    }
    std::fs::write(root.join("notes.txt"), [0; 1000]).unwrap();
    scene.cache.tidy_to(&[hashes[0]], 250);
    let left: Vec<bool> = hashes
        .iter()
        .map(|h| scene.cache.path(*h).exists())
        .collect();
    assert_eq!(left, [true, false, false, true]);
    assert!(root.join("notes.txt").exists());
}

#[test]
fn what_cannot_run_here_is_said_before_it_is_fetched() {
    let scene = Scene::new("packs-suit");
    let mut offers = scene.shelf.offers.clone();
    assert_eq!(unsuitable(&offers), None);
    offers[0].api = (API_VERSION.0, API_VERSION.1 + 1);
    assert!(unsuitable(&offers).unwrap().contains("Update Oxide"));
    offers[0].api = API_VERSION;
    offers[0].size = MAX_WORLD + 1;
    assert!(unsuitable(&offers).is_some());
}

#[test]
fn packs_that_unpack_to_too_much_are_not_shared() {
    let scene = Scene::new("packs-heavy");
    let mut pack = Pack::open(&scene.root.join("gears")).unwrap();
    pack.sounds
        .insert("big".into(), Arc::new(vec![0; MAX_WORLD as usize]));
    let error = Shelf::new(&[pack]).err().unwrap();
    assert!(format!("{error:#}").contains("too large"), "{error:#}");
}

#[test]
fn pieces_of_packs_count_against_the_cache() {
    let scene = Scene::new("packs-parts");
    std::fs::create_dir_all(scene.root.join("cache")).unwrap();
    let hashes: Vec<Hash> = (0..3_u8).map(|n| Hash::of(&[n])).collect();
    for hash in &hashes {
        std::fs::write(scene.cache.part(*hash), [0; 100]).unwrap();
    }
    scene.cache.tidy_to(&[], 100);
    let left = hashes.iter().filter(|h| scene.cache.part(**h).exists());
    assert_eq!(left.count(), 1);
}
