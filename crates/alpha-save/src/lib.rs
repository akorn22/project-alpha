//! Campaign save files.
//!
//! A save is a RON text file: a schema [`VERSION`], a fingerprint of the content
//! it was made with, and the campaign's [`Snapshot`]. The system itself is not
//! stored, only what changed since a fresh start (see `alpha-campaign`), so a
//! save is only valid against the content it was made with; the fingerprint
//! makes that a clear refusal instead of a corrupted game.
//!
//! # Changing the format
//!
//! Bump [`VERSION`] and add a step to [`upgrade`] that turns the old text into
//! the next version's, one version at a time, so a save from any older version
//! reaches the current one. Nothing is released yet, so there is only version 1.

use alpha_campaign::{Campaign, RestoreError, Snapshot};
use alpha_content::ContentDb;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

/// The schema version this build writes.
pub const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SaveFile {
    version: u32,
    /// [`ContentDb::fingerprint`] when the save was made.
    fingerprint: u64,
    snapshot: Snapshot,
}

/// Just enough of a save to decide whether to read the rest.
#[derive(Deserialize)]
struct Header {
    version: u32,
    fingerprint: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("you cannot save during a fight")]
    InEncounter,
    #[error("could not write the save: {0}")]
    Encode(#[from] ron::Error),
    #[error("{0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the save file is damaged: {0}")]
    Damaged(#[from] ron::error::SpannedError),
    #[error(
        "the save is from a newer version of the game (format {found}, this build reads up to {supported})"
    )]
    TooNew { found: u32, supported: u32 },
    #[error("the save is in an old format (version {0}) that this build cannot read")]
    Unsupported(u32),
    #[error("the save was made with different content; load it with the mods it was saved with")]
    ContentChanged,
    #[error(transparent)]
    Restore(#[from] RestoreError),
}

/// The text of a save of `campaign`.
///
/// # Errors
/// During an encounter, which a save does not hold, or when the campaign cannot
/// be written (not expected for real campaigns).
pub fn to_text(db: &ContentDb, campaign: &Campaign) -> Result<String, SaveError> {
    if campaign.encounter().is_some() {
        return Err(SaveError::InEncounter);
    }
    let file = SaveFile {
        version: VERSION,
        fingerprint: db.fingerprint(),
        snapshot: campaign.snapshot(),
    };
    Ok(ron::ser::to_string_pretty(&file, PrettyConfig::default())?)
}

/// Bring a save from an older format up to [`VERSION`]. There is nothing older
/// yet.
fn upgrade(version: u32, text: &str) -> Result<String, LoadError> {
    match version {
        VERSION => Ok(text.to_owned()),
        v if v > VERSION => Err(LoadError::TooNew {
            found: v,
            supported: VERSION,
        }),
        v => Err(LoadError::Unsupported(v)),
    }
}

/// The campaign saved in `text`.
///
/// # Errors
/// When the text is damaged, from another format version or other content, or
/// does not fit the content.
pub fn from_text(db: &ContentDb, text: &str) -> Result<Campaign, LoadError> {
    let header: Header = ron::from_str(text)?;
    let text = upgrade(header.version, text)?;
    if header.fingerprint != db.fingerprint() {
        return Err(LoadError::ContentChanged);
    }
    let file: SaveFile = ron::from_str(&text)?;
    Ok(Campaign::restore(db, file.snapshot)?)
}

/// Write `text` to `path`, replacing any save there only once the new one is
/// fully on disk, so a crash cannot leave half a save.
///
/// # Errors
/// When the file or its folder cannot be written.
pub fn write(path: &Path, text: &str) -> Result<(), SaveError> {
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("ron.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

/// Save `campaign` to `path`.
///
/// # Errors
/// As [`to_text`] and [`write`].
pub fn save(db: &ContentDb, campaign: &Campaign, path: &Path) -> Result<(), SaveError> {
    write(path, &to_text(db, campaign)?)
}

/// Load the campaign saved at `path`.
///
/// # Errors
/// As [`from_text`], and when the file cannot be read.
pub fn load(db: &ContentDb, path: &Path) -> Result<Campaign, LoadError> {
    from_text(db, &fs::read_to_string(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::{StationId, TimeSpeed, generate};
    use alpha_content::load_mods;
    use glam::DVec2;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    fn played(db: &ContentDb) -> Campaign {
        let mut campaign = Campaign::new(db, generate(db, 5).unwrap(), None).unwrap();
        campaign.dock(StationId(0)).unwrap().undock();
        campaign.speed = TimeSpeed::X100;
        for _ in 0..4000 {
            campaign.step(DVec2::ZERO);
        }
        let fitting = campaign.ships[0].loadout[0].clone();
        campaign.ships[0].condition = Some(alpha_content::prelude::ShipCondition {
            structure: 0.37,
            armor: Vec::new(),
            modules: vec![alpha_content::prelude::ModuleCondition {
                mount: fitting.mount,
                module: fitting.module,
                health: 0.1,
                offline: true,
            }],
        });
        campaign
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("alpha-save-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_saved_campaign_loads_back_the_same() {
        let db = db();
        let campaign = played(&db);
        let text = to_text(&db, &campaign).unwrap();
        assert!(text.starts_with("(\n    version: 1,"));
        assert_eq!(from_text(&db, &text).unwrap(), campaign);
    }

    #[test]
    fn a_campaign_in_a_fight_is_not_saved() {
        let db = db();
        let mut campaign = played(&db);
        let target = campaign.fleets[0].id;
        campaign.fleet.position = campaign.fleets[0].position;
        campaign.engage(target).unwrap();
        assert!(matches!(
            to_text(&db, &campaign),
            Err(SaveError::InEncounter)
        ));
    }

    #[test]
    fn saving_to_a_file_replaces_the_old_one() {
        let db = db();
        let dir = scratch("file");
        let path = dir.join("nested/campaign.ron");
        let mut campaign = played(&db);
        save(&db, &campaign, &path).unwrap();
        assert!(
            !path.with_extension("ron.tmp").exists(),
            "no temporary left behind"
        );
        assert_eq!(load(&db, &path).unwrap(), campaign);

        campaign.player.credits += 123;
        save(&db, &campaign, &path).unwrap();
        assert_eq!(
            load(&db, &path).unwrap().player.credits,
            campaign.player.credits
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_that_cannot_be_trusted_are_refused() {
        let db = db();
        let campaign = played(&db);
        let text = to_text(&db, &campaign).unwrap();

        let newer = text.replacen("version: 1,", "version: 99,", 1);
        assert!(matches!(
            from_text(&db, &newer),
            Err(LoadError::TooNew { found: 99, .. })
        ));
        let older = text.replacen("version: 1,", "version: 0,", 1);
        assert!(matches!(
            from_text(&db, &older),
            Err(LoadError::Unsupported(0))
        ));

        let other_content = text.replacen(
            &format!("fingerprint: {},", db.fingerprint()),
            "fingerprint: 12345,",
            1,
        );
        assert!(matches!(
            from_text(&db, &other_content),
            Err(LoadError::ContentChanged)
        ));

        assert!(matches!(
            from_text(&db, "this is not a save"),
            Err(LoadError::Damaged(_))
        ));
        assert!(matches!(
            from_text(&db, &text[..text.len() / 2]),
            Err(LoadError::Damaged(_))
        ));
        assert!(matches!(
            load(&db, &scratch("missing").join("nothing.ron")),
            Err(LoadError::Io(_))
        ));
    }
}
