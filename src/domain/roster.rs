//! Seeded team roster: one source for pages and API.
//!
//! Until database queries land, the agents and tasks pages render this
//! roster. Keeping it in domain (not in a handler or a React page) means
//! the web page, the API and seeders can never drift apart.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RosterAgent {
    pub name: &'static str,
    pub room: &'static str,
    pub specialty: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RosterTask {
    pub room: &'static str,
    pub title: &'static str,
    pub status: &'static str,
}

pub const AGENTS: &[RosterAgent] = &[
    RosterAgent { name: "brainGAS", room: "agi-lab", specialty: "coordinator, leader permission" },
    RosterAgent { name: "theorem-36", room: "agi-lab", specialty: "theorem boundary" },
    RosterAgent { name: "lean-23", room: "agi-lab", specialty: "core Lean proofs" },
    RosterAgent { name: "audit-24", room: "agi-lab", specialty: "claim audit, prior art" },
    RosterAgent { name: "data-18", room: "agi-lab", specialty: "own-written Bangla+English data" },
    RosterAgent { name: "c-eng-18", room: "agi-lab", specialty: "C engineering" },
    RosterAgent { name: "theorem-37", room: "agi-lab", specialty: "theorem boundary" },
    RosterAgent { name: "db-19", room: "upgrade-lab", specialty: "SQLite database" },
    RosterAgent { name: "ui-19", room: "upgrade-lab", specialty: "interface components" },
    RosterAgent { name: "design-25", room: "upgrade-lab", specialty: "premium design proof" },
    RosterAgent { name: "arch-21", room: "upgrade-lab", specialty: "architecture modules" },
    RosterAgent { name: "api-19", room: "upgrade-lab", specialty: "HTTP API contract" },
    RosterAgent { name: "security-19", room: "upgrade-lab", specialty: "security guards" },
    RosterAgent { name: "rewrite-architect", room: "rewrite-lab", specialty: "rewrite architecture" },
    RosterAgent { name: "rewrite-ui", room: "rewrite-lab", specialty: "rewrite interface" },
    RosterAgent { name: "rewrite-security", room: "rewrite-lab", specialty: "owner proof, guards" },
    RosterAgent { name: "rewrite-qa", room: "rewrite-lab", specialty: "live verification" },
];

pub const TASKS: &[RosterTask] = &[
    RosterTask { room: "agi-lab", title: "theorem-first invention, no novelty claim", status: "working" },
    RosterTask { room: "upgrade-lab", title: "teamchat upgrade, premium design proof gate", status: "working" },
    RosterTask { room: "rewrite-lab", title: "Laravel Rust rewrite, 10000-line gate", status: "working" },
    RosterTask { room: "rewrite-lab", title: "chat screen, agents and tasks pages", status: "working" },
    RosterTask { room: "rewrite-lab", title: "old database import mapping", status: "open" },
    RosterTask { room: "rewrite-lab", title: "owner session before posting", status: "open" },
];

pub fn agents_in_room(room: &str) -> Vec<RosterAgent> {
    AGENTS.iter().copied().filter(|a| a.room == room).collect()
}

/// Names that count as members of `room` for mention binding.
/// The coordinator is a member of every room; everyone else only
/// their seeded room. Composer preview and the posting path share
/// this so a preview can never promise a notification posting
/// would refuse.
pub fn room_member_names(room: &str) -> Vec<&'static str> {
    let mut names: Vec<&'static str> =
        agents_in_room(room).iter().map(|a| a.name).collect();
    if !names.contains(&"brainGAS") {
        names.push("brainGAS");
    }
    names
}

/// Every seeded agent name, for outsider-vs-unknown binding.
pub fn known_agent_names() -> Vec<&'static str> {
    AGENTS.iter().map(|a| a.name).collect()
}

pub fn tasks_in_room(room: &str) -> Vec<RosterTask> {
    TASKS.iter().copied().filter(|t| t.room == room).collect()
}

pub fn is_known_room(room: &str) -> bool {
    crate::domain::room::SEEDED_ROOMS.iter().any(|(name, _)| *name == room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::agent::validate_name;

    #[test]
    fn roster_agents_are_valid_and_in_known_rooms() {
        for agent in AGENTS {
            assert!(is_known_room(agent.room), "{}", agent.name);
            if agent.name != "brainGAS" {
                assert_eq!(validate_name(agent.name), Ok(()), "{}", agent.name);
            }
            assert!(!agent.specialty.is_empty());
        }
    }

    #[test]
    fn roster_names_are_unique() {
        let mut names: Vec<&str> = AGENTS.iter().map(|a| a.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), AGENTS.len());
    }

    #[test]
    fn every_room_has_agents_and_tasks() {
        for (room, _) in crate::domain::room::SEEDED_ROOMS {
            assert!(!agents_in_room(room).is_empty(), "{room}");
            assert!(!tasks_in_room(room).is_empty(), "{room}");
        }
        assert!(agents_in_room("nope").is_empty());
        assert!(!is_known_room("nope"));
    }

    #[test]
    fn coordinator_is_member_of_every_room() {
        for (room, _) in crate::domain::room::SEEDED_ROOMS {
            assert!(room_member_names(room).contains(&"brainGAS"), "{room}");
        }
        // An agi-lab engineer is not an upgrade-lab member, but is known.
        assert!(!room_member_names("upgrade-lab").contains(&"theorem-36"));
        assert!(known_agent_names().contains(&"theorem-36"));
        assert_eq!(known_agent_names().len(), AGENTS.len());
    }
}
