//! Which actions a person uses most, and which they pinned to the top.
//!
//! Only an action's identifier, how much it is used, when it was last used and
//! whether it is pinned are kept. Commands, values, folders and machines are
//! never part of it. This module is pure: the application owns the file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::validation::{is_action_id, MAX_ACTIONS};

pub const ACTION_USAGE_SCHEMA_VERSION: u32 = 1;
/// Largest usage file that is read or written. It holds every record there can
/// be, with the longest identifiers.
pub const MAX_ACTION_USAGE_BYTES: usize = 256 * 1024;

/// After this long without use, past uses count for half.
const HALF_LIFE_MS: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1_000.0;
/// Uses beyond this change nothing a person could notice.
const MAX_WEIGHT: f64 = 1_000_000.0;
/// What is left of a use after about two months. Below it, a record of an action
/// that is no longer saved is dropped.
const FORGOTTEN_WEIGHT: f64 = 0.05;
/// The most that use can add to how well an action matches a search: less than
/// what sets a whole word apart from the start of one, more than a longer name or
/// a match in the command instead of the name takes away.
const MAX_SEARCH_BOOST: f64 = 40.0;

/// How an action stands at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionStanding {
    pub pinned: bool,
    /// How much it is used, where older uses count for less. Never negative.
    pub weight: f64,
}

impl ActionStanding {
    /// What its use adds to how well it matches a search.
    pub(super) fn search_boost(self) -> i32 {
        if self.pinned {
            return MAX_SEARCH_BOOST as i32;
        }
        // Grows fast for the first uses and then flattens, so a command used a
        // thousand times does not hide a clearly better match.
        (MAX_SEARCH_BOOST * self.weight / (self.weight + 3.0)) as i32
    }

    /// Order among actions that match equally well: pinned ones first, where
    /// they keep their place, then the most used.
    pub(super) fn order(self) -> (bool, u64) {
        let weight = if self.pinned {
            0.0
        } else {
            self.weight.max(0.0)
        };
        // Bits of numbers that are not negative sort like the numbers.
        (self.pinned, weight.to_bits())
    }
}

/// One thing to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageChange {
    Used { id: String, at_ms: u64 },
    Pinned { id: String, pinned: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageError {
    TooLarge,
    Malformed,
    /// Written by a later version. It is left as it is.
    NewerVersion,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionUsage {
    records: BTreeMap<String, Record>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Record {
    /// How much the action was used, as it stood at `last_used_ms`.
    weight: f64,
    last_used_ms: u64,
    pinned: bool,
}

#[derive(Deserialize)]
struct Header {
    schema_version: u32,
}

#[derive(Serialize, Deserialize)]
struct Document {
    schema_version: u32,
    actions: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    #[serde(default)]
    uses: f64,
    #[serde(default)]
    last_used_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
}

impl Record {
    fn weight_at(self, now_ms: u64) -> f64 {
        // A clock that was set back must not make a use count for more.
        let elapsed = now_ms.saturating_sub(self.last_used_ms) as f64;
        self.weight * (-elapsed / HALF_LIFE_MS).exp2()
    }

    fn is_empty(self) -> bool {
        !self.pinned && self.weight <= 0.0
    }
}

impl ActionUsage {
    /// Reads what was saved. A record that makes no sense is left out, so one bad
    /// line never costs a person their pins.
    pub fn parse(bytes: &[u8]) -> Result<Self, UsageError> {
        if bytes.len() > MAX_ACTION_USAGE_BYTES {
            return Err(UsageError::TooLarge);
        }
        let header: Header =
            serde_json::from_slice(bytes).map_err(|_| UsageError::Malformed)?;
        if header.schema_version > ACTION_USAGE_SCHEMA_VERSION {
            return Err(UsageError::NewerVersion);
        }
        let document: Document =
            serde_json::from_slice(bytes).map_err(|_| UsageError::Malformed)?;
        let records = document
            .actions
            .into_iter()
            .filter(|entry| is_action_id(&entry.id) && entry.uses.is_finite())
            .map(|entry| {
                let record = Record {
                    weight: entry.uses.clamp(0.0, MAX_WEIGHT),
                    last_used_ms: entry.last_used_ms,
                    pinned: entry.pinned,
                };
                (entry.id, record)
            })
            .filter(|(_, record)| !record.is_empty())
            .take(MAX_ACTIONS)
            .collect();
        Ok(Self { records })
    }

    pub fn to_json(&self) -> Result<Vec<u8>, UsageError> {
        let document = Document {
            schema_version: ACTION_USAGE_SCHEMA_VERSION,
            actions: self
                .records
                .iter()
                .map(|(id, record)| Entry {
                    id: id.clone(),
                    uses: record.weight,
                    last_used_ms: record.last_used_ms,
                    pinned: record.pinned,
                })
                .collect(),
        };
        let bytes = serde_json::to_vec(&document).map_err(|_| UsageError::Malformed)?;
        if bytes.len() > MAX_ACTION_USAGE_BYTES {
            return Err(UsageError::TooLarge);
        }
        Ok(bytes)
    }

    pub fn standing(&self, id: &str, now_ms: u64) -> ActionStanding {
        self.records
            .get(id)
            .map_or_else(ActionStanding::default, |record| ActionStanding {
                pinned: record.pinned,
                weight: record.weight_at(now_ms),
            })
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.records.get(id).is_some_and(|record| record.pinned)
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn apply(&mut self, change: &UsageChange) {
        let (UsageChange::Used { id, .. } | UsageChange::Pinned { id, .. }) = change;
        if !is_action_id(id) {
            return;
        }
        let record = self.records.entry(id.clone()).or_default();
        match change {
            UsageChange::Used { at_ms, .. } => {
                record.weight = (record.weight_at(*at_ms) + 1.0).min(MAX_WEIGHT);
                record.last_used_ms = *at_ms;
            }
            UsageChange::Pinned { pinned, .. } => record.pinned = *pinned,
        }
        if record.is_empty() {
            self.records.remove(id);
        }
    }

    /// Forgets what is no longer worth keeping: an action that is not `saved` and
    /// was not used for about two months, and then the least used ones while
    /// there are more records than actions can be saved.
    pub fn tidy(&mut self, now_ms: u64, saved: impl Fn(&str) -> bool) {
        self.records.retain(|id, record| {
            record.weight_at(now_ms) >= FORGOTTEN_WEIGHT || saved(id)
        });
        let extra = self.records.len().saturating_sub(MAX_ACTIONS);
        if extra > 0 {
            let mut least_used: Vec<(bool, u64, String)> = self
                .records
                .iter()
                .map(|(id, record)| {
                    let weight = record.weight_at(now_ms).max(0.0);
                    (record.pinned, weight.to_bits(), id.clone())
                })
                .collect();
            least_used.sort_unstable();
            for (_, _, id) in least_used.into_iter().take(extra) {
                self.records.remove(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1_000;
    const NOW: u64 = 1_000 * DAY;

    fn used(id: &str, at_ms: u64) -> UsageChange {
        UsageChange::Used {
            id: id.to_owned(),
            at_ms,
        }
    }

    fn pin(id: &str, pinned: bool) -> UsageChange {
        UsageChange::Pinned {
            id: id.to_owned(),
            pinned,
        }
    }

    #[test]
    fn a_habit_outranks_one_recent_use_and_fades_when_it_stops() {
        let mut usage = ActionUsage::default();
        for day in 0..10 {
            usage.apply(&used("daily", NOW + day * DAY));
        }
        let today = NOW + 10 * DAY;
        usage.apply(&used("once", today));
        let weight = |usage: &ActionUsage, id: &str, at| usage.standing(id, at).weight;
        assert!(weight(&usage, "daily", today) > weight(&usage, "once", today));
        // Three months later the old habit is behind something used now and then.
        let later = today + 90 * DAY;
        usage.apply(&used("once", later));
        assert!(weight(&usage, "once", later) > weight(&usage, "daily", later));
    }

    #[test]
    fn a_clock_set_back_never_makes_a_use_count_for_more() {
        let mut usage = ActionUsage::default();
        usage.apply(&used("one", NOW + 400 * DAY));
        assert_eq!(usage.standing("one", NOW).weight, 1.0);
        usage.apply(&used("one", NOW));
        // The clock is right again: the record is no longer in the future.
        assert!(usage.standing("one", NOW + 14 * DAY).weight < 1.01);
    }

    #[test]
    fn pins_keep_their_place_and_use_orders_the_rest() {
        let standing = |pinned, weight| ActionStanding { pinned, weight };
        assert_eq!(standing(true, 9.0).order(), standing(true, 0.0).order());
        assert!(standing(true, 0.0).order() > standing(false, 900.0).order());
        assert!(standing(false, 2.5).order() > standing(false, 2.0).order());
        assert!(standing(false, 0.1).order() > standing(false, 0.0).order());
    }

    #[test]
    fn use_helps_a_search_without_hiding_a_better_match() {
        let boost = |weight| {
            ActionStanding {
                pinned: false,
                weight,
            }
            .search_boost()
        };
        assert_eq!(boost(0.0), 0);
        assert_eq!(boost(1.0), 10);
        assert!(boost(10.0) > boost(3.0));
        // A whole word is worth 50 more than the start of one.
        assert!(boost(MAX_WEIGHT) <= 40);
    }

    #[test]
    fn what_is_saved_is_read_back_and_says_nothing_about_commands() {
        let mut usage = ActionUsage::default();
        usage.apply(&used("show-logs", NOW));
        usage.apply(&pin("show-logs", true));
        usage.apply(&pin("restart", true));
        let bytes = usage.to_json().unwrap();
        assert_eq!(ActionUsage::parse(&bytes).unwrap(), usage);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for entry in value["actions"].as_array().unwrap() {
            for key in entry.as_object().unwrap().keys() {
                assert!(["id", "uses", "last_used_ms", "pinned"].contains(&key.as_str()));
            }
        }
        usage.apply(&pin("restart", false));
        assert!(!usage
            .to_json()
            .unwrap()
            .windows(7)
            .any(|at| at == b"restart"));
    }

    #[test]
    fn a_bad_record_costs_only_itself_and_a_bad_file_is_refused() {
        let usage = ActionUsage::parse(
            br#"{"schema_version":1,"actions":[
                {"id":"Not Valid","uses":3.0},
                {"id":"negative","uses":-4.0},
                {"id":"huge","uses":1e300,"last_used_ms":5},
                {"id":"kept","pinned":true,"later":"field"}
            ]}"#,
        )
        .unwrap();
        assert!(usage.is_pinned("kept"));
        assert_eq!(usage.standing("huge", 5).weight, MAX_WEIGHT);
        assert_eq!(usage.records.len(), 2);
        for (bytes, error) in [
            (&b"not json"[..], UsageError::Malformed),
            (
                br#"{"schema_version":1,"actions":7}"#,
                UsageError::Malformed,
            ),
            (
                br#"{"schema_version":2,"anything":7}"#,
                UsageError::NewerVersion,
            ),
            (
                &vec![b' '; MAX_ACTION_USAGE_BYTES + 1],
                UsageError::TooLarge,
            ),
        ] {
            assert_eq!(ActionUsage::parse(bytes), Err(error));
        }
    }

    #[test]
    fn old_records_of_deleted_actions_are_forgotten_and_the_rest_is_bounded() {
        let mut usage = ActionUsage::default();
        usage.apply(&used("deleted-long-ago", NOW));
        usage.apply(&used("deleted-today", NOW + 70 * DAY));
        usage.apply(&used("saved-unused", NOW));
        usage.apply(&pin("deleted-pin", true));
        usage.tidy(NOW + 70 * DAY, |id| id == "saved-unused");
        let kept: Vec<&str> = usage.records.keys().map(String::as_str).collect();
        assert_eq!(kept, ["deleted-today", "saved-unused"]);

        // The longest identifiers there can be still fit in the file.
        for index in 0..MAX_ACTIONS + 40 {
            let id = format!("{}{index:04}", "a".repeat(60));
            usage.apply(&used(&id, NOW + index as u64));
            usage.apply(&pin(&id, index < 10));
        }
        usage.tidy(NOW + 70 * DAY, |_| true);
        assert_eq!(usage.records.len(), MAX_ACTIONS);
        assert_eq!(usage.records.values().filter(|it| it.pinned).count(), 10);
        assert!(usage.to_json().is_ok());
    }
}
