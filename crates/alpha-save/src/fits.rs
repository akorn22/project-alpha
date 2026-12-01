//! The player's saved ship fits: named loadouts for a hull, kept in one file
//! next to the campaign saves. They belong to the player, not to a campaign,
//! so every campaign and scenario refit can use them. Which of a fit's modules
//! can be fitted is the refit's business; this only stores them.

use alpha_content::defs::{GroupSettingDef, MountFitting};
use alpha_content::id::ShipId;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path, path::PathBuf};

/// The longest fit name.
pub const MAX_FIT_NAME: usize = 32;
/// The most fits kept; a bigger library is a sign something is wrong.
pub const MAX_FITS: usize = 500;

/// Bumped when the file's layout changes.
const FITS_VERSION: u32 = 1;

/// A named loadout for one hull.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fit {
    pub name: String,
    pub ship: ShipId,
    pub loadout: Vec<MountFitting>,
    pub group_settings: Vec<GroupSettingDef>,
}

#[derive(Serialize, Deserialize)]
struct Library {
    version: u32,
    fits: Vec<Fit>,
}

#[derive(Debug, thiserror::Error)]
pub enum FitsError {
    #[error("a fit name is 1 to {MAX_FIT_NAME} letters, digits, spaces, '-' or '_'")]
    BadName,
    #[error("there are already {MAX_FITS} saved fits")]
    TooMany,
    #[error("the fits file is damaged ({0}); it was left alone")]
    Damaged(String),
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("could not write the fits: {0}")]
    Encode(#[from] ron::Error),
    #[error("{0}")]
    Write(#[from] crate::SaveError),
}

fn path(dir: &Path) -> PathBuf {
    dir.join("fits").join("fits.ron")
}

/// Every saved fit, by hull and then name. A missing file holds none.
///
/// # Errors
/// When the file cannot be read, is damaged or is from another version.
pub fn fits(dir: &Path) -> Result<Vec<Fit>, FitsError> {
    let text = match fs::read_to_string(path(dir)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let library: Library =
        ron::from_str(&text).map_err(|error| FitsError::Damaged(error.to_string()))?;
    if library.version != FITS_VERSION {
        return Err(FitsError::Damaged(format!(
            "version {} is not {FITS_VERSION}",
            library.version
        )));
    }
    let mut fits = library.fits;
    fits.sort_by(|a, b| (&a.ship, &a.name).cmp(&(&b.ship, &b.name)));
    Ok(fits)
}

fn store(dir: &Path, fits: Vec<Fit>) -> Result<(), FitsError> {
    let library = Library {
        version: FITS_VERSION,
        fits,
    };
    let text = ron::ser::to_string_pretty(&library, PrettyConfig::default())?;
    crate::write(&path(dir), &text)?;
    Ok(())
}

/// Save `fit`, replacing the one of the same name for the same hull.
///
/// # Errors
/// For a bad name, a full library, a damaged file (which is never overwritten)
/// or when the file cannot be written.
pub fn save_fit(dir: &Path, mut fit: Fit) -> Result<(), FitsError> {
    let trimmed = fit.name.trim().to_owned();
    fit.name = trimmed;
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if fit.name.is_empty()
        || fit.name.chars().count() > MAX_FIT_NAME
        || !fit.name.chars().all(allowed)
    {
        return Err(FitsError::BadName);
    }
    let mut all = fits(dir)?;
    all.retain(|other| !(other.ship == fit.ship && other.name == fit.name));
    if all.len() >= MAX_FITS {
        return Err(FitsError::TooMany);
    }
    all.push(fit);
    store(dir, all)
}

/// Delete the fit `name` of `ship`. Deleting one that is not there is fine.
///
/// # Errors
/// As [`save_fit`].
pub fn delete_fit(dir: &Path, ship: &ShipId, name: &str) -> Result<(), FitsError> {
    let mut all = fits(dir)?;
    let before = all.len();
    all.retain(|other| !(other.ship == *ship && other.name == name));
    if all.len() == before {
        return Ok(());
    }
    store(dir, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alpha-fits-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn fit(ship: &str, name: &str, module: &str) -> Fit {
        Fit {
            name: name.to_owned(),
            ship: ship.parse().unwrap(),
            loadout: vec![MountFitting {
                mount: "nose".to_owned(),
                module: module.parse().unwrap(),
                group: Some(2),
                autofire: None,
            }],
            group_settings: Vec::new(),
        }
    }

    #[test]
    fn fits_are_saved_replaced_listed_and_deleted_per_hull() {
        let dir = dir("library");
        assert_eq!(fits(&dir).unwrap(), Vec::new());
        save_fit(
            &dir,
            fit("base.ship.kestrel", "Brawler", "base.module.pulse_laser"),
        )
        .unwrap();
        save_fit(
            &dir,
            fit("base.ship.kestrel", "Sniper", "base.module.railgun"),
        )
        .unwrap();
        save_fit(
            &dir,
            fit("base.ship.tender", "Brawler", "base.module.pulse_laser"),
        )
        .unwrap();
        // The same hull and name is replaced; another hull's is not.
        save_fit(
            &dir,
            fit("base.ship.kestrel", " Brawler ", "base.module.autocannon"),
        )
        .unwrap();
        let all = fits(&dir).unwrap();
        assert_eq!(all.len(), 3);
        let brawler = all
            .iter()
            .find(|f| f.name == "Brawler" && f.ship.as_str() == "base.ship.kestrel")
            .unwrap();
        assert_eq!(brawler.loadout[0].module.as_str(), "base.module.autocannon");

        let kestrel: ShipId = "base.ship.kestrel".parse().unwrap();
        delete_fit(&dir, &kestrel, "Sniper").unwrap();
        delete_fit(&dir, &kestrel, "Not there").unwrap();
        assert_eq!(fits(&dir).unwrap().len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_names_and_damaged_files_are_refused_and_the_file_is_kept() {
        let dir = dir("damaged");
        let ship = "base.ship.kestrel";
        for name in ["", "   ", "a/b", &"x".repeat(MAX_FIT_NAME + 1)] {
            assert!(matches!(
                save_fit(&dir, fit(ship, name, "base.module.pulse_laser")),
                Err(FitsError::BadName)
            ));
        }
        fs::create_dir_all(dir.join("fits")).unwrap();
        fs::write(path(&dir), "nonsense").unwrap();
        assert!(matches!(fits(&dir), Err(FitsError::Damaged(_))));
        assert!(save_fit(&dir, fit(ship, "Fine", "base.module.pulse_laser")).is_err());
        assert_eq!(fs::read_to_string(path(&dir)).unwrap(), "nonsense");
        let _ = fs::remove_dir_all(&dir);
    }
}
