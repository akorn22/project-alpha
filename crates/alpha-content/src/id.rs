//! Typed identifiers for content definitions.
//!
//! IDs are lowercase, dot-separated strings like `base.ship.kestrel`. The
//! convention is to prefix every ID with the ID of the mod that defines it, so
//! that two mods can never collide by accident. IDs are validated when parsed,
//! which means a typo in a data file is a load error instead of a silent
//! `None` somewhere in the game.
//!
//! All IDs deref to `str` and are `Ord`, so they can key a `BTreeMap` for
//! deterministic iteration (useful for menus, tests and future replays).

use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

/// Why an identifier was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("id is empty")]
    Empty,
    #[error("id is too long ({0} characters, at most {MAX_ID_LEN} allowed)")]
    TooLong(usize),
    #[error("id `{0}` must not contain `..`, leading or trailing `.`")]
    EmptySegment(String),
    #[error("id `{0}` may only contain lowercase ASCII letters, digits, `.`, `_` and `-`")]
    InvalidCharacter(String),
    #[error("id `{0}` must start with a lowercase ASCII letter or digit")]
    InvalidStart(String),
}

pub const MAX_ID_LEN: usize = 96;

/// Validate the shared ID grammar.
///
/// # Errors
///
/// Returns [`IdError`] when the ID is empty, too long, contains invalid
/// characters, has empty segments or does not start correctly.
pub fn validate_id(raw: &str) -> Result<(), IdError> {
    if raw.is_empty() {
        return Err(IdError::Empty);
    }
    if raw.len() > MAX_ID_LEN {
        return Err(IdError::TooLong(raw.len()));
    }
    let first = raw.as_bytes()[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(IdError::InvalidStart(raw.to_owned()));
    }
    for segment in raw.split('.') {
        if segment.is_empty() {
            return Err(IdError::EmptySegment(raw.to_owned()));
        }
    }
    for byte in raw.as_bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {}
            _ => return Err(IdError::InvalidCharacter(raw.to_owned())),
        }
    }
    Ok(())
}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Parse and validate an ID.
            ///
            /// # Errors
            ///
            /// Returns [`IdError`] when [`validate_id`] rejects the input.
            pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
                let raw = raw.into();
                validate_id(&raw)?;
                Ok(Self(raw))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = IdError;

            fn try_from(s: &str) -> Result<Self, Self::Error> {
                Self::new(s)
            }
        }
    };
}

define_id!(
    /// A playable hull: flight model, hull points, fitting points.
    ShipId
);
define_id!(
    /// A weapon profile: damage, cadence, projectile behaviour.
    WeaponId
);
define_id!(
    /// A fitted module that adds stats to a hull or carries a weapon.
    ModuleId
);
define_id!(
    /// A political/colour identity used for friend-or-foe and rendering.
    FactionId
);
define_id!(
    /// A combat setup: the player ship, hostiles and arena parameters.
    ScenarioId
);
define_id!(
    /// A global combat tuning ruleset.
    CombatId
);
define_id!(
    /// A tradable commodity.
    GoodId
);
define_id!(
    /// A kind of station: what it produces, consumes and offers.
    StationArchetypeId
);
define_id!(
    /// The parameters system generation draws from.
    SystemGenId
);
define_id!(
    /// The economy tuning ruleset.
    EconomyId
);
define_id!(
    /// How a new campaign begins: credits, ships and spare modules.
    CampaignStartId
);
define_id!(
    /// A kind of NPC fleet: its ships, role and speed.
    FleetTemplateId
);
define_id!(
    /// A premade ship fit offered by a mod.
    PrefitId
);
define_id!(
    /// A map hazard: what a zone of a star system does to a fleet.
    HazardId
);
define_id!(
    /// A mod package identifier.
    ModId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ids_parse() {
        for id in [
            "base",
            "base.ship.kestrel",
            "mymod-1.module.pulse_laser",
            "a.b.c",
            "0day",
        ] {
            assert!(ShipId::new(id).is_ok(), "{id} should be valid");
        }
    }

    #[test]
    fn invalid_ids_are_rejected() {
        for id in ["", ".", ".a", "a.", "a..b", "Base.Ship", "base ship", "ü"] {
            assert!(ShipId::new(id).is_err(), "{id} should be invalid");
        }
    }

    #[test]
    fn ids_are_borrowable_as_str() {
        let id = ShipId::new("base.ship.kestrel").unwrap();
        let borrowed: &str = id.borrow();
        assert_eq!(borrowed, "base.ship.kestrel");
    }
}
