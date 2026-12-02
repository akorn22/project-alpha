//! Campaign save files.
//!
//! A save is a RON text file: a schema [`VERSION`], a fingerprint of the content
//! it was made with, and the campaign's [`Snapshot`]. The galaxy itself is not
//! stored, only what changed since a fresh start (see `alpha-campaign`), so a
//! save is only valid against the content it was made with; the fingerprint
//! makes that a clear refusal instead of a corrupted game.
//!
//! # Changing the format
//!
//! Bump [`VERSION`]. While the game is in alpha older saves are refused with a
//! clear message and nothing upgrades them (DECISIONS 0037); [`upgrade`] is
//! where steps would go once saves need to last.

use alpha_campaign::{Campaign, RestoreError, Snapshot};
use alpha_content::ContentDb;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub mod fits;

/// The schema version this build writes.
pub const VERSION: u32 = 9;

#[derive(Serialize, Deserialize)]
struct SaveFile {
    version: u32,
    /// [`ContentDb::fingerprint`] when the save was made.
    fingerprint: u64,
    info: SlotInfo,
    snapshot: Snapshot,
}

/// What a list of saves shows about each one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotInfo {
    pub system: String,
    /// Campaign days elapsed.
    pub day: f64,
    pub credits: i64,
}

/// Just enough of a save to decide whether to read the rest.
#[derive(Deserialize)]
struct Header {
    version: u32,
    fingerprint: u64,
}

/// The header of a save of this version, for listing.
#[derive(Deserialize)]
struct Listing {
    version: u32,
    info: SlotInfo,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("you cannot save during a fight or a mining run")]
    InEncounter,
    #[error("a save name is 1 to {MAX_NAME} letters, digits, spaces, '-' or '_'")]
    BadName,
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
    #[error("a save name is 1 to {MAX_NAME} letters, digits, spaces, '-' or '_'")]
    BadName,
}

/// The text of a save of `campaign`.
///
/// # Errors
/// During an encounter, which a save does not hold, or when the campaign cannot
/// be written (not expected for real campaigns).
pub fn to_text(db: &ContentDb, campaign: &Campaign) -> Result<String, SaveError> {
    if campaign.encounter().is_some() || campaign.mining().is_some() {
        return Err(SaveError::InEncounter);
    }
    let file = SaveFile {
        version: VERSION,
        fingerprint: db.fingerprint(),
        info: SlotInfo {
            system: campaign.here.system.name.clone(),
            day: campaign.day,
            credits: campaign.player.credits,
        },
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
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    // On disk before the rename, so a power cut cannot leave an empty save.
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    // shortcut: making the rename itself durable is best effort (opening a
    // folder is not possible on every platform);
    let folder = path.parent().filter(|f| !f.as_os_str().is_empty());
    if let Ok(folder) = fs::File::open(folder.unwrap_or(Path::new("."))) {
        let _ = folder.sync_all();
    }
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

/// The longest slot name.
pub const MAX_NAME: usize = 40;

/// The slot the game writes by itself.
pub const AUTOSAVE: &str = "autosave";

/// One save in a folder of slots.
#[derive(Debug, Clone)]
pub struct Slot {
    pub name: String,
    pub modified: SystemTime,
    /// What the save says about itself, or why it cannot be loaded by this build.
    pub info: Result<SlotInfo, String>,
}

fn slot_path(dir: &Path, name: &str) -> Result<PathBuf, SaveError> {
    let name = name.trim();
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if name.is_empty() || name.chars().count() > MAX_NAME || !name.chars().all(allowed) {
        return Err(SaveError::BadName);
    }
    Ok(dir.join(format!("{name}.ron")))
}

/// Every slot in `dir`, newest first. A missing folder holds none; files that
/// are not saves of this build are listed with the reason.
#[must_use]
pub fn slots(dir: &Path) -> Vec<Slot> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<Slot> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "ron" {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_owned();
            let modified = entry.metadata().ok()?.modified().ok()?;
            let info = fs::read_to_string(&path)
                .map_err(|error| error.to_string())
                .and_then(|text| read_info(&text));
            Some(Slot {
                name,
                modified,
                info,
            })
        })
        .collect();
    found.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    found
}

/// The newest slot of `slots` (as [`slots`] lists them, newest first) that
/// this build can read.
#[must_use]
pub fn newest_loadable(slots: &[Slot]) -> Option<&Slot> {
    slots.iter().find(|slot| slot.info.is_ok())
}

/// A save is several megabytes, so a save of this version is parsed once; only
/// one that does not read as a listing is parsed again to tell why.
fn read_info(text: &str) -> Result<SlotInfo, String> {
    let old = |version| format!("old format (version {version})");
    match ron::from_str::<Listing>(text) {
        Ok(listing) if listing.version == VERSION => Ok(listing.info),
        Ok(listing) => Err(old(listing.version)),
        Err(error) => match ron::from_str::<Header>(text) {
            Ok(header) if header.version != VERSION => Err(old(header.version)),
            _ => Err(error.to_string()),
        },
    }
}

/// Save `campaign` as slot `name` in `dir`.
///
/// # Errors
/// As [`save`], and for a name that is not a valid file name.
pub fn save_slot(
    db: &ContentDb,
    campaign: &Campaign,
    dir: &Path,
    name: &str,
) -> Result<(), SaveError> {
    save(db, campaign, &slot_path(dir, name)?)
}

/// Load slot `name` from `dir`.
///
/// # Errors
/// As [`load`], and for an invalid name.
pub fn load_slot(db: &ContentDb, dir: &Path, name: &str) -> Result<Campaign, LoadError> {
    load(db, &slot_path(dir, name).map_err(|_| LoadError::BadName)?)
}

/// Delete slot `name` from `dir`.
///
/// # Errors
/// When the name is invalid or the file cannot be removed.
pub fn delete_slot(dir: &Path, name: &str) -> Result<(), SaveError> {
    Ok(fs::remove_file(slot_path(dir, name)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::{StationId, TimeSpeed, generate};

    use glam::DVec2;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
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
        assert!(text.starts_with("(\n    version: 9,"));
        assert_eq!(from_text(&db, &text).unwrap(), campaign);
    }

    #[test]
    fn a_campaign_in_a_fight_is_not_saved() {
        let db = db();
        let mut campaign = played(&db);
        let target = campaign.here.fleets[0].id;
        campaign.fleet.position = campaign.here.fleets[0].position;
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

        let newer = text.replacen("version: 9,", "version: 99,", 1);
        assert!(matches!(
            from_text(&db, &newer),
            Err(LoadError::TooNew { found: 99, .. })
        ));
        let older = text.replacen("version: 9,", "version: 1,", 1);
        assert!(matches!(
            from_text(&db, &older),
            Err(LoadError::Unsupported(1))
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

    #[test]
    fn slots_list_newest_first_with_their_header() {
        let db = db();
        let dir = scratch("slots");
        let mut campaign = played(&db);
        assert!(slots(&dir).is_empty());
        save_slot(&db, &campaign, &dir, "first").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        campaign.player.credits = 777;
        save_slot(&db, &campaign, &dir, "second one").unwrap();
        fs::write(dir.join("broken.ron"), "nonsense").unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();

        let listed = slots(&dir);
        let names: Vec<_> = listed.iter().map(|slot| slot.name.as_str()).collect();
        assert_eq!(listed.len(), 3, "{names:?}");
        assert_eq!(names[0], "broken", "{names:?}");
        let second = listed.iter().find(|s| s.name == "second one").unwrap();
        let info = second.info.as_ref().unwrap();
        assert_eq!(info.credits, 777);
        assert_eq!(info.system, campaign.here.system.name);
        assert!(
            listed
                .iter()
                .find(|s| s.name == "broken")
                .unwrap()
                .info
                .is_err()
        );

        let old = to_text(&db, &campaign).unwrap().replacen(
            &format!("version: {VERSION},"),
            "version: 1,",
            1,
        );
        fs::write(dir.join("old.ron"), old).unwrap();
        let listed = slots(&dir);
        let old = listed.iter().find(|s| s.name == "old").unwrap();
        assert_eq!(old.info, Err("old format (version 1)".to_owned()));
        fs::remove_file(dir.join("old.ron")).unwrap();
        let listed = slots(&dir);
        assert_eq!(listed[0].name, "broken", "the newest file is unreadable");
        assert_eq!(
            newest_loadable(&listed).map(|slot| slot.name.as_str()),
            Some("second one"),
            "Continue skips it"
        );
        assert!(newest_loadable(&listed[..1]).is_none());

        assert_eq!(load_slot(&db, &dir, "second one").unwrap(), campaign);
        delete_slot(&dir, "first").unwrap();
        assert_eq!(slots(&dir).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn slot_names_cannot_leave_the_folder() {
        let db = db();
        let dir = scratch("names");
        let campaign = played(&db);
        for name in [
            "",
            "  ",
            "../escape",
            "a/b",
            "dot.dot",
            &"x".repeat(MAX_NAME + 1),
        ] {
            assert!(
                matches!(
                    save_slot(&db, &campaign, &dir, name),
                    Err(SaveError::BadName)
                ),
                "{name:?}"
            );
        }
        assert!(!dir.exists());
    }
}
