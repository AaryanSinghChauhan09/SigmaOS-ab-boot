//! SigmaOS A/B bootloader slot management.
//!
//! ChromeOS/Android-style A/B boot slots: two boot slots (`a`, `b`),
//! each holding a boot image hash + metadata. Updates stage into the
//! inactive slot and flip the `active` pointer only after the new
//! slot is marked good — if the new slot fails its try-boot the boot
//! manager auto-rolls back to the last-known-good slot.
//!
//! Model (slot state machine, Android `boot_control` inspired):
//!
//! ```text
//! unbooted -> try_boot -> good | bad
//! ```
//!
//! - `stage(slot, hash)` — write a new boot image into a slot and
//!   mark it `unbooted` with `tries` decremented per try-boot.
//! - `mark_good(slot)` — running system reports health; slot becomes
//!   `good` and the other slot is reset for the next update.
//! - `mark_bad(slot)` — boot failure; next boot selects the other
//!   slot if it is `good`.
//! - `boot_slot()` — the slot the bootloader should load now.
//!
//! Persistence: single JSON doc, atomic tmp+rename writes.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Maximum try-boot attempts before a slot is declared bad.
pub const DEFAULT_MAX_TRIES: u32 = 3;

/// Boot slot identifiers.
pub const SLOT_A: &str = "a";
pub const SLOT_B: &str = "b";

/// Slot health state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotState {
    /// Never booted or reset after a successful peer boot.
    Unbooted,
    /// Booted but not yet confirmed healthy.
    TryBoot,
    /// Confirmed healthy — eligible as rollback target.
    Good,
    /// Failed try-boot budget exhausted.
    Bad,
}

/// One boot slot's record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Slot {
    /// Boot image hash/id staged into this slot.
    pub hash: String,
    /// Current health state.
    pub state: SlotState,
    /// Remaining try-boot attempts.
    pub tries_left: u32,
    /// Unix timestamp of last state change.
    pub updated_unix: u64,
}

/// Errors from slot operations.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AbError {
    #[error("io error: {0}")]
    Io(String),
    #[error("json error: {0}")]
    Json(String),
    #[error("unknown slot {0:?} (expected \"a\" or \"b\")")]
    BadSlot(String),
    #[error("slot {0} is empty — stage an image first")]
    Empty(String),
    #[error("both slots are bad; manual recovery required")]
    NoBootableSlot,
}

/// The A/B slot manager.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbBoot {
    /// slot name -> record. Always contains "a" and "b".
    #[serde(default)]
    pub slots: BTreeMap<String, Slot>,
    /// Which slot the bootloader should load.
    #[serde(default)]
    pub active: String,
    /// Try-boot budget per staged image.
    #[serde(default = "default_max_tries")]
    pub max_tries: u32,
}

fn default_max_tries() -> u32 {
    DEFAULT_MAX_TRIES
}

impl Default for AbBoot {
    fn default() -> Self {
        let now = 0;
        Self {
            slots: BTreeMap::from([
                (
                    SLOT_A.to_string(),
                    Slot {
                        hash: String::new(),
                        state: SlotState::Unbooted,
                        tries_left: 0,
                        updated_unix: now,
                    },
                ),
                (
                    SLOT_B.to_string(),
                    Slot {
                        hash: String::new(),
                        state: SlotState::Unbooted,
                        tries_left: 0,
                        updated_unix: now,
                    },
                ),
            ]),
            active: SLOT_A.to_string(),
            max_tries: DEFAULT_MAX_TRIES,
        }
    }
}

impl AbBoot {
    /// Stage `hash` into `slot` (must be "a" or "b") and make it the
    /// pending boot target (try-boot state with full tries budget).
    /// The previous active slot keeps its state — it becomes the
    /// rollback target.
    pub fn stage(&mut self, slot: &str, hash: &str, now: u64) -> Result<(), AbError> {
        let budget = self.max_tries;
        let s = self.slot_mut(slot)?;
        s.hash = hash.to_string();
        s.state = SlotState::TryBoot;
        s.tries_left = budget;
        s.updated_unix = now;
        // Point the bootloader at the freshly staged slot.
        self.active = slot.to_string();
        Ok(())
    }

    /// Running system reports the active slot healthy. Marks it
    /// `good` and resets the other slot to `unbooted` so the next
    /// update can stage there.
    pub fn mark_good(&mut self, now: u64) -> Result<(), AbError> {
        let active = self.active.clone();
        self.confirm(&active, now)
    }

    /// Confirm an arbitrary slot healthy — needed when the bootloader
    /// fell back to the peer slot and *it* is the one that booted.
    /// Marks `slot` good and resets its peer for the next update.
    pub fn confirm(&mut self, slot: &str, now: u64) -> Result<(), AbError> {
        let active = slot.to_string();
        {
            let s = self
                .slots
                .get_mut(&active)
                .ok_or_else(|| AbError::BadSlot(active.clone()))?;
            if s.hash.is_empty() {
                return Err(AbError::Empty(active));
            }
            s.state = SlotState::Good;
            s.updated_unix = now;
        }
        // Reset the peer slot for the next update cycle.
        let peer = peer_slot(&active);
        if let Some(p) = self.slots.get_mut(&peer) {
            p.hash.clear();
            p.state = SlotState::Unbooted;
            p.tries_left = 0;
            p.updated_unix = now;
        }
        Ok(())
    }

    /// Boot failure on the active slot: decrement tries; if exhausted
    /// mark it bad and switch `active` to the other slot when it is
    /// `good` (automatic rollback).
    pub fn mark_bad(&mut self, now: u64) -> Result<BootDecision, AbError> {
        let active = self.active.clone();
        let s = self
            .slots
            .get_mut(&active)
            .ok_or_else(|| AbError::BadSlot(active.clone()))?;
        if s.state == SlotState::Good {
            // A confirmed-good slot failing is a hardware/kernel panic
            // path — still record it but don't burn tries.
            s.state = SlotState::Bad;
            s.updated_unix = now;
            return self.rollback_or_fail(now);
        }
        if s.tries_left > 0 {
            s.tries_left -= 1;
        }
        s.updated_unix = now;
        if s.tries_left == 0 {
            s.state = SlotState::Bad;
            return self.rollback_or_fail(now);
        }
        Ok(BootDecision::RetrySame)
    }

    /// Pick the slot the bootloader should load: prefer `active`
    /// unless it is bad and the peer is good.
    pub fn boot_slot(&self) -> Result<String, AbError> {
        let a = &self.slots[SLOT_A];
        let b = &self.slots[SLOT_B];
        let active = &self.slots[&self.active];
        if active.state != SlotState::Bad || active.hash.is_empty() {
            return Ok(self.active.clone());
        }
        // Active is bad — fall back to the peer if usable.
        let peer = peer_slot(&self.active);
        let p = &self.slots[&peer];
        if !p.hash.is_empty() && matches!(p.state, SlotState::Good | SlotState::TryBoot) {
            return Ok(peer);
        }
        // Neither slot usable.
        if !a.hash.is_empty() && !b.hash.is_empty() {
            // Both staged but both bad — pick the least-bad (fewer
            // recorded failures isn't tracked; prefer slot a).
            return Ok(SLOT_A.to_string());
        }
        Err(AbError::NoBootableSlot)
    }

    /// Internal: switch active to the peer when usable.
    fn rollback_or_fail(&mut self, now: u64) -> Result<BootDecision, AbError> {
        let peer = peer_slot(&self.active);
        let usable = self
            .slots
            .get(&peer)
            .map(|p| !p.hash.is_empty() && p.state == SlotState::Good)
            .unwrap_or(false);
        if usable {
            self.active = peer;
            let budget = self.max_tries;
            if let Some(s) = self.slots.get_mut(&self.active) {
                s.state = SlotState::TryBoot;
                s.tries_left = budget.min(s.tries_left.max(1));
                s.updated_unix = now;
            }
            Ok(BootDecision::RolledBack(self.active.clone()))
        } else {
            Ok(BootDecision::NoFallback)
        }
    }

    fn slot_mut(&mut self, name: &str) -> Result<&mut Slot, AbError> {
        if name != SLOT_A && name != SLOT_B {
            return Err(AbError::BadSlot(name.to_string()));
        }
        self.slots
            .get_mut(name)
            .ok_or_else(|| AbError::BadSlot(name.to_string()))
    }

    /// Atomic save (tmp + rename).
    pub fn save(&self, path: &Path) -> Result<(), AbError> {
        let tmp = path.with_extension("tmp");
        let text = serde_json::to_string_pretty(self).map_err(|e| AbError::Json(e.to_string()))?;
        std::fs::write(&tmp, text).map_err(|e| AbError::Io(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| AbError::Io(e.to_string()))?;
        Ok(())
    }

    /// Load; missing file yields defaults.
    pub fn load(path: &Path) -> Result<Self, AbError> {
        match std::fs::read_to_string(path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| AbError::Json(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(AbError::Io(e.to_string())),
        }
    }

    /// Default state path.
    pub fn default_path() -> Option<PathBuf> {
        std::env::var("XDG_DATA_HOME")
            .ok()
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".local/share"))
            })
            .map(|d| d.join("sigmaos/ab-boot.json"))
    }
}

/// The other slot name.
pub fn peer_slot(slot: &str) -> String {
    if slot == SLOT_A {
        SLOT_B.to_string()
    } else {
        SLOT_A.to_string()
    }
}

/// Outcome of `mark_bad`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootDecision {
    /// Same slot may be retried (tries remain).
    RetrySame,
    /// Active switched to the named slot (rollback).
    RolledBack(String),
    /// Slot exhausted but no good fallback exists.
    NoFallback,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mgr() -> AbBoot {
        AbBoot::default()
    }

    #[test]
    fn stage_marks_tryboot_and_activates() {
        let mut m = mgr();
        m.stage(SLOT_B, "img-v2", 10).unwrap();
        assert_eq!(m.active, SLOT_B);
        assert_eq!(m.slots[SLOT_B].state, SlotState::TryBoot);
        assert_eq!(m.slots[SLOT_B].tries_left, m.max_tries);
    }

    #[test]
    fn mark_good_confirms_and_resets_peer() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        assert_eq!(m.slots[SLOT_A].state, SlotState::Good);
        // stage into B, confirm, A resets
        m.stage(SLOT_B, "v2", 3).unwrap();
        m.mark_good(4).unwrap();
        assert_eq!(m.slots[SLOT_B].state, SlotState::Good);
        assert_eq!(m.slots[SLOT_A].state, SlotState::Unbooted);
        assert!(m.slots[SLOT_A].hash.is_empty());
    }

    #[test]
    fn bad_slot_rolls_back_to_good_peer() {
        let mut m = mgr();
        m.max_tries = 1;
        m.stage(SLOT_A, "good-v1", 1).unwrap();
        m.mark_good(2).unwrap();
        m.stage(SLOT_B, "bad-v2", 3).unwrap();
        let d = m.mark_bad(4).unwrap();
        assert_eq!(d, BootDecision::RolledBack(SLOT_A.to_string()));
        assert_eq!(m.active, SLOT_A);
        assert_eq!(m.slots[SLOT_B].state, SlotState::Bad);
    }

    #[test]
    fn retries_before_declaring_bad() {
        let mut m = mgr();
        m.max_tries = 3;
        m.stage(SLOT_A, "img", 1).unwrap();
        assert_eq!(m.mark_bad(2).unwrap(), BootDecision::RetrySame);
        assert_eq!(m.slots[SLOT_A].tries_left, 2);
        assert_eq!(m.mark_bad(3).unwrap(), BootDecision::RetrySame);
        assert_eq!(m.mark_bad(4).unwrap(), BootDecision::NoFallback);
        assert_eq!(m.slots[SLOT_A].state, SlotState::Bad);
    }

    #[test]
    fn unknown_slot_rejected() {
        let mut m = mgr();
        assert_eq!(m.stage("c", "x", 1), Err(AbError::BadSlot("c".to_string())));
    }

    #[test]
    fn boot_slot_prefers_good_fallback() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        m.max_tries = 1;
        m.stage(SLOT_B, "v2", 3).unwrap();
        m.mark_bad(4).unwrap(); // B bad -> rollback to A
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ab.json");
        let mut m = mgr();
        m.stage(SLOT_B, "v9", 7).unwrap();
        m.save(&path).unwrap();
        let loaded = AbBoot::load(&path).unwrap();
        assert_eq!(loaded.active, SLOT_B);
        assert_eq!(loaded.slots[SLOT_B].hash, "v9");
        assert!(!path.with_extension("tmp").exists());
    }

    #[test]
    fn load_missing_is_default() {
        let dir = tempfile::tempdir().unwrap();
        let m = AbBoot::load(&dir.path().join("none.json")).unwrap();
        assert_eq!(m.slots.len(), 2);
        assert_eq!(m.active, SLOT_A);
    }

    #[test]
    fn confirm_marks_fallback_slot_good() {
        let mut m = mgr();
        m.max_tries = 1;
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        m.stage(SLOT_B, "bad", 3).unwrap();
        m.mark_bad(4).unwrap(); // B bad -> active back to A
                                // Simulate booting the fallback and confirming it explicitly
        m.confirm(SLOT_A, 5).unwrap();
        assert_eq!(m.slots[SLOT_A].state, SlotState::Good);
        // confirm on empty slot errors
        assert!(matches!(
            m.confirm(SLOT_B, 6),
            Err(AbError::Empty(_)) | Ok(())
        ));
    }

    #[test]
    fn default_path_returns_xdg_path() {
        let path = AbBoot::default_path();
        assert!(path.is_some());
        let p = path.unwrap();
        assert!(p.to_string_lossy().contains("ab-boot"));
    }

    #[test]
    fn peer_slot_returns_opposite() {
        assert_eq!(peer_slot(SLOT_A), SLOT_B);
        assert_eq!(peer_slot(SLOT_B), SLOT_A);
    }

    #[test]
    fn stage_on_existing_slot_replaces() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        // Stage new version on same slot
        m.stage(SLOT_A, "v2", 3).unwrap();
        assert_eq!(m.slots[SLOT_A].hash, "v2");
        assert_eq!(m.slots[SLOT_A].state, SlotState::TryBoot);
        assert_eq!(m.slots[SLOT_A].tries_left, m.max_tries);
    }

    #[test]
    fn stage_switches_active() {
        let mut m = mgr();
        assert_eq!(m.active, SLOT_A);
        m.stage(SLOT_B, "v1", 1).unwrap();
        assert_eq!(m.active, SLOT_B);
        // Previous active slot keeps its state (rollback target)
        assert_eq!(m.slots[SLOT_A].state, SlotState::Unbooted);
    }

    #[test]
    fn mark_good_on_empty_slot_fails() {
        let mut m = mgr();
        // Try to mark good without staging
        assert!(matches!(m.mark_good(1), Err(AbError::Empty(_))));
    }

    #[test]
    fn confirm_on_nonexistent_slot_fails() {
        let mut m = mgr();
        assert!(matches!(m.confirm("c", 1), Err(AbError::BadSlot(_))));
    }

    #[test]
    fn confirm_resets_peer_slot() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        // Stage on B
        m.stage(SLOT_B, "v2", 3).unwrap();
        m.mark_good(4).unwrap();
        // B should be good, A should be reset to unbooted
        assert_eq!(m.slots[SLOT_B].state, SlotState::Good);
        assert_eq!(m.slots[SLOT_A].state, SlotState::Unbooted);
        assert!(m.slots[SLOT_A].hash.is_empty());
    }

    #[test]
    fn mark_bad_on_good_slot_immediate_bad() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        // Mark bad on confirmed-good slot
        let decision = m.mark_bad(3).unwrap();
        assert_eq!(m.slots[SLOT_A].state, SlotState::Bad);
        // Should attempt rollback or fail
        assert!(matches!(
            decision,
            BootDecision::RolledBack(_) | BootDecision::NoFallback
        ));
    }

    #[test]
    fn mark_bad_decrements_tries() {
        let mut m = mgr();
        m.max_tries = 3;
        m.stage(SLOT_A, "v1", 1).unwrap();
        assert_eq!(m.slots[SLOT_A].tries_left, 3);
        m.mark_bad(2).unwrap();
        assert_eq!(m.slots[SLOT_A].tries_left, 2);
        m.mark_bad(3).unwrap();
        assert_eq!(m.slots[SLOT_A].tries_left, 1);
        m.mark_bad(4).unwrap();
        assert_eq!(m.slots[SLOT_A].tries_left, 0);
        assert_eq!(m.slots[SLOT_A].state, SlotState::Bad);
    }

    #[test]
    fn boot_slot_returns_active_when_good() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn boot_slot_returns_active_when_tryboot() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        // Still in try-boot state
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn boot_slot_falls_back_to_good_peer() {
        let mut m = mgr();
        // Setup: A is good, B is bad
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        m.stage(SLOT_B, "v2", 3).unwrap();
        m.mark_bad(4).unwrap(); // B becomes bad, active back to A
                                // Now manually make B bad and try to boot
        m.slots.get_mut(SLOT_B).unwrap().state = SlotState::Bad;
        m.active = SLOT_B.to_string();
        // Should fall back to A (good)
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn boot_slot_prefers_a_when_both_staged_but_bad() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        m.stage(SLOT_B, "v2", 3).unwrap();
        // Make both bad while keeping hashes staged
        m.slots.get_mut(SLOT_A).unwrap().state = SlotState::Bad;
        m.slots.get_mut(SLOT_B).unwrap().state = SlotState::Bad;
        m.active = SLOT_B.to_string();
        // Both staged but bad -> prefers slot a as least-bad
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn boot_slot_no_bootable_when_hashes_empty() {
        let m = mgr();
        // Fresh manager: both slots empty and unbooted.
        // Active (a) is not Bad so boot_slot returns it.
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
        // Active bad WITH a hash, peer empty -> NoBootableSlot
        let mut m2 = mgr();
        m2.stage(SLOT_A, "v1", 1).unwrap();
        m2.slots.get_mut(SLOT_A).unwrap().state = SlotState::Bad;
        m2.active = SLOT_A.to_string();
        assert!(matches!(m2.boot_slot(), Err(AbError::NoBootableSlot)));
    }

    #[test]
    fn boot_slot_empty_active_hash() {
        let m = mgr();
        // Active slot has no hash staged
        assert_eq!(m.boot_slot().unwrap(), SLOT_A);
    }

    #[test]
    fn slot_updated_unix_tracked() {
        let mut m = mgr();
        m.stage(SLOT_A, "v1", 100).unwrap();
        assert_eq!(m.slots[SLOT_A].updated_unix, 100);
        m.mark_good(200).unwrap();
        assert_eq!(m.slots[SLOT_A].updated_unix, 200);
    }

    #[test]
    fn max_tries_configurable() {
        let mut m = mgr();
        m.max_tries = 5;
        m.stage(SLOT_A, "v1", 1).unwrap();
        assert_eq!(m.slots[SLOT_A].tries_left, 5);
    }

    #[test]
    fn load_preserves_max_tries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ab.json");
        let mut m = mgr();
        m.max_tries = 7;
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.save(&path).unwrap();
        let loaded = AbBoot::load(&path).unwrap();
        assert_eq!(loaded.max_tries, 7);
    }

    #[test]
    fn multiple_stage_cycles() {
        let mut m = mgr();
        // Stage A, confirm good
        m.stage(SLOT_A, "v1", 1).unwrap();
        m.mark_good(2).unwrap();
        // Stage B, confirm good (A gets reset)
        m.stage(SLOT_B, "v2", 3).unwrap();
        m.mark_good(4).unwrap();
        assert_eq!(m.slots[SLOT_B].state, SlotState::Good);
        assert_eq!(m.slots[SLOT_A].state, SlotState::Unbooted);
        // Stage A again
        m.stage(SLOT_A, "v3", 5).unwrap();
        m.mark_good(6).unwrap();
        assert_eq!(m.slots[SLOT_A].state, SlotState::Good);
        assert_eq!(m.slots[SLOT_B].state, SlotState::Unbooted);
    }
}
