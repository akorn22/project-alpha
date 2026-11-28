//! The campaign log: what happened, kept for the player to read back. Entries
//! can name a station, fleet or star system, so the UI can take the player
//! there. Later world events go in the same list.

use crate::campaign::Campaign;
use crate::fleets::FleetId;
use crate::system::{Location, StationId, SystemId};
use serde::{Deserialize, Serialize};

/// Entries kept; the oldest are dropped past this.
const LOG_LIMIT: usize = 400;

/// What an entry is about, for filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogKind {
    Contract,
    Combat,
    Trade,
    /// Everything else that happens in the world, and notes about the game.
    World,
}

impl LogKind {
    /// Every kind, in the order the UI lists them.
    pub const ALL: [LogKind; 4] = [
        LogKind::Contract,
        LogKind::Combat,
        LogKind::Trade,
        LogKind::World,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            LogKind::Contract => "Jobs",
            LogKind::Combat => "Combat",
            LogKind::Trade => "Trade",
            LogKind::World => "World",
        }
    }
}

/// A place or fleet an entry is about.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Subject {
    Station { system: Location, id: StationId },
    Fleet(FleetId),
    System(SystemId),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    /// The game day it happened.
    pub day: f64,
    pub kind: LogKind,
    pub text: String,
    pub subject: Option<Subject>,
    /// How many times in a row it happened (an identical entry on the same
    /// day is counted instead of written again).
    #[serde(default = "one")]
    pub count: u32,
}

fn one() -> u32 {
    1
}

fn same_day(a: f64, b: f64) -> bool {
    (a.floor() - b.floor()).abs() < 0.5
}

impl Campaign {
    /// Write an entry in the log, dated now.
    pub fn log(&mut self, kind: LogKind, text: impl Into<String>, subject: Option<Subject>) {
        let text = text.into();
        // The same thing again, the same day: count it, do not repeat it.
        if let Some(last) = self.log.last_mut()
            && last.kind == kind
            && last.text == text
            && last.subject == subject
            && same_day(last.day, self.day)
        {
            last.count += 1;
            last.day = self.day;
            return;
        }
        self.log.push(LogEntry {
            day: self.day,
            kind,
            text,
            subject,
            count: 1,
        });
        if self.log.len() > LOG_LIMIT {
            let extra = self.log.len() - LOG_LIMIT;
            self.log.drain(..extra);
            self.toasted = self.toasted.saturating_sub(extra);
        }
    }

    /// Everything in the log, oldest first.
    #[must_use]
    pub fn log_entries(&self) -> &[LogEntry] {
        &self.log
    }

    /// The entries written since the last call, for a notice on screen.
    pub fn take_unseen(&mut self) -> Vec<LogEntry> {
        let fresh = self.log[self.toasted.min(self.log.len())..].to_vec();
        self.toasted = self.log.len();
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::load_mods;
    use std::path::Path;

    fn campaign() -> Campaign {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let db = load_mods(&root).db;
        Campaign::new_galaxy(&db, 11).unwrap()
    }

    #[test]
    fn entries_are_kept_dated_and_handed_out_once_for_notices() {
        let mut campaign = campaign();
        campaign.day = 3.5;
        campaign.log(LogKind::World, "Something happened.", None);
        campaign.log(
            LogKind::Combat,
            "A fight.",
            Some(Subject::Fleet(FleetId(1))),
        );
        assert_eq!(campaign.log_entries().len(), 2);
        assert!((campaign.log_entries()[0].day - 3.5).abs() < f64::EPSILON);
        let fresh = campaign.take_unseen();
        assert_eq!(fresh.len(), 2);
        assert!(campaign.take_unseen().is_empty(), "handed out once");
        campaign.log(LogKind::World, "More.", None);
        assert_eq!(campaign.take_unseen().len(), 1);
        assert_eq!(campaign.log_entries().len(), 3, "the log keeps them");
    }

    #[test]
    fn the_same_thing_twice_in_a_day_is_counted_not_repeated() {
        let mut campaign = campaign();
        campaign.day = 5.1;
        for _ in 0..3 {
            campaign.log(LogKind::Trade, "Sold 1 Food for 26", None);
        }
        campaign.log(LogKind::Trade, "Sold 10 Food for 267", None);
        campaign.log(LogKind::Trade, "Sold 1 Food for 26", None);
        let entries = campaign.log_entries();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].count, 3);
        assert_eq!(entries[2].count, 1, "something else came between");
        campaign.day = 6.2;
        campaign.log(LogKind::Trade, "Sold 1 Food for 26", None);
        assert_eq!(campaign.log_entries().len(), 4, "a new day, a new entry");
    }

    #[test]
    fn the_log_drops_its_oldest_entries_past_the_limit() {
        let mut campaign = campaign();
        for index in 0..LOG_LIMIT + 10 {
            campaign.log(LogKind::World, format!("{index}"), None);
        }
        assert_eq!(campaign.log_entries().len(), LOG_LIMIT);
        assert_eq!(campaign.log_entries()[0].text, "10");
        let fresh = campaign.take_unseen();
        assert_eq!(fresh.len(), LOG_LIMIT, "what was dropped is not handed out");
    }
}
