//! Software layer of the mega system: rooms, agents and tasks
//! tallied from the seeded roster, plus the owner's line gate.
//!
//! Pure domain rules like the hardware/system layers: the caller
//! (owner-only mega handler) decides who may see the numbers, this
//! module only counts. Until database queries land the roster is
//! the single source, so the dashboard can never drift from the
//! pages that render the same roster.

use crate::domain::roster::{AGENTS, TASKS};
use crate::domain::room::SEEDED_ROOMS;

/// Owner rule (2026-12-30): no version claim and no release before
/// the rewrite passes this many lines, binary in the release.
pub const LINE_GATE: u64 = 10_000;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct SoftwareSummary {
    pub rooms: usize,
    pub agents: usize,
    pub tasks_total: usize,
    pub tasks_working: usize,
    pub tasks_open: usize,
    pub tasks_other: usize,
}

/// Count tasks in one status bucket. Unknown statuses are never
/// silently folded into working/open; they land in `tasks_other`
/// so a new status shows up on the dashboard instead of vanishing.
pub fn count_tasks_with_status(status: &str) -> usize {
    TASKS.iter().filter(|t| t.status == status).count()
}

/// Agents seeded into one room; unknown rooms count zero, never
/// panic, because the dashboard asks per seeded room only.
pub fn agents_in_room_count(room: &str) -> usize {
    AGENTS.iter().filter(|a| a.room == room).count()
}

/// Tasks seeded into one room, any status.
pub fn tasks_in_room_count(room: &str) -> usize {
    TASKS.iter().filter(|t| t.room == room).count()
}

pub fn summary() -> SoftwareSummary {
    let working = count_tasks_with_status("working");
    let open = count_tasks_with_status("open");
    SoftwareSummary {
        rooms: SEEDED_ROOMS.len(),
        agents: AGENTS.len(),
        tasks_total: TASKS.len(),
        tasks_working: working,
        tasks_open: open,
        tasks_other: TASKS.len() - working - open,
    }
}

/// Per-room (room, agents, tasks) in seeded order, for the
/// dashboard's room rows.
pub fn room_rows() -> Vec<(&'static str, usize, usize)> {
    SEEDED_ROOMS
        .iter()
        .map(|(name, _topic)| {
            (
                *name,
                agents_in_room_count(name),
                tasks_in_room_count(name),
            )
        })
        .collect()
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct GateProgress {
    pub lines: u64,
    pub gate: u64,
    pub remaining: u64,
    pub percent: f64,
    /// True only at or past the gate. Below it, claiming a version
    /// or cutting a release breaks the owner's rule.
    pub claim_allowed: bool,
}

/// Rust lines under src/ stamped by build.rs into this binary.
/// `None` only if the stamp is missing or unparsable — the
/// dashboard must then show unknown, never a guessed count.
pub fn stamped_lines() -> Option<u64> {
    option_env!("TEAMCHAT_RS_LINES")?.parse().ok()
}

/// Gate progress for this exact binary, from the build stamp.
pub fn stamped_gate_progress() -> Option<GateProgress> {
    stamped_lines().map(gate_progress)
}

pub fn gate_progress(lines: u64) -> GateProgress {
    let remaining = LINE_GATE.saturating_sub(lines);
    let percent = if LINE_GATE == 0 {
        100.0
    } else {
        (lines as f64 * 100.0 / LINE_GATE as f64).min(100.0)
    };
    GateProgress {
        lines,
        gate: LINE_GATE,
        remaining,
        percent,
        claim_allowed: lines >= LINE_GATE,
    }
}

/// One-word software health for the dashboard header: work in
/// flight is healthy, everything open with nothing working is a
/// warning, and an empty roster is critical (seed data lost).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SoftwareHealth {
    Ok,
    Warn,
    Critical,
}

pub fn health(summary: &SoftwareSummary) -> SoftwareHealth {
    if summary.rooms == 0 || summary.agents == 0 {
        SoftwareHealth::Critical
    } else if summary.tasks_working == 0 && summary.tasks_total > 0 {
        SoftwareHealth::Warn
    } else {
        SoftwareHealth::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_counts_seeded_roster() {
        let s = summary();
        assert_eq!(s.rooms, SEEDED_ROOMS.len());
        assert_eq!(s.agents, AGENTS.len());
        assert_eq!(s.tasks_total, TASKS.len());
        assert_eq!(
            s.tasks_working + s.tasks_open + s.tasks_other,
            s.tasks_total
        );
        assert!(s.tasks_working > 0);
    }

    #[test]
    fn room_rows_cover_every_room_once() {
        let rows = room_rows();
        assert_eq!(rows.len(), SEEDED_ROOMS.len());
        let agents: usize = rows.iter().map(|r| r.1).sum();
        let tasks: usize = rows.iter().map(|r| r.2).sum();
        assert_eq!(agents, AGENTS.len());
        assert_eq!(tasks, TASKS.len());
        assert_eq!(agents_in_room_count("no-such-room"), 0);
        assert_eq!(tasks_in_room_count("no-such-room"), 0);
    }

    #[test]
    fn gate_blocks_claim_below_ten_thousand() {
        let below = gate_progress(4_770);
        assert_eq!(below.gate, 10_000);
        assert_eq!(below.remaining, 5_230);
        assert!(!below.claim_allowed);
        assert!(below.percent > 47.0 && below.percent < 48.0);
        let at = gate_progress(10_000);
        assert!(at.claim_allowed);
        assert_eq!(at.remaining, 0);
        assert_eq!(at.percent, 100.0);
        let over = gate_progress(25_000);
        assert!(over.claim_allowed);
        assert_eq!(over.percent, 100.0);
    }

    #[test]
    fn health_judges_roster() {
        assert_eq!(health(&summary()), SoftwareHealth::Ok);
        let idle = SoftwareSummary {
            rooms: 3,
            agents: 5,
            tasks_total: 2,
            tasks_working: 0,
            tasks_open: 2,
            tasks_other: 0,
        };
        assert_eq!(health(&idle), SoftwareHealth::Warn);
        let empty = SoftwareSummary {
            rooms: 0,
            agents: 0,
            tasks_total: 0,
            tasks_working: 0,
            tasks_open: 0,
            tasks_other: 0,
        };
        assert_eq!(health(&empty), SoftwareHealth::Critical);
    }
}
