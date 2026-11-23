//! Every way loading content can go wrong, with the file that caused it.
//!
//! The loader never stops at the first bad file: it collects errors so a
//! modder sees every problem in one run. Errors that only make one definition
//! unusable still let the rest of the content set load. The game logs both
//! lists on start-up.

use crate::defs::DefinitionKey;
use crate::id::ModId;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}: {source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: ron::error::SpannedError,
    },

    #[error("{}: {message}", path.display())]
    Manifest { path: PathBuf, message: String },

    #[error("mod `{mod_id}` depends on `{missing}`, which is not installed or disabled")]
    MissingDependency { mod_id: ModId, missing: ModId },

    #[error("mod load order contains a cycle: {mods:?}")]
    DependencyCycle { mods: Vec<ModId> },

    #[error(
        "mod `{mod_id}` targets content API v{found}, but this build supports v{supported}; update the game or use an older mod"
    )]
    ApiVersion {
        mod_id: ModId,
        found: u32,
        supported: u32,
    },

    #[error(
        "mod `{mod_id}` targets content API v{found}, but this build requires v{minimum} or newer; update the mod"
    )]
    ApiVersionTooOld {
        mod_id: ModId,
        found: u32,
        minimum: u32,
    },

    /// Warning: a later mod replaces an existing definition.
    #[error(
        "{}: {key} from mod `{previous}` is overridden by mod `{current}`; the later mod wins",
        path.display()
    )]
    Override {
        path: PathBuf,
        key: DefinitionKey,
        previous: ModId,
        current: ModId,
    },

    /// Warning: an ID that does not start with its mod's ID, which risks
    /// accidental collisions with other mods.
    #[error(
        "{}: {key} is defined by mod `{mod_id}` but its ID is not prefixed with it (expected `{mod_id}.…`)",
        path.display()
    )]
    UnprefixedId {
        path: PathBuf,
        key: DefinitionKey,
        mod_id: ModId,
    },

    #[error("{}: {key}: {message}", path.display())]
    Invalid {
        path: PathBuf,
        key: DefinitionKey,
        message: String,
    },

    #[error("{message}")]
    General { message: String },
}

impl ContentError {
    pub fn general(message: impl Into<String>) -> Self {
        Self::General {
            message: message.into(),
        }
    }
}
