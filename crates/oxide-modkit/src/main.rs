//! `oxide-modkit`: checks a Lua mod as the client would before it is ever run, and packs it
//! into the `.oxmod` file players install.
//!
//! The rules are not written again here: the pack reader and the list of the API's functions
//! are the client's own source files, so the two cannot come to disagree.

// The client uses more of these two files than this tool does.
#[allow(dead_code)]
#[path = "../../oxide-client/src/modding/mod_pack.rs"]
mod mod_pack;
#[allow(dead_code)]
#[path = "../../oxide-client/src/modding/mod_api/registry.rs"]
mod registry;

/// Where the two find each other, in the client and here.
#[allow(unused_imports)] // the registry asks for it in tests alone
mod modding {
    pub(crate) use crate::mod_pack;
}

mod check;
mod pack;

use std::{path::PathBuf, process::ExitCode};

const USAGE: &str = "\
oxide-modkit: checks and packs mods for the Oxide client

  oxide-modkit check <mod>            a mod's folder, or an .oxmod file
  oxide-modkit pack <folder> [file]   checks it, then writes <id>-<version>.oxmod,
                                      or the file named";

fn run(arguments: &[String]) -> anyhow::Result<bool> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words[..] {
        ["check", path] => {
            let report = check::check(&PathBuf::from(path))?;
            report.print();
            Ok(report.sound())
        }
        ["pack", folder] => pack::pack(&PathBuf::from(folder), None),
        ["pack", folder, file] => pack::pack(&PathBuf::from(folder), Some(PathBuf::from(file))),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(true)
        }
        _ => {
            eprintln!("{USAGE}");
            Ok(false)
        }
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
