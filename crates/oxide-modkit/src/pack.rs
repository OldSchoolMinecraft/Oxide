//! Writes a mod's folder as an `.oxmod`: a zip of `mod.json`, `scripts/`, `assets/` and the
//! files a mod is given with. The same folder makes the same file, byte for byte.

use std::{
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

use crate::check;

/// Files beside `mod.json` that go with a mod: what it is, and who may do what with it.
const BESIDE: [&str; 5] = [
    "LICENSE",
    "LICENSE.txt",
    "LICENSE.md",
    "README.md",
    "README.txt",
];

/// Every file of `folder`, as the pack names them.
fn files(folder: &Path, prefix: &str, found: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in
        std::fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))?
    {
        let entry = entry?;
        let kind = entry.file_type()?;
        let file = entry.file_name();
        let file = file
            .to_str()
            .with_context(|| format!("{} has a name that is not text", entry.path().display()))?;
        // What an editor or a system leaves behind is no part of the mod, and a link is not
        // followed: the client would not.
        if file.starts_with('.') || file == "Thumbs.db" || kind.is_symlink() {
            continue;
        }
        let name = format!("{prefix}/{file}");
        if kind.is_dir() {
            files(&entry.path(), &name, found)?;
        } else {
            found.push((name, entry.path()));
        }
    }
    Ok(())
}

/// Checks the mod in `folder` and packs it. False, with nothing written, if it is not sound.
pub fn pack(folder: &Path, target: Option<PathBuf>) -> Result<bool> {
    ensure!(folder.is_dir(), "{} is not a folder", folder.display());
    let report = check::check(folder)?;
    report.print();
    if !report.sound() {
        println!("nothing was written");
        return Ok(false);
    }
    let mut found = Vec::new();
    for name in ["scripts", "assets"] {
        if folder.join(name).is_dir() {
            files(&folder.join(name), name, &mut found)?;
        }
    }
    for name in BESIDE {
        if folder.join(name).is_file() {
            found.push((name.to_owned(), folder.join(name)));
        }
    }
    found.sort();
    found.insert(0, ("mod.json".to_owned(), folder.join("mod.json")));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, path) in &found {
        zip.start_file(name.as_str(), options)?;
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        zip.write_all(&bytes)?;
    }
    let bytes = zip.finish()?.into_inner();
    let manifest = &report.pack.manifest;
    let target = target
        .unwrap_or_else(|| PathBuf::from(format!("{}-{}.oxmod", manifest.id, manifest.version)));
    // Written beside its place and moved there once the client's own reader has had it: a
    // file that would not load never takes the place of one that does.
    let partial = target.with_extension("oxmod.part");
    std::fs::write(&partial, &bytes).with_context(|| format!("writing {}", partial.display()))?;
    let read = check::check(&partial);
    match read {
        Ok(read) if read.sound() && read.pack.scripts == report.pack.scripts => {
            std::fs::rename(&partial, &target)
                .with_context(|| format!("writing {}", target.display()))?;
        }
        other => {
            let _ = std::fs::remove_file(&partial);
            other.context("the packed file does not read back")?;
            anyhow::bail!("the packed file does not read back as the folder");
        }
    }
    println!(
        "wrote {} ({} files, {} bytes)",
        target.display(),
        found.len(),
        bytes.len()
    );
    Ok(true)
}
