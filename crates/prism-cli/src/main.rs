//! `prism-cli`: the library's commands on this process's own streams.
fn main() {
    let args = std::env::args().skip(1).collect();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    if let Err(e) = prism_cli::run(args, &mut stdin.lock(), &mut stdout.lock()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
