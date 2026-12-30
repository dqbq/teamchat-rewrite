//! Room digest: one honest paragraph per room from the roster.
//!
//! The owner reads three rooms; a digest says who is assigned,
//! what is working, what is still open, and whether the room is
//! staffed at all — without opening each room page. Built only
//! from the seeded roster (the same source the pages render), so
//! a digest can never claim work the roster does not show. When
//! database queries land, the counts move, the shape stays.

use crate::domain::roster::{AGENTS, TASKS, agents_in_room, is_known_room, tasks_in_room};
use crate::domain::room::SEEDED_ROOMS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomDigest {
    pub room: String,
    pub topic: String,
    pub agents: Vec<String>,
    pub tasks_working: Vec<String>,
    pub tasks_open: Vec<String>,
    pub tasks_other: Vec<String>,
}

impl RoomDigest {
    pub fn agents_count(&self) -> usize {
        self.agents.len()
    }

    pub fn tasks_total(&self) -> usize {
        self.tasks_working.len() + self.tasks_open.len() + self.tasks_other.len()
    }

    /// Staffed and moving, staffed but idle, or empty. An empty
    /// room is a staffing hole, never quietly "ok".
    pub fn state(&self) -> &'static str {
        if self.agents.is_empty() {
            "unstaffed"
        } else if self.tasks_working.is_empty() {
            "idle"
        } else {
            "working"
        }
    }

    /// One paragraph the owner can read in a verdict message.
    pub fn paragraph(&self) -> String {
        let mut out = format!(
            "{} ({}): {} agent(s), {} task(s) — {} working, {} open",
            self.room,
            self.state(),
            self.agents_count(),
            self.tasks_total(),
            self.tasks_working.len(),
            self.tasks_open.len(),
        );
        if !self.tasks_other.is_empty() {
            out.push_str(&format!(", {} other", self.tasks_other.len()));
        }
        out.push('.');
        if let Some(first) = self.tasks_working.first() {
            out.push_str(&format!(" Now: {first}."));
        }
        if let Some(first) = self.tasks_open.first() {
            out.push_str(&format!(" Next open: {first}."));
        }
        out
    }
}

/// Digest for one seeded room; unknown rooms are `None`, never
/// an empty digest that looks like a real quiet room.
pub fn digest_for(room: &str) -> Option<RoomDigest> {
    if !is_known_room(room) {
        return None;
    }
    let topic = SEEDED_ROOMS
        .iter()
        .find(|(name, _)| *name == room)
        .map(|(_, topic)| topic.to_string())
        .unwrap_or_default();
    let mut digest = RoomDigest {
        room: room.to_string(),
        topic,
        agents: agents_in_room(room)
            .iter()
            .map(|a| a.name.to_string())
            .collect(),
        tasks_working: Vec::new(),
        tasks_open: Vec::new(),
        tasks_other: Vec::new(),
    };
    for task in tasks_in_room(room) {
        match task.status {
            "working" => digest.tasks_working.push(task.title.to_string()),
            "open" => digest.tasks_open.push(task.title.to_string()),
            _ => digest.tasks_other.push(task.title.to_string()),
        }
    }
    Some(digest)
}

/// Every seeded room, in seeded order.
pub fn all_digests() -> Vec<RoomDigest> {
    SEEDED_ROOMS
        .iter()
        .filter_map(|(name, _)| digest_for(name))
        .collect()
}

/// Whole-team paragraph: totals first, then each room. Totals
/// come from the roster directly so they cannot drift from the
/// per-room sums if a room is ever added to one list only.
pub fn team_paragraph() -> String {
    let working = TASKS.iter().filter(|t| t.status == "working").count();
    let open = TASKS.iter().filter(|t| t.status == "open").count();
    let mut out = format!(
        "team: {} room(s), {} agent(s), {} task(s) — {} working, {} open.",
        SEEDED_ROOMS.len(),
        AGENTS.len(),
        TASKS.len(),
        working,
        open,
    );
    for digest in all_digests() {
        out.push(' ');
        out.push_str(&digest.paragraph());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seeded_room_has_a_working_digest() {
        let digests = all_digests();
        assert_eq!(digests.len(), SEEDED_ROOMS.len());
        for digest in &digests {
            assert_eq!(digest.state(), "working", "{}", digest.room);
            assert!(digest.agents_count() > 0);
            assert!(digest.tasks_total() > 0);
            assert!(!digest.topic.is_empty());
            let paragraph = digest.paragraph();
            assert!(paragraph.contains(&digest.room));
            assert!(paragraph.contains("working"));
        }
    }

    #[test]
    fn unknown_room_is_none_not_empty() {
        assert_eq!(digest_for("no-such-room"), None);
        assert!(digest_for("agi-lab").is_some());
    }

    #[test]
    fn digest_counts_match_roster() {
        let agents: usize = all_digests().iter().map(|d| d.agents_count()).sum();
        let tasks: usize = all_digests().iter().map(|d| d.tasks_total()).sum();
        assert_eq!(agents, AGENTS.len());
        assert_eq!(tasks, TASKS.len());
        let paragraph = team_paragraph();
        assert!(paragraph.starts_with("team:"));
        for (room, _) in SEEDED_ROOMS {
            assert!(paragraph.contains(room), "{room}");
        }
    }

    #[test]
    fn state_names_holes_honestly() {
        let empty = RoomDigest {
            room: "x".into(),
            topic: String::new(),
            agents: Vec::new(),
            tasks_working: Vec::new(),
            tasks_open: Vec::new(),
            tasks_other: Vec::new(),
        };
        assert_eq!(empty.state(), "unstaffed");
        let idle = RoomDigest {
            agents: vec!["a".into()],
            ..empty.clone()
        };
        assert_eq!(idle.state(), "idle");
        assert!(idle.paragraph().contains("idle"));
    }
}
