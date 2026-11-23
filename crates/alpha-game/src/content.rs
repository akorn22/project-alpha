//! Loading mods into a Bevy resource.
//!
//! All the parsing and validation lives in `alpha-content`; this plugin only
//! decides *where* mods come from, logs the report, and drives the state
//! machine around it. Reloading is a full re-read: cheap at this scale, and it
//! means a modder can edit data and press F5 without restarting the game.

use alpha_content::{ContentDb, LoadReport, load_mods};
use bevy::prelude::*;
use std::path::{Path, PathBuf};

use crate::state::AppState;

pub struct ContentPlugin;

impl Plugin for ContentPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Reload), reload);
    }
}

#[derive(Resource)]
pub struct GameContent {
    pub report: LoadReport,
    pub root: PathBuf,
}

impl GameContent {
    pub fn db(&self) -> &ContentDb {
        &self.report.db
    }
}

/// Where mods are read from, in order:
///
/// 1. `$ALPHA_MODS`, if set.
/// 2. `./assets/mods` (running from the repository root).
/// 3. `<crate>/assets/mods` (running from anywhere else; baked in at build time,
///    which is fine for development and wrong for packaging).
pub fn mods_root() -> PathBuf {
    if let Ok(path) = std::env::var("ALPHA_MODS") {
        return PathBuf::from(path);
    }
    let from_cwd = Path::new("assets/mods");
    if from_cwd.is_dir() {
        return from_cwd.to_path_buf();
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods")
}

fn reload(mut commands: Commands, mut next: ResMut<NextState<AppState>>) {
    let root = mods_root();
    let report = load_mods(&root);

    for error in &report.errors {
        error!("content: {error}");
    }
    for warning in &report.warnings {
        warn!("content: {warning}");
    }
    info!("loaded {} from {}", report.summary(), root.display());

    let playable = report.db.default_scenario().is_some();
    commands.insert_resource(GameContent { report, root });
    next.set(if playable {
        AppState::MainMenu
    } else {
        AppState::Boot
    });
}
