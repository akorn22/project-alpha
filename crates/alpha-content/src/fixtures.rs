//! A frozen copy of the shipped mods for tests.
//!
//! Tests that need real-looking content (ships, stations, a generated system)
//! load it from here, not from `alpha-game/assets/mods`, so tuning or growing
//! the shipped content cannot break them. Only `tests/shipped_content.rs`
//! reads the shipped mods, to check that they load.
//!
//! The copy lives in `crates/alpha-content/fixtures/mods`. When the data model
//! changes in a way the loader rejects, update the files here by hand; the
//! tests that load them say what is wrong.

use crate::{ContentDb, LoadReport, load_mods};
use std::path::PathBuf;

/// The folder holding the fixture mods.
#[must_use]
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/mods")
}

/// Load the fixture mods.
///
/// # Panics
/// When they do not load cleanly.
#[must_use]
pub fn load() -> LoadReport {
    let report = load_mods(&root());
    assert!(report.errors.is_empty(), "{:#?}", report.errors);
    report
}

/// The fixture content database.
///
/// # Panics
/// When the fixture mods do not load cleanly.
#[must_use]
pub fn db() -> ContentDb {
    load().db
}
