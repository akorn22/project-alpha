//! Validate a mod directory without launching the game.
//!
//! ```sh
//! cargo run -p alpha-content --bin alpha-validate -- crates/alpha-game/assets/mods
//! # or, with the default when run from the repository root:
//! cargo run -p alpha-content --bin alpha-validate
//! ```
//!
//! Exit code is `1` when there are content errors. Warnings (overrides,
//! unprefixed IDs, disabled mods) do not fail the run, which makes this usable
//! in CI and in a pre-commit hook.

use alpha_content::load_mods;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_root);

    println!("validating mods in {}", root.display());
    let report = load_mods(&root);
    println!("{}", report.summary());

    for warning in &report.warnings {
        println!("warning: {warning}");
    }
    for error in &report.errors {
        eprintln!("error: {error}");
    }

    if report.has_errors() {
        eprintln!(
            "\n{} error(s). The game would start with partial content, but fix these first.",
            report.errors.len()
        );
        ExitCode::FAILURE
    } else {
        println!("\ncontent OK");
        ExitCode::SUCCESS
    }
}

fn default_root() -> PathBuf {
    if let Ok(path) = std::env::var("ALPHA_MODS") {
        return PathBuf::from(path);
    }
    let cwd = PathBuf::from("crates/alpha-game/assets/mods");
    if cwd.is_dir() {
        return cwd;
    }
    let cwd = PathBuf::from("assets/mods");
    if cwd.is_dir() {
        return cwd;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods")
}
