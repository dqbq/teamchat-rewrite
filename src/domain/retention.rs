//! Message retention and archival planning for the team rooms.
//!
//! The rooms grow forever if nobody plans: agi-lab and
//! upgrade-lab each pass a thousand messages while the owner
//! reads only the tail. Retention answers, per message, one of
//! three honest fates — keep in the hot room, archive to cold
//! transcript storage, or mark purge-candidate — without ever
//! deleting anything itself. This module only *plans*; an
//! owner-confirmed job executes a plan, and the plan is
//! reproducible from the same inputs so the owner can audit
//! exactly why each message was classified.
//!
//! Safety rules, in priority order, never overridden by age:
//! owner-authored messages are kept forever (they are orders),
//! pinned messages are kept, messages with replies are kept
//! (a thread root orphaned from its replies is data loss),
//! and a message whose age is unknown is kept — missing data
//! must never read as "old enough to purge".
//!
//! Honesty rules match the rest of the mega system: a plan
//! over no messages reports zeroes, never a fabricated saving,
//! and purge is only ever a *candidate* label here.

/// Days a normal agent message stays hot before it becomes
/// archive-eligible. Two weeks covers the owner's review
/// cadence with room to spare.
pub const HOT_DAYS: i64 = 14;

/// Days an archived message waits before it may be labelled
/// purge-candidate. Archive first, purge much later, and only
/// ever with owner confirmation outside this module.
pub const ARCHIVE_DAYS: i64 = 180;

const SECS_PER_DAY: i64 = 86_400;

/// Who wrote a message, for retention purposes. Only the
/// owner's words get forever-keep; every agent is equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Owner,
    Agent,
}

/// The facts about one message that retention may judge.
/// Deliberately no body text: planning must never need to
/// read content, so it cannot leak it either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageFacts {
    pub id: i64,
    pub author: Author,
    pub pinned: bool,
    pub reply_count: u32,
    /// Unix seconds the message was posted, if known.
    pub posted_at_secs: Option<i64>,
}

/// What the plan says about one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Stay in the hot room.
    Keep,
    /// Move to cold transcript storage (still readable).
    Archive,
    /// Eligible for purge *if* the owner confirms a purge job.
    PurgeCandidate,
}

impl Fate {
    pub fn label(self) -> &'static str {
        match self {
            Fate::Keep => "keep",
            Fate::Archive => "archive",
            Fate::PurgeCandidate => "purge_candidate",
        }
    }
}

/// Why a message got its fate — the audit trail the owner
/// reads before confirming anything destructive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    OwnerAuthored,
    Pinned,
    HasReplies,
    AgeUnknown,
    WithinHotWindow,
    PastHotWindow,
    PastArchiveWindow,
}

impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Reason::OwnerAuthored => "owner_authored",
            Reason::Pinned => "pinned",
            Reason::HasReplies => "has_replies",
            Reason::AgeUnknown => "age_unknown",
            Reason::WithinHotWindow => "within_hot_window",
            Reason::PastHotWindow => "past_hot_window",
            Reason::PastArchiveWindow => "past_archive_window",
        }
    }
}

/// Retention windows, injectable so tests and the owner can
/// judge a stricter or looser policy without code changes.
/// Invalid windows (negative, or archive before hot) are
/// normalised at the door: a broken policy must keep more,
/// never purge sooner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub hot_days: i64,
    pub archive_days: i64,
}

impl Default for Policy {
    fn default() -> Self {
        Self::new(HOT_DAYS, ARCHIVE_DAYS)
    }
}

impl Policy {
    pub fn new(hot_days: i64, archive_days: i64) -> Self {
        let hot_days = hot_days.max(0);
        // Archive window is measured from posting, so it can
        // never end before the hot window does.
        let archive_days = archive_days.max(hot_days);
        Self {
            hot_days,
            archive_days,
        }
    }
}

/// Judge one message at `now_secs`. Pure and total: every
/// input gets a fate and a reason, and the safety rules run
/// before age is even looked at.
pub fn judge(facts: &MessageFacts, policy: Policy, now_secs: i64) -> (Fate, Reason) {
    if facts.author == Author::Owner {
        return (Fate::Keep, Reason::OwnerAuthored);
    }
    if facts.pinned {
        return (Fate::Keep, Reason::Pinned);
    }
    if facts.reply_count > 0 {
        return (Fate::Keep, Reason::HasReplies);
    }
    let Some(posted_at) = facts.posted_at_secs else {
        return (Fate::Keep, Reason::AgeUnknown);
    };
    // A future timestamp is clock skew, not age: age floors
    // at zero so skew can only keep a message longer.
    let age_secs = now_secs.saturating_sub(posted_at).max(0);
    if age_secs >= policy.archive_days.saturating_mul(SECS_PER_DAY) {
        (Fate::PurgeCandidate, Reason::PastArchiveWindow)
    } else if age_secs >= policy.hot_days.saturating_mul(SECS_PER_DAY) {
        (Fate::Archive, Reason::PastHotWindow)
    } else {
        (Fate::Keep, Reason::WithinHotWindow)
    }
}

/// One planned row: message, fate, reason. Ids only — the
/// plan carries no content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Planned {
    pub id: i64,
    pub fate: Fate,
    pub reason: Reason,
}

/// A whole-room (or whole-database) plan with tallies the
/// owner dashboard renders. Counts always sum to `total`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub rows: Vec<Planned>,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
}

impl Plan {
    pub fn total(&self) -> usize {
        self.rows.len()
    }

    /// Fraction of messages that would leave the hot room,
    /// as a percent. `None` over an empty plan: no messages
    /// is not "0% savings", it is no data.
    pub fn cold_percent(&self) -> Option<f64> {
        if self.rows.is_empty() {
            return None;
        }
        let cold = self.archive + self.purge_candidates;
        Some(cold as f64 * 100.0 / self.rows.len() as f64)
    }

    /// Ids the owner would be asked to confirm before any
    /// purge job runs, in plan order.
    pub fn purge_candidate_ids(&self) -> Vec<i64> {
        self.rows
            .iter()
            .filter(|r| r.fate == Fate::PurgeCandidate)
            .map(|r| r.id)
            .collect()
    }
}

/// Plan a batch. Input order is preserved so the plan lines
/// up with the transcript the owner is looking at.
pub fn plan(messages: &[MessageFacts], policy: Policy, now_secs: i64) -> Plan {
    let mut rows = Vec::with_capacity(messages.len());
    let (mut keep, mut archive, mut purge_candidates) = (0, 0, 0);
    for facts in messages {
        let (fate, reason) = judge(facts, policy, now_secs);
        match fate {
            Fate::Keep => keep += 1,
            Fate::Archive => archive += 1,
            Fate::PurgeCandidate => purge_candidates += 1,
        }
        rows.push(Planned {
            id: facts.id,
            fate,
            reason,
        });
    }
    Plan {
        rows,
        keep,
        archive,
        purge_candidates,
    }
}

/// One-line owner summary, e.g. for the mega dashboard.
/// States counts plainly; never claims space saved, because
/// this module measured messages, not bytes.
pub fn summary_line(plan: &Plan) -> String {
    match plan.cold_percent() {
        Some(pct) => format!(
            "retention: {} messages, {} keep, {} archive, {} purge-candidates ({:.1}% would leave hot rooms)",
            plan.total(),
            plan.keep,
            plan.archive,
            plan.purge_candidates,
            pct
        ),
        None => "retention: no messages to plan".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn agent(id: i64, age_days: i64) -> MessageFacts {
        MessageFacts {
            id,
            author: Author::Agent,
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn owner_messages_are_kept_forever() {
        let mut old = agent(1, 10_000);
        old.author = Author::Owner;
        assert_eq!(
            judge(&old, Policy::default(), NOW),
            (Fate::Keep, Reason::OwnerAuthored)
        );
    }

    #[test]
    fn pinned_and_replied_messages_are_kept() {
        let mut pinned = agent(2, 10_000);
        pinned.pinned = true;
        assert_eq!(judge(&pinned, Policy::default(), NOW).0, Fate::Keep);
        let mut replied = agent(3, 10_000);
        replied.reply_count = 1;
        assert_eq!(
            judge(&replied, Policy::default(), NOW),
            (Fate::Keep, Reason::HasReplies)
        );
    }

    #[test]
    fn unknown_age_is_kept_never_purged() {
        let mut unknown = agent(4, 0);
        unknown.posted_at_secs = None;
        assert_eq!(
            judge(&unknown, Policy::default(), NOW),
            (Fate::Keep, Reason::AgeUnknown)
        );
    }

    #[test]
    fn age_windows_archive_then_purge_candidate() {
        let p = Policy::default();
        assert_eq!(judge(&agent(5, 13), p, NOW).0, Fate::Keep);
        assert_eq!(judge(&agent(6, HOT_DAYS), p, NOW).0, Fate::Archive);
        assert_eq!(judge(&agent(7, 179), p, NOW).0, Fate::Archive);
        assert_eq!(
            judge(&agent(8, ARCHIVE_DAYS), p, NOW),
            (Fate::PurgeCandidate, Reason::PastArchiveWindow)
        );
    }

    #[test]
    fn future_timestamp_is_skew_not_age() {
        let future = agent(9, -30);
        assert_eq!(
            judge(&future, Policy::default(), NOW),
            (Fate::Keep, Reason::WithinHotWindow)
        );
    }

    #[test]
    fn broken_policy_keeps_more_never_less() {
        let p = Policy::new(-5, -10);
        assert_eq!(p.hot_days, 0);
        assert_eq!(p.archive_days, 0);
        let inverted = Policy::new(30, 7);
        assert_eq!(inverted.archive_days, 30);
    }

    #[test]
    fn plan_tallies_sum_and_preserve_order() {
        let msgs = [agent(10, 1), agent(11, 30), agent(12, 365)];
        let planned = plan(&msgs, Policy::default(), NOW);
        assert_eq!(planned.total(), 3);
        assert_eq!(planned.keep + planned.archive + planned.purge_candidates, 3);
        assert_eq!(planned.rows[0].id, 10);
        assert_eq!(planned.purge_candidate_ids(), vec![12]);
        let pct = planned.cold_percent().expect("non-empty plan");
        assert!((pct - 66.666).abs() < 0.01);
    }

    #[test]
    fn empty_plan_is_no_data_not_zero_savings() {
        let planned = plan(&[], Policy::default(), NOW);
        assert_eq!(planned.cold_percent(), None);
        assert_eq!(summary_line(&planned), "retention: no messages to plan");
    }

    #[test]
    fn summary_line_states_counts() {
        let planned = plan(&[agent(13, 30)], Policy::default(), NOW);
        let line = summary_line(&planned);
        assert!(line.contains("1 archive"), "{line}");
        assert!(line.contains("100.0%"), "{line}");
    }
}
