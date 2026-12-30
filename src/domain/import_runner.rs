//! Legacy import runner: the state machine that walks an import plan.
//!
//! `legacy_import::plan` decides accept / accept-without-reply / reject
//! for every old row. This module is the runner around that plan: it
//! tracks a resume cursor, counts each verdict separately, and is
//! idempotent — re-running over rows already imported skips them
//! instead of duplicating history. The database write itself stays in
//! the handler/seeder layer; every rule here is pure and unit-tested.

use crate::domain::legacy_import::{ImportVerdict, LegacyMessage, plan};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportCounts {
    pub accepted: u64,
    pub accepted_without_reply: u64,
    pub rejected: u64,
    pub skipped_already_imported: u64,
}

impl ImportCounts {
    pub fn total(&self) -> u64 {
        self.accepted
            + self.accepted_without_reply
            + self.rejected
            + self.skipped_already_imported
    }

    /// Rows that will land in the new database.
    pub fn landing(&self) -> u64 {
        self.accepted + self.accepted_without_reply
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRow {
    pub row: LegacyMessage,
    pub verdict: ImportVerdict,
    /// Reply target translated to the new id space when the parent was
    /// itself accepted; `None` when the reply link is dropped.
    pub reply_to_new_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRun {
    pub rows: Vec<PlannedRow>,
    pub counts: ImportCounts,
    /// Highest old id covered by this run; the next run resumes after it.
    pub cursor: u64,
}

/// Plan one import run over `rows`, resuming after `resume_after`
/// (0 for a fresh import) and skipping old ids in `already_imported`.
///
/// New ids are assigned in ascending old-id order starting at
/// `first_new_id`, only to rows that land, so a reply always points at
/// an earlier new id. A reply whose parent was rejected or skipped
/// keeps its message but loses the link — history is never invented.
pub fn run(
    rows: Vec<LegacyMessage>,
    resume_after: u64,
    already_imported: &[u64],
    first_new_id: u64,
) -> ImportRun {
    let planned = plan(rows);
    let mut counts = ImportCounts::default();
    let mut cursor = resume_after;
    let mut next_new_id = first_new_id;
    // old id -> new id for rows landing in this run.
    let mut landed: Vec<(u64, u64)> = Vec::new();
    let mut out: Vec<PlannedRow> = Vec::new();

    for (row, verdict) in planned {
        if row.old_id <= resume_after {
            continue;
        }
        cursor = cursor.max(row.old_id);
        if already_imported.contains(&row.old_id) {
            counts.skipped_already_imported += 1;
            continue;
        }
        match verdict {
            ImportVerdict::Reject(_) => counts.rejected += 1,
            ImportVerdict::Accept => counts.accepted += 1,
            ImportVerdict::AcceptWithoutReply => counts.accepted_without_reply += 1,
        }
        let reply_to_new_id = if verdict == ImportVerdict::Accept && row.reply_to_old_id != 0 {
            landed
                .iter()
                .find(|(old, _)| *old == row.reply_to_old_id)
                .map(|(_, new)| *new)
        } else {
            None
        };
        if !matches!(verdict, ImportVerdict::Reject(_)) {
            landed.push((row.old_id, next_new_id));
            next_new_id += 1;
        }
        out.push(PlannedRow { row, verdict, reply_to_new_id });
    }

    ImportRun { rows: out, counts, cursor }
}

/// A run is complete when its cursor covers the highest old id the
/// caller knows about; anything else means another batch is owed.
pub fn is_complete(run: &ImportRun, highest_old_id: u64) -> bool {
    run.cursor >= highest_old_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, reply: u64) -> LegacyMessage {
        LegacyMessage {
            old_id: id,
            room: "agi-lab".to_owned(),
            agent: "theorem-36".to_owned(),
            body: format!("message {id}"),
            reply_to_old_id: reply,
        }
    }

    #[test]
    fn counts_and_reply_translation() {
        let run = run(vec![row(3, 1), row(1, 0), row(2, 9)], 0, &[], 100);
        assert_eq!(run.counts.accepted, 2);
        assert_eq!(run.counts.accepted_without_reply, 1);
        assert_eq!(run.counts.landing(), 3);
        assert_eq!(run.cursor, 3);
        // Row 3 replies to old 1, which landed as new 100.
        let third = run.rows.iter().find(|r| r.row.old_id == 3).unwrap();
        assert_eq!(third.reply_to_new_id, Some(100));
        let second = run.rows.iter().find(|r| r.row.old_id == 2).unwrap();
        assert_eq!(second.reply_to_new_id, None);
    }

    #[test]
    fn resume_and_idempotent_skip() {
        let first = run(vec![row(1, 0), row(2, 1)], 0, &[], 1);
        assert!(is_complete(&first, 2));
        // Re-running the same export imports nothing twice.
        let again = run(vec![row(1, 0), row(2, 1)], 0, &[1, 2], 3);
        assert_eq!(again.counts.skipped_already_imported, 2);
        assert_eq!(again.counts.landing(), 0);
        // Resuming after the cursor sees only newer rows.
        let resumed = run(vec![row(1, 0), row(2, 1), row(3, 2)], first.cursor, &[], 3);
        assert_eq!(resumed.rows.len(), 1);
        assert_eq!(resumed.cursor, 3);
    }

    #[test]
    fn rejected_parent_drops_reply_link_not_message() {
        let mut bad = row(1, 0);
        bad.body = "   ".to_owned();
        let run = run(vec![bad, row(2, 1)], 0, &[], 50);
        assert_eq!(run.counts.rejected, 1);
        assert_eq!(run.counts.accepted, 1);
        let child = run.rows.iter().find(|r| r.row.old_id == 2).unwrap();
        assert_eq!(child.reply_to_new_id, None);
    }
}
