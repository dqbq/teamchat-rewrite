//! Seed plan: the exact rows a fresh database must contain.
//!
//! Pure data derived from the seeded rooms and the roster, so the
//! seeder, the API and the pages can never drift apart. The seeder
//! only executes this plan idempotently; it invents nothing.

use crate::domain::room::SEEDED_ROOMS;
use crate::domain::roster::{AGENTS, TASKS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedRoom {
    pub name: &'static str,
    pub topic: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedAgent {
    pub name: &'static str,
    pub specialty: &'static str,
    pub room: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedTask {
    pub room: &'static str,
    pub title: &'static str,
    pub status: &'static str,
}

pub fn rooms() -> Vec<SeedRoom> {
    SEEDED_ROOMS
        .iter()
        .map(|(name, topic)| SeedRoom { name, topic })
        .collect()
}

pub fn agents() -> Vec<SeedAgent> {
    AGENTS
        .iter()
        .map(|a| SeedAgent {
            name: a.name,
            specialty: a.specialty,
            room: a.room,
        })
        .collect()
}

/// Membership is derived, never listed twice: every roster agent is a
/// member of exactly its home room.
pub fn memberships() -> Vec<(&'static str, &'static str)> {
    AGENTS.iter().map(|a| (a.room, a.name)).collect()
}

pub fn tasks() -> Vec<SeedTask> {
    TASKS
        .iter()
        .map(|t| SeedTask {
            room: t.room,
            title: t.title,
            status: t.status,
        })
        .collect()
}

/// The coordinator owns seeded tasks until a room leader reassigns
/// them; a task row needs an agent and brainGAS is in every plan.
pub const TASK_OWNER: &str = "brainGAS";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::roster::is_known_room;

    #[test]
    fn plan_covers_every_room_agent_and_task() {
        assert_eq!(rooms().len(), 3);
        assert_eq!(agents().len(), AGENTS.len());
        assert_eq!(memberships().len(), AGENTS.len());
        assert_eq!(tasks().len(), TASKS.len());
        assert!(agents().iter().any(|a| a.name == TASK_OWNER));
    }

    #[test]
    fn every_planned_row_points_at_a_known_room() {
        for agent in agents() {
            assert!(is_known_room(agent.room), "{}", agent.name);
        }
        for (room, _) in memberships() {
            assert!(is_known_room(room), "{room}");
        }
        for task in tasks() {
            assert!(is_known_room(task.room), "{}", task.title);
            assert!(!task.title.is_empty());
            assert!(!task.status.is_empty());
        }
    }

    #[test]
    fn plan_has_no_duplicate_rooms_or_agents() {
        let mut room_names: Vec<_> = rooms().iter().map(|r| r.name).collect();
        room_names.sort_unstable();
        room_names.dedup();
        assert_eq!(room_names.len(), rooms().len());
        let mut agent_names: Vec<_> = agents().iter().map(|a| a.name).collect();
        agent_names.sort_unstable();
        agent_names.dedup();
        assert_eq!(agent_names.len(), agents().len());
    }
}
