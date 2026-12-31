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

/// One live row from the message store, reduced to the facts
/// retention may judge. The handler builds these from real
/// rows; body text never enters, so planning cannot leak it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRow {
    pub id: i64,
    pub room: String,
    pub agent_name: String,
    pub pinned: bool,
    pub reply_count: u32,
    pub posted_at_secs: Option<i64>,
}

/// Owner names are the reserved identities the posting gate
/// protects (`you` / `owner`); everything else is an agent.
/// Case-insensitive because the gate trims and lowercases
/// claims before comparing.
pub fn author_for(agent_name: &str) -> Author {
    match agent_name.trim().to_ascii_lowercase().as_str() {
        "you" | "owner" => Author::Owner,
        _ => Author::Agent,
    }
}

/// Convert live rows to judgeable facts. Pinned comes from
/// the store's pin column (migration 000002, default false),
/// so a pinned row is kept however old it is.
pub fn facts_from_live(rows: &[LiveRow]) -> Vec<MessageFacts> {
    rows.iter()
        .map(|row| MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        })
        .collect()
}

/// Plan one room's live rows, preserving row order.
pub fn plan_room(rows: &[LiveRow], room: &str, policy: Policy, now_secs: i64) -> Plan {
    let room_rows: Vec<LiveRow> = rows
        .iter()
        .filter(|row| row.room == room)
        .cloned()
        .collect();
    plan(&facts_from_live(&room_rows), policy, now_secs)
}

/// Every distinct room in live rows, first-seen order, so the
/// dashboard lists rooms the way the store produced them.
pub fn live_rooms(rows: &[LiveRow]) -> Vec<String> {
    let mut rooms: Vec<String> = Vec::new();
    for row in rows {
        if !rooms.contains(&row.room) {
            rooms.push(row.room.clone());
        }
    }
    rooms
}

/// Count planned rows per reason, in safety-priority order.
/// The owner reads this before confirming anything: it shows
/// how many keeps are owner orders versus mere youth.
pub fn reason_tallies(planned: &Plan) -> Vec<(Reason, usize)> {
    const ORDER: [Reason; 7] = [
        Reason::OwnerAuthored,
        Reason::Pinned,
        Reason::HasReplies,
        Reason::AgeUnknown,
        Reason::WithinHotWindow,
        Reason::PastHotWindow,
        Reason::PastArchiveWindow,
    ];
    ORDER
        .iter()
        .map(|reason| {
            (
                *reason,
                planned.rows.iter().filter(|r| r.reason == *reason).count(),
            )
        })
        .collect()
}

/// Widest hot window a preview may propose: ten years hot is
/// already "keep everything" for a chat room; wider is a typo,
/// and a typo must never silently become policy.
pub const MAX_PREVIEW_HOT_DAYS: i64 = 3_650;
/// Widest archive window a preview may propose (a century).
pub const MAX_PREVIEW_ARCHIVE_DAYS: i64 = 36_500;

/// Judge a proposed policy from owner input. Missing fields
/// fall back to the live defaults, so the owner can move one
/// window at a time. Out-of-range or inverted windows are
/// normalised toward keeping more, and the second return says
/// whether normalisation changed anything — the dashboard
/// shows the judged windows, never the raw typo.
pub fn preview_policy(hot_days: Option<i64>, archive_days: Option<i64>) -> (Policy, bool) {
    let raw_hot = hot_days.unwrap_or(HOT_DAYS);
    let raw_archive = archive_days.unwrap_or(ARCHIVE_DAYS);
    let hot = raw_hot.clamp(0, MAX_PREVIEW_HOT_DAYS);
    let archive = raw_archive.clamp(hot, MAX_PREVIEW_ARCHIVE_DAYS);
    let policy = Policy::new(hot, archive);
    let normalised = policy.hot_days != raw_hot || policy.archive_days != raw_archive;
    (policy, normalised)
}

/// How a proposed plan differs from the baseline plan over
/// the same messages. Deltas are proposed minus baseline;
/// the id lists name exactly which messages would move, so
/// the owner confirms from rows, not vibes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanDelta {
    pub keep_delta: i64,
    pub archive_delta: i64,
    pub purge_delta: i64,
    /// Kept under baseline, cold (archive/purge) under proposed.
    pub newly_cold_ids: Vec<i64>,
    /// Cold under baseline, kept under proposed.
    pub newly_kept_ids: Vec<i64>,
    /// Rows whose fate changed at all, including archive<->purge.
    pub changed: usize,
}

impl PlanDelta {
    pub fn summary_line(&self) -> String {
        if self.changed == 0 {
            return "retention preview: proposed policy changes nothing".to_string();
        }
        format!(
            "retention preview: {} messages change fate (keep {:+}, archive {:+}, purge-candidates {:+}; {} newly cold, {} newly kept)",
            self.changed,
            self.keep_delta,
            self.archive_delta,
            self.purge_delta,
            self.newly_cold_ids.len(),
            self.newly_kept_ids.len()
        )
    }
}

/// Compare two plans over the same store. Rows are matched by
/// message id, not position, so a reordered plan cannot fake
/// a delta; ids present in only one plan are ignored rather
/// than counted as moves.
pub fn plan_delta(baseline: &Plan, proposed: &Plan) -> PlanDelta {
    use std::collections::HashMap;
    let before: HashMap<i64, Fate> = baseline.rows.iter().map(|r| (r.id, r.fate)).collect();
    let mut delta = PlanDelta {
        keep_delta: proposed.keep as i64 - baseline.keep as i64,
        archive_delta: proposed.archive as i64 - baseline.archive as i64,
        purge_delta: proposed.purge_candidates as i64 - baseline.purge_candidates as i64,
        newly_cold_ids: Vec::new(),
        newly_kept_ids: Vec::new(),
        changed: 0,
    };
    for row in &proposed.rows {
        let Some(old) = before.get(&row.id) else { continue };
        if *old == row.fate {
            continue;
        }
        delta.changed += 1;
        if *old == Fate::Keep {
            delta.newly_cold_ids.push(row.id);
        } else if row.fate == Fate::Keep {
            delta.newly_kept_ids.push(row.id);
        }
    }
    delta
}

/// Default forecast horizon: one month ahead is the owner's
/// planning cadence for what leaves the hot rooms soon.
pub const DEFAULT_FORECAST_DAYS: i64 = 30;
/// Widest forecast horizon: a year. Wider is a typo, and a
/// typo must never silently become a planning window.
pub const MAX_FORECAST_DAYS: i64 = 365;

/// Judge a proposed forecast horizon from owner input.
/// Missing means the default month; out-of-range values are
/// clamped and the second return says whether clamping
/// changed anything, so the dashboard shows the judged
/// horizon, never the raw typo.
pub fn forecast_horizon(horizon_days: Option<i64>) -> (i64, bool) {
    let raw = horizon_days.unwrap_or(DEFAULT_FORECAST_DAYS);
    let judged = raw.clamp(0, MAX_FORECAST_DAYS);
    (judged, judged != raw)
}

/// What crosses a retention window within a horizon, judged
/// by planning the same rows now and at `now + horizon`.
/// Safety keeps (owner, pinned, replied, unknown age) can
/// never cross, because `judge` keeps them at any time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forecast {
    pub horizon_days: i64,
    /// Kept now, archive (not purge) at the horizon.
    pub crossing_to_archive_ids: Vec<i64>,
    /// Not purge-candidate now, purge-candidate at horizon.
    pub crossing_to_purge_ids: Vec<i64>,
    /// Already archive or purge-candidate now.
    pub already_cold: usize,
    /// Kept now and still kept at the horizon.
    pub stays_hot: usize,
    /// Soonest future crossing time (unix secs), if any row
    /// crosses after now — even beyond the horizon.
    pub next_crossing_secs: Option<i64>,
}

impl Forecast {
    pub fn crossing(&self) -> usize {
        self.crossing_to_archive_ids.len() + self.crossing_to_purge_ids.len()
    }

    pub fn summary_line(&self) -> String {
        if self.crossing() == 0 {
            return format!(
                "retention forecast: nothing crosses in the next {} days ({} already cold, {} stay hot)",
                self.horizon_days, self.already_cold, self.stays_hot
            );
        }
        format!(
            "retention forecast: {} messages cross in the next {} days ({} to archive, {} to purge-candidate; {} already cold, {} stay hot)",
            self.crossing(),
            self.horizon_days,
            self.crossing_to_archive_ids.len(),
            self.crossing_to_purge_ids.len(),
            self.already_cold,
            self.stays_hot
        )
    }
}

/// When one message's fate next changes after `now_secs`, if
/// ever. Safety keeps and unknown ages never cross; a purge
/// candidate has nowhere colder to go. A hot message crosses
/// at the hot window, an archived one at the archive window.
pub fn next_crossing_secs(facts: &MessageFacts, policy: Policy, now_secs: i64) -> Option<i64> {
    let (fate, _) = judge(facts, policy, now_secs);
    let posted_at = facts.posted_at_secs?;
    let window_days = match fate {
        Fate::Keep => {
            // Only a within-hot-window keep can cross later;
            // every safety keep is forever.
            if judge(facts, policy, i64::MAX / 2).0 == Fate::Keep {
                return None;
            }
            policy.hot_days
        }
        Fate::Archive => policy.archive_days,
        Fate::PurgeCandidate => return None,
    };
    let crossing = posted_at.saturating_add(window_days.saturating_mul(SECS_PER_DAY));
    // Clock-skewed or already-passed crossings are not future
    // events; report only crossings still ahead of now.
    (crossing > now_secs).then_some(crossing)
}

/// Forecast crossings over a batch under the live policy.
/// Pure: same rows, policy, now and horizon always give the
/// same forecast, and nothing is deleted or moved.
pub fn forecast(
    messages: &[MessageFacts],
    policy: Policy,
    now_secs: i64,
    horizon_days: i64,
) -> Forecast {
    let horizon_days = horizon_days.clamp(0, MAX_FORECAST_DAYS);
    let then = now_secs.saturating_add(horizon_days.saturating_mul(SECS_PER_DAY));
    let mut result = Forecast {
        horizon_days,
        crossing_to_archive_ids: Vec::new(),
        crossing_to_purge_ids: Vec::new(),
        already_cold: 0,
        stays_hot: 0,
        next_crossing_secs: None,
    };
    for facts in messages {
        let now_fate = judge(facts, policy, now_secs).0;
        let then_fate = judge(facts, policy, then).0;
        match (now_fate, then_fate) {
            (Fate::Keep, Fate::Keep) => result.stays_hot += 1,
            (Fate::Keep, Fate::Archive) => result.crossing_to_archive_ids.push(facts.id),
            (_, Fate::PurgeCandidate) if now_fate != Fate::PurgeCandidate => {
                result.crossing_to_purge_ids.push(facts.id)
            }
            _ => {}
        }
        if now_fate != Fate::Keep {
            result.already_cold += 1;
        }
        if let Some(crossing) = next_crossing_secs(facts, policy, now_secs) {
            result.next_crossing_secs = Some(match result.next_crossing_secs {
                Some(soonest) => soonest.min(crossing),
                None => crossing,
            });
        }
    }
    result
}

/// Default timeline bucket: one week, the owner's review
/// cadence for when crossings land.
pub const DEFAULT_BUCKET_DAYS: i64 = 7;
/// Widest timeline bucket: a month. Wider buckets hide the
/// very bunching the timeline exists to show.
pub const MAX_BUCKET_DAYS: i64 = 30;

/// Judge a proposed timeline bucket width from owner input.
/// Missing means weekly; out-of-range values are clamped to
/// 1..=30 days and the second return says whether clamping
/// changed anything, so the dashboard shows the judged
/// width, never the raw typo. Zero or negative widths would
/// divide by nothing, so they clamp up to a single day.
pub fn timeline_bucket_days(bucket_days: Option<i64>) -> (i64, bool) {
    let raw = bucket_days.unwrap_or(DEFAULT_BUCKET_DAYS);
    let judged = raw.clamp(1, MAX_BUCKET_DAYS);
    (judged, judged != raw)
}

/// One slice of the retention timeline: crossings landing in
/// `[start_day, end_day)` days from now, split by where they
/// land. Counts only — ids stay with forecast/plan, the
/// timeline answers "when", not "which".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineBucket {
    pub start_day: i64,
    pub end_day: i64,
    pub to_archive: usize,
    pub to_purge: usize,
}

impl TimelineBucket {
    pub fn crossing(&self) -> usize {
        self.to_archive + self.to_purge
    }
}

/// When crossings land within a horizon, bucketed by judged
/// width. Safety keeps (owner, pinned, replied, unknown
/// age) are never bucketed, because they never cross;
/// crossings past the horizon are counted separately so a
/// quiet timeline never reads as "nothing ever crosses".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    pub horizon_days: i64,
    pub bucket_days: i64,
    pub buckets: Vec<TimelineBucket>,
    /// Already archive or purge-candidate now.
    pub already_cold: usize,
    /// Kept now and not crossing within the horizon.
    pub stays_hot: usize,
    /// Crossing, but only after the horizon ends.
    pub beyond_horizon: usize,
}

impl Timeline {
    pub fn crossing(&self) -> usize {
        self.buckets.iter().map(TimelineBucket::crossing).sum()
    }

    /// The bucket carrying the heaviest crossing load, if
    /// any bucket carries load at all. Ties keep the
    /// earliest bucket: the soonest bunching is the one the
    /// owner must plan for first.
    pub fn busiest_bucket(&self) -> Option<&TimelineBucket> {
        self.buckets
            .iter()
            .filter(|bucket| bucket.crossing() > 0)
            .fold(None, |best: Option<&TimelineBucket>, bucket| match best {
                Some(current) if current.crossing() >= bucket.crossing() => Some(current),
                _ => Some(bucket),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.crossing() == 0 {
            return format!(
                "retention timeline: nothing crosses in the next {} days ({} already cold, {} stay hot, {} cross later)",
                self.horizon_days, self.already_cold, self.stays_hot, self.beyond_horizon
            );
        }
        let busiest = self
            .busiest_bucket()
            .map(|bucket| {
                format!(
                    "; busiest days {}-{} with {} crossings",
                    bucket.start_day,
                    bucket.end_day,
                    bucket.crossing()
                )
            })
            .unwrap_or_default();
        format!(
            "retention timeline: {} messages cross in the next {} days in {}-day buckets{} ({} already cold, {} stay hot, {} cross later)",
            self.crossing(),
            self.horizon_days,
            self.bucket_days,
            busiest,
            self.already_cold,
            self.stays_hot,
            self.beyond_horizon
        )
    }
}

/// Bucket every future crossing within the horizon by when
/// it lands. Pure: same rows, policy, now, horizon and
/// width always give the same timeline, and nothing is
/// deleted or moved. A crossing exactly on a bucket edge
/// belongs to the bucket starting that day, except at the
/// horizon edge itself, which clamps into the last bucket
/// so an in-horizon crossing is never dropped.
pub fn timeline(
    messages: &[MessageFacts],
    policy: Policy,
    now_secs: i64,
    horizon_days: i64,
    bucket_days: i64,
) -> Timeline {
    let horizon_days = horizon_days.clamp(0, MAX_FORECAST_DAYS);
    let bucket_days = bucket_days.clamp(1, MAX_BUCKET_DAYS);
    let bucket_count = if horizon_days == 0 {
        0
    } else {
        (horizon_days + bucket_days - 1) / bucket_days
    };
    let mut buckets: Vec<TimelineBucket> = (0..bucket_count)
        .map(|index| TimelineBucket {
            start_day: index * bucket_days,
            end_day: ((index + 1) * bucket_days).min(horizon_days),
            to_archive: 0,
            to_purge: 0,
        })
        .collect();
    let horizon_end = now_secs.saturating_add(horizon_days.saturating_mul(SECS_PER_DAY));
    let mut result = Timeline {
        horizon_days,
        bucket_days,
        buckets: Vec::new(),
        already_cold: 0,
        stays_hot: 0,
        beyond_horizon: 0,
    };
    for facts in messages {
        let now_fate = judge(facts, policy, now_secs).0;
        if now_fate != Fate::Keep {
            result.already_cold += 1;
        }
        match next_crossing_secs(facts, policy, now_secs) {
            Some(crossing) if crossing <= horizon_end && !buckets.is_empty() => {
                let offset_days = (crossing - now_secs) / SECS_PER_DAY;
                let index = ((offset_days / bucket_days) as usize).min(buckets.len() - 1);
                match now_fate {
                    Fate::Keep => buckets[index].to_archive += 1,
                    Fate::Archive => buckets[index].to_purge += 1,
                    Fate::PurgeCandidate => {}
                }
            }
            Some(_) => {
                result.beyond_horizon += 1;
                if now_fate == Fate::Keep {
                    result.stays_hot += 1;
                }
            }
            None => {
                if now_fate == Fate::Keep {
                    result.stays_hot += 1;
                }
            }
        }
    }
    result.buckets = buckets;
    result
}

#[cfg(test)]
mod timeline_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn facts(id: i64, age_days: i64) -> MessageFacts {
        MessageFacts {
            id,
            author: Author::Agent,
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn bucket_width_defaults_and_clamps() {
        assert_eq!(timeline_bucket_days(None), (DEFAULT_BUCKET_DAYS, false));
        assert_eq!(timeline_bucket_days(Some(1)), (1, false));
        assert_eq!(timeline_bucket_days(Some(0)), (1, true));
        assert_eq!(timeline_bucket_days(Some(-9)), (1, true));
        assert_eq!(
            timeline_bucket_days(Some(9_999)),
            (MAX_BUCKET_DAYS, true)
        );
    }

    #[test]
    fn timeline_buckets_crossings_by_when_they_land() {
        // Live policy hot 14d / archive 180d, weekly buckets
        // over 21 days: age 13 crosses day 1 (bucket 0-7),
        // age 7 crosses day 7 exactly on the edge (bucket
        // 7-14), age 175 crosses to purge day 5 (bucket 0-7),
        // age 1 crosses day 13 (bucket 7-14), age 200 is
        // already cold, age 0 crosses day 14 (bucket 14-21).
        let rows = [
            facts(1, 13),
            facts(2, 7),
            facts(3, 175),
            facts(4, 1),
            facts(5, 200),
            facts(6, 0),
        ];
        let judged = timeline(&rows, Policy::default(), NOW, 21, 7);
        assert_eq!(judged.buckets.len(), 3);
        assert_eq!(judged.buckets[0].to_archive, 1);
        assert_eq!(judged.buckets[0].to_purge, 1);
        assert_eq!(judged.buckets[1].to_archive, 2);
        assert_eq!(judged.buckets[2].to_archive, 1);
        assert_eq!(judged.crossing(), 5);
        assert_eq!(judged.already_cold, 2);
        assert_eq!(judged.busiest_bucket().map(|b| b.start_day), Some(0));
        assert!(judged.summary_line().contains("busiest days 0-7"));
    }

    #[test]
    fn timeline_horizon_edge_clamps_into_last_bucket() {
        // Horizon shorter than one bucket: a crossing exactly
        // at the horizon edge is in-horizon and must land in
        // the single bucket, never vanish.
        let rows = [facts(1, 7)];
        let judged = timeline(&rows, Policy::default(), NOW, 7, 30);
        assert_eq!(judged.buckets.len(), 1);
        assert_eq!(judged.buckets[0].end_day, 7);
        assert_eq!(judged.crossing(), 1);
        // Zero horizon: no buckets, the crossing is later.
        let none = timeline(&rows, Policy::default(), NOW, 0, 7);
        assert!(none.buckets.is_empty());
        assert_eq!(none.crossing(), 0);
        assert_eq!(none.beyond_horizon, 1);
        assert_eq!(none.stays_hot, 1);
    }

    #[test]
    fn timeline_safety_keeps_are_never_bucketed() {
        let mut owner = facts(1, 10_000);
        owner.author = Author::Owner;
        let mut pinned = facts(2, 10_000);
        pinned.pinned = true;
        let mut replied = facts(3, 10_000);
        replied.reply_count = 1;
        let mut unknown = facts(4, 10_000);
        unknown.posted_at_secs = None;
        let rows = [owner, pinned, replied, unknown];
        let judged = timeline(&rows, Policy::default(), NOW, MAX_FORECAST_DAYS, 7);
        assert_eq!(judged.crossing(), 0);
        assert_eq!(judged.stays_hot, 4);
        assert_eq!(judged.beyond_horizon, 0);
        assert!(judged.busiest_bucket().is_none());
        assert!(judged.summary_line().contains("nothing crosses"));
    }

    #[test]
    fn timeline_empty_store_is_zeroes() {
        let judged = timeline(&[], Policy::default(), NOW, 30, 7);
        assert_eq!(judged.crossing(), 0);
        assert_eq!(judged.already_cold, 0);
        assert_eq!(judged.stays_hot, 0);
        assert_eq!(judged.buckets.len(), 5);
        assert_eq!(judged.buckets[4].start_day, 28);
        assert_eq!(judged.buckets[4].end_day, 30);
    }
}

#[cfg(test)]
mod forecast_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn facts(id: i64, age_days: i64) -> MessageFacts {
        MessageFacts {
            id,
            author: Author::Agent,
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn forecast_horizon_defaults_and_clamps() {
        assert_eq!(forecast_horizon(None), (DEFAULT_FORECAST_DAYS, false));
        assert_eq!(forecast_horizon(Some(7)), (7, false));
        assert_eq!(forecast_horizon(Some(-5)), (0, true));
        assert_eq!(
            forecast_horizon(Some(99_999)),
            (MAX_FORECAST_DAYS, true)
        );
    }

    #[test]
    fn forecast_splits_archive_and_purge_crossings() {
        // Live policy: hot 14d, archive 180d. In 7 days the
        // 10-day row reaches 17d (archive), the 175-day row
        // reaches 182d (purge), the 200-day row is already
        // purge, and the 1-day row stays hot at 8d.
        let rows = [facts(1, 10), facts(2, 175), facts(3, 200), facts(4, 1)];
        let judged = forecast(&rows, Policy::default(), NOW, 7);
        assert_eq!(judged.crossing_to_archive_ids, vec![1]);
        assert_eq!(judged.crossing_to_purge_ids, vec![2]);
        assert_eq!(judged.already_cold, 2);
        assert_eq!(judged.stays_hot, 1);
    }

    #[test]
    fn forecast_safety_keeps_never_cross() {
        let mut owner = facts(1, 10_000);
        owner.author = Author::Owner;
        let mut pinned = facts(2, 10_000);
        pinned.pinned = true;
        let mut replied = facts(3, 10_000);
        replied.reply_count = 1;
        let mut unknown = facts(4, 10_000);
        unknown.posted_at_secs = None;
        let rows = [owner, pinned, replied, unknown];
        let judged = forecast(&rows, Policy::default(), NOW, MAX_FORECAST_DAYS);
        assert_eq!(judged.crossing(), 0);
        assert_eq!(judged.stays_hot, 4);
        assert_eq!(judged.next_crossing_secs, None);
    }

    #[test]
    fn forecast_empty_store_is_zeroes() {
        let judged = forecast(&[], Policy::default(), NOW, 30);
        assert_eq!(judged.crossing(), 0);
        assert_eq!(judged.already_cold, 0);
        assert_eq!(judged.stays_hot, 0);
        assert!(judged.summary_line().contains("nothing crosses"));
    }

    #[test]
    fn next_crossing_is_the_soonest_window_edge() {
        // Age 13d under hot 14d crosses in exactly one day.
        let row = facts(1, 13);
        assert_eq!(
            next_crossing_secs(&row, Policy::default(), NOW),
            Some(NOW + SECS_PER_DAY)
        );
        // Already purge-candidate: nowhere colder to go.
        assert_eq!(
            next_crossing_secs(&facts(2, 200), Policy::default(), NOW),
            None
        );
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn facts(id: i64, age_days: i64) -> MessageFacts {
        MessageFacts {
            id,
            author: Author::Agent,
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn preview_defaults_match_live_policy() {
        let (policy, normalised) = preview_policy(None, None);
        assert_eq!(policy, Policy::default());
        assert!(!normalised);
    }

    #[test]
    fn preview_normalises_typos_toward_keeping() {
        let (policy, normalised) = preview_policy(Some(-3), Some(2));
        assert!(normalised);
        assert_eq!(policy.hot_days, 0);
        assert_eq!(policy.archive_days, 2);
        let (wide, wide_normalised) = preview_policy(Some(999_999), Some(999_999));
        assert!(wide_normalised);
        assert_eq!(wide.hot_days, MAX_PREVIEW_HOT_DAYS);
        assert_eq!(wide.archive_days, MAX_PREVIEW_ARCHIVE_DAYS);
        let (inverted, inv_normalised) = preview_policy(Some(90), Some(30));
        assert!(inv_normalised);
        assert_eq!(inverted.archive_days, 90);
    }

    #[test]
    fn delta_names_newly_cold_and_kept() {
        let msgs = [facts(1, 1), facts(2, 30), facts(3, 365)];
        let baseline = plan(&msgs, Policy::default(), NOW);
        let (stricter, _) = preview_policy(Some(0), Some(30));
        let proposed = plan(&msgs, stricter, NOW);
        let delta = plan_delta(&baseline, &proposed);
        assert_eq!(delta.newly_cold_ids, vec![1]);
        assert!(delta.newly_kept_ids.is_empty());
        assert_eq!(delta.keep_delta, -1);
        assert!(delta.changed >= 1);
        assert!(delta.summary_line().contains("newly cold"));
        let (looser, _) = preview_policy(Some(400), Some(400));
        let relaxed = plan(&msgs, looser, NOW);
        let back = plan_delta(&baseline, &relaxed);
        assert_eq!(back.newly_kept_ids, vec![2, 3]);
        assert_eq!(back.keep_delta, 2);
    }

    #[test]
    fn delta_of_identical_plans_is_zero() {
        let msgs = [facts(4, 30)];
        let baseline = plan(&msgs, Policy::default(), NOW);
        let delta = plan_delta(&baseline, &baseline.clone());
        assert_eq!(delta.changed, 0);
        assert_eq!(delta.keep_delta, 0);
        assert!(delta.summary_line().contains("changes nothing"));
    }

    #[test]
    fn safety_rules_survive_any_preview() {
        // Owner/pinned/replied rows stay kept even under the
        // strictest preview the owner can type.
        let mut owner = facts(5, 10_000);
        owner.author = Author::Owner;
        let mut pinned = facts(6, 10_000);
        pinned.pinned = true;
        let (strictest, _) = preview_policy(Some(0), Some(0));
        let proposed = plan(&[owner, pinned], strictest, NOW);
        assert_eq!(proposed.keep, 2);
        assert_eq!(proposed.purge_candidates, 0);
    }
}

/// Age bands for the cohort view, in days: `[start, end)`.
/// The edges mirror the owner's cadences — a day, a week,
/// the hot window's neighbourhood, a quarter, the archive
/// window — so a band boundary is always a day the owner
/// already reasons about. The last band is open-ended.
pub const COHORT_BANDS: [(i64, Option<i64>); 6] = [
    (0, Some(1)),
    (1, Some(7)),
    (7, Some(30)),
    (30, Some(90)),
    (90, Some(180)),
    (180, None),
];

/// One age cohort: messages whose age lands in
/// `[start_day, end_day)` days (open-ended when `end_day`
/// is `None`), split by their current fate. Counts only —
/// cohorts answer "how old is the store", ids stay with
/// plan/forecast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cohort {
    pub start_day: i64,
    pub end_day: Option<i64>,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
}

impl Cohort {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    /// Human band label, e.g. `7-30d` or `180d+`.
    pub fn label(&self) -> String {
        match self.end_day {
            Some(end) => format!("{}-{}d", self.start_day, end),
            None => format!("{}d+", self.start_day),
        }
    }
}

/// The store's age shape under the live policy. Unknown-age
/// rows are counted separately and never placed in a band:
/// missing data must not read as any particular age, the
/// same rule that keeps them forever in `judge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cohorts {
    pub bands: Vec<Cohort>,
    pub unknown_age: usize,
}

impl Cohorts {
    pub fn total(&self) -> usize {
        self.bands.iter().map(Cohort::total).sum::<usize>() + self.unknown_age
    }

    /// The band carrying the most messages, if any band
    /// carries any. Ties keep the youngest band: recent
    /// growth is the shape the owner acts on first.
    pub fn largest_band(&self) -> Option<&Cohort> {
        self.bands
            .iter()
            .filter(|band| band.total() > 0)
            .fold(None, |best: Option<&Cohort>, band| match best {
                Some(current) if current.total() >= band.total() => Some(current),
                _ => Some(band),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention cohorts: store is empty".to_string();
        }
        let largest = self
            .largest_band()
            .map(|band| {
                format!(
                    "; largest cohort {} with {} messages",
                    band.label(),
                    band.total()
                )
            })
            .unwrap_or_default();
        format!(
            "retention cohorts: {} messages by age{}{}",
            self.total(),
            largest,
            if self.unknown_age > 0 {
                format!(" ({} unknown age)", self.unknown_age)
            } else {
                String::new()
            }
        )
    }
}

/// Bucket every message by age band and current fate. Pure:
/// same rows, policy and now always give the same cohorts,
/// and nothing is deleted or moved. An age exactly on a
/// band edge belongs to the band starting that day;
/// future-dated rows clamp into the youngest band rather
/// than vanishing, and safety keeps appear inside their
/// band as `keep`, so an old band full of keeps reads as
/// protected history, not purge pressure.
pub fn cohorts(messages: &[MessageFacts], policy: Policy, now_secs: i64) -> Cohorts {
    let mut bands: Vec<Cohort> = COHORT_BANDS
        .iter()
        .map(|&(start_day, end_day)| Cohort {
            start_day,
            end_day,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
        })
        .collect();
    let mut unknown_age = 0;
    for facts in messages {
        let Some(posted) = facts.posted_at_secs else {
            unknown_age += 1;
            continue;
        };
        let age_days = ((now_secs - posted) / SECS_PER_DAY).max(0);
        let index = COHORT_BANDS
            .iter()
            .rposition(|&(start, _)| age_days >= start)
            .unwrap_or(0);
        match judge(facts, policy, now_secs).0 {
            Fate::Keep => bands[index].keep += 1,
            Fate::Archive => bands[index].archive += 1,
            Fate::PurgeCandidate => bands[index].purge_candidates += 1,
        }
    }
    Cohorts { bands, unknown_age }
}

#[cfg(test)]
mod cohort_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn facts(id: i64, age_days: i64) -> MessageFacts {
        MessageFacts {
            id,
            author: Author::Agent,
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn cohorts_bucket_by_age_band_and_fate() {
        // Live policy hot 14d / archive 180d: age 0 and 6
        // keep in bands 0-1/1-7, age 20 archives in 7-30,
        // age 100 archives in 90-180, age 200 is a purge
        // candidate in 180+.
        let rows = [facts(1, 0), facts(2, 6), facts(3, 20), facts(4, 100), facts(5, 200)];
        let judged = cohorts(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.bands[0].keep, 1);
        assert_eq!(judged.bands[1].keep, 1);
        assert_eq!(judged.bands[2].archive, 1);
        assert_eq!(judged.bands[4].archive, 1);
        assert_eq!(judged.bands[5].purge_candidates, 1);
        assert_eq!(judged.bands[5].label(), "180d+");
        assert!(judged.summary_line().contains("5 messages by age"));
    }

    #[test]
    fn cohort_edges_belong_to_the_band_starting_that_day() {
        let rows = [facts(1, 1), facts(2, 7), facts(3, 30), facts(4, 90), facts(5, 180)];
        let judged = cohorts(&rows, Policy::default(), NOW);
        for (index, band) in judged.bands.iter().enumerate().skip(1) {
            assert_eq!(band.total(), 1, "band {index}");
        }
        assert_eq!(judged.bands[0].total(), 0);
    }

    #[test]
    fn unknown_age_and_future_rows_never_vanish() {
        let mut unknown = facts(1, 500);
        unknown.posted_at_secs = None;
        let future = facts(2, -3);
        let judged = cohorts(&[unknown, future], Policy::default(), NOW);
        assert_eq!(judged.unknown_age, 1);
        assert_eq!(judged.bands[0].keep, 1);
        assert_eq!(judged.total(), 2);
        assert!(judged.summary_line().contains("1 unknown age"));
    }

    #[test]
    fn safety_keeps_show_inside_their_old_band() {
        let mut owner = facts(1, 900);
        owner.author = Author::Owner;
        let judged = cohorts(&[owner], Policy::default(), NOW);
        assert_eq!(judged.bands[5].keep, 1);
        assert_eq!(judged.bands[5].purge_candidates, 0);
        assert_eq!(judged.largest_band().map(|b| b.start_day), Some(180));
    }

    #[test]
    fn empty_store_cohorts_are_honest_zeroes() {
        let judged = cohorts(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.largest_band(), None);
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// Most named agent authors the author view lists before
/// folding the tail into `other_agents`. The owner reads
/// who carries the store, not a census of every engineer
/// who ever posted once; the fold keeps totals exact.
pub const MAX_AUTHOR_ROWS: usize = 10;

/// One author's rows split by current fate. Counts only —
/// author names are roster data the owner already sees,
/// bodies and ids stay out, exactly as in cohorts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorRow {
    pub name: String,
    pub owner: bool,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
}

impl AuthorRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    /// Rows that would leave the hot room under the live
    /// policy: archive plus purge-candidates.
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    fn blank(name: &str, owner: bool) -> Self {
        Self {
            name: name.to_string(),
            owner,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
        }
    }

    fn add(&mut self, fate: Fate) {
        match fate {
            Fate::Keep => self.keep += 1,
            Fate::Archive => self.archive += 1,
            Fate::PurgeCandidate => self.purge_candidates += 1,
        }
    }

    fn absorb(&mut self, other: &AuthorRow) {
        self.keep += other.keep;
        self.archive += other.archive;
        self.purge_candidates += other.purge_candidates;
    }
}

/// The store split by author under the live policy: the
/// owner first (orders, kept forever), then the busiest
/// agent authors, then every remaining agent folded into
/// one `other_agents` row so the totals still add up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authors {
    pub rows: Vec<AuthorRow>,
    pub distinct_authors: usize,
}

impl Authors {
    pub fn total(&self) -> usize {
        self.rows.iter().map(AuthorRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(AuthorRow::cold).sum()
    }

    /// The author carrying the most rows, owner included.
    /// Ties keep the earlier row, so the owner wins a tie:
    /// orders are the shape the owner acts on first.
    pub fn largest_author(&self) -> Option<&AuthorRow> {
        self.rows
            .iter()
            .filter(|row| row.total() > 0)
            .fold(None, |best: Option<&AuthorRow>, row| match best {
                Some(current) if current.total() >= row.total() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention authors: store is empty".to_string();
        }
        let largest = self
            .largest_author()
            .map(|row| {
                format!(
                    "; largest author {} with {} messages",
                    row.name,
                    row.total()
                )
            })
            .unwrap_or_default();
        format!(
            "retention authors: {} messages from {} authors, {} cold{}",
            self.total(),
            self.distinct_authors,
            self.cold(),
            largest
        )
    }
}

/// Bucket every live row by author and current fate. Pure:
/// same rows, policy and now always give the same split,
/// and nothing is deleted or moved. Reserved owner names
/// fold into one owner row however they were cased; agent
/// authors sort by total descending, name ascending on a
/// tie, so the view is stable between reads. Safety keeps
/// appear as `keep` under their author, so an author full
/// of old keeps reads as protected history, not pressure.
pub fn authors(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Authors {
    let mut owner_row = AuthorRow::blank("owner", true);
    let mut agents: Vec<AuthorRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let fate = judge(&facts, policy, now_secs).0;
        if facts.author == Author::Owner {
            owner_row.add(fate);
            continue;
        }
        match agents.iter_mut().find(|a| a.name == row.agent_name) {
            Some(existing) => existing.add(fate),
            None => {
                let mut fresh = AuthorRow::blank(&row.agent_name, false);
                fresh.add(fate);
                agents.push(fresh);
            }
        }
    }
    let distinct_authors = agents.len() + usize::from(owner_row.total() > 0);
    agents.sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.name.cmp(&b.name)));
    let mut out: Vec<AuthorRow> = Vec::new();
    if owner_row.total() > 0 {
        out.push(owner_row);
    }
    if agents.len() > MAX_AUTHOR_ROWS {
        let tail = agents.split_off(MAX_AUTHOR_ROWS);
        let mut other = AuthorRow::blank("other_agents", false);
        for row in &tail {
            other.absorb(row);
        }
        out.extend(agents);
        out.push(other);
    } else {
        out.extend(agents);
    }
    Authors {
        rows: out,
        distinct_authors,
    }
}

#[cfg(test)]
mod author_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn row(id: i64, agent: &str, age_days: i64) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn authors_split_by_fate_owner_first() {
        // Live policy hot 14d / archive 180d: owner rows
        // keep however old, agent rows age into archive
        // then purge-candidate under their own name.
        let rows = [
            row(1, "you", 900),
            row(2, "Owner", 900),
            row(3, "theorem-101", 1),
            row(4, "theorem-101", 30),
            row(5, "theorem-101", 300),
            row(6, "lean-54", 30),
        ];
        let judged = authors(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 6);
        assert_eq!(judged.distinct_authors, 3);
        assert_eq!(judged.rows[0].name, "owner");
        assert_eq!(judged.rows[0].keep, 2);
        assert_eq!(judged.rows[0].purge_candidates, 0);
        assert_eq!(judged.rows[1].name, "theorem-101");
        assert_eq!(judged.rows[1].keep, 1);
        assert_eq!(judged.rows[1].archive, 1);
        assert_eq!(judged.rows[1].purge_candidates, 1);
        assert_eq!(judged.cold(), 3);
        assert!(judged.summary_line().contains("6 messages from 3 authors"));
    }

    #[test]
    fn tail_authors_fold_into_other_agents_totals_exact() {
        let rows: Vec<LiveRow> = (0..MAX_AUTHOR_ROWS as i64 + 3)
            .map(|i| row(i + 1, &format!("agent-{i:02}"), 1))
            .collect();
        let judged = authors(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), MAX_AUTHOR_ROWS + 3);
        assert_eq!(judged.distinct_authors, MAX_AUTHOR_ROWS + 3);
        assert_eq!(judged.rows.len(), MAX_AUTHOR_ROWS + 1);
        let other = judged.rows.last().expect("fold row");
        assert_eq!(other.name, "other_agents");
        assert_eq!(other.total(), 3);
    }

    #[test]
    fn ties_sort_by_name_and_empty_is_honest_zeroes() {
        let rows = [row(1, "zeta", 1), row(2, "alpha", 1)];
        let judged = authors(&rows, Policy::default(), NOW);
        assert_eq!(judged.rows[0].name, "alpha");
        assert_eq!(judged.largest_author().map(|r| r.name.as_str()), Some("alpha"));
        let empty = authors(&[], Policy::default(), NOW);
        assert_eq!(empty.total(), 0);
        assert_eq!(empty.distinct_authors, 0);
        assert_eq!(empty.largest_author(), None);
        assert!(empty.summary_line().contains("store is empty"));
    }
}

/// One thread shape's rows split by current fate. Shapes
/// follow the safety priority in `judge`: owner first, then
/// pinned, then thread roots with replies, then plain rows
/// that age on their own. A pinned root counts once, as
/// pinned — shapes never double-count a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    pub shape: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
}

impl ThreadRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    fn blank(shape: &'static str) -> Self {
        Self { shape, keep: 0, archive: 0, purge_candidates: 0 }
    }

    fn add(&mut self, fate: Fate) {
        match fate {
            Fate::Keep => self.keep += 1,
            Fate::Archive => self.archive += 1,
            Fate::PurgeCandidate => self.purge_candidates += 1,
        }
    }
}

/// The store split by thread shape under the live policy:
/// how much is protected history (owner, pinned, thread
/// roots) and how much is plain rows ageing into archive
/// or purge-candidate pressure. Counts only, deletes
/// nothing, exactly as authors and cohorts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Threads {
    pub rows: Vec<ThreadRow>,
}

impl Threads {
    pub fn total(&self) -> usize {
        self.rows.iter().map(ThreadRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(ThreadRow::cold).sum()
    }

    /// Rows in a safety shape: owner, pinned or thread
    /// root. These keep however old they are, so this is
    /// the protected share of the store.
    pub fn protected(&self) -> usize {
        self.rows.iter().filter(|r| r.shape != "plain").map(ThreadRow::total).sum()
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention threads: store is empty".to_string();
        }
        format!(
            "retention threads: {} messages, {} protected (owner/pinned/thread roots), {} cold",
            self.total(),
            self.protected(),
            self.cold()
        )
    }
}

/// Bucket every live row by thread shape and current fate.
/// Pure: same rows, policy and now always give the same
/// split, and nothing is deleted or moved. Shape priority
/// mirrors `judge`, so a row's shape explains its safety
/// keep instead of hiding it inside an age band.
pub fn threads(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Threads {
    let mut shapes = vec![
        ThreadRow::blank("owner"),
        ThreadRow::blank("pinned"),
        ThreadRow::blank("thread_root"),
        ThreadRow::blank("plain"),
    ];
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let fate = judge(&facts, policy, now_secs).0;
        let index = if facts.author == Author::Owner {
            0
        } else if row.pinned {
            1
        } else if row.reply_count > 0 {
            2
        } else {
            3
        };
        shapes[index].add(fate);
    }
    Threads { rows: shapes }
}

#[cfg(test)]
mod thread_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn row(id: i64, agent: &str, age_days: i64) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn threads_split_by_shape_and_fate() {
        // Live policy hot 14d / archive 180d: safety shapes
        // keep however old, plain rows age into archive
        // then purge-candidate.
        let mut pinned = row(2, "lean-54", 900);
        pinned.pinned = true;
        pinned.reply_count = 3;
        let mut root = row(3, "theorem-103", 900);
        root.reply_count = 2;
        let rows = [
            row(1, "you", 900),
            pinned,
            root,
            row(4, "audit-57", 1),
            row(5, "audit-57", 30),
            row(6, "audit-57", 300),
        ];
        let judged = threads(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 6);
        assert_eq!(judged.protected(), 3);
        assert_eq!(judged.rows[0].shape, "owner");
        assert_eq!(judged.rows[0].keep, 1);
        // Pinned root counts once, as pinned, never twice.
        assert_eq!(judged.rows[1].total(), 1);
        assert_eq!(judged.rows[1].keep, 1);
        assert_eq!(judged.rows[2].total(), 1);
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(judged.rows[3].keep, 1);
        assert_eq!(judged.rows[3].archive, 1);
        assert_eq!(judged.rows[3].purge_candidates, 1);
        assert_eq!(judged.cold(), 2);
        assert!(judged.summary_line().contains("6 messages, 3 protected"));
    }

    #[test]
    fn empty_store_threads_are_honest_zeroes() {
        let judged = threads(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.protected(), 0);
        assert_eq!(judged.rows.len(), 4);
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// One retention reason's rows split by current fate. The
/// reason is the audit trail: safety reasons (owner, pinned,
/// has replies, age unknown) keep however old the row is,
/// while the age reasons explain every archive and purge
/// candidate. Each row lands in exactly one reason row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReasonRow {
    pub reason: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
}

impl ReasonRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    fn blank(reason: &'static str) -> Self {
        Self { reason, keep: 0, archive: 0, purge_candidates: 0 }
    }

    fn add(&mut self, fate: Fate) {
        match fate {
            Fate::Keep => self.keep += 1,
            Fate::Archive => self.archive += 1,
            Fate::PurgeCandidate => self.purge_candidates += 1,
        }
    }
}

/// The store split by retention reason under the live
/// policy: how much is protected history and why, and how
/// much cold pressure is past-hot versus past-archive.
/// Counts only, deletes nothing, exactly as threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reasons {
    pub rows: Vec<ReasonRow>,
}

impl Reasons {
    pub fn total(&self) -> usize {
        self.rows.iter().map(ReasonRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(ReasonRow::cold).sum()
    }

    /// Rows kept by a safety reason, never by age alone.
    pub fn protected(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| {
                matches!(
                    r.reason,
                    "owner_authored" | "pinned" | "has_replies" | "age_unknown"
                )
            })
            .map(ReasonRow::total)
            .sum()
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention reasons: store is empty".to_string();
        }
        format!(
            "retention reasons: {} messages, {} protected by safety reason, {} cold",
            self.total(),
            self.protected(),
            self.cold()
        )
    }
}

/// Bucket every live row by retention reason and fate.
/// Pure: same rows, policy and now always give the same
/// split, and nothing is deleted or moved. Reason order
/// mirrors `judge` priority, so the audit trail reads in
/// the order the safety rules fire.
pub fn reasons(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Reasons {
    let mut buckets = vec![
        ReasonRow::blank("owner_authored"),
        ReasonRow::blank("pinned"),
        ReasonRow::blank("has_replies"),
        ReasonRow::blank("age_unknown"),
        ReasonRow::blank("within_hot_window"),
        ReasonRow::blank("past_hot_window"),
        ReasonRow::blank("past_archive_window"),
    ];
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = match reason {
            Reason::OwnerAuthored => 0,
            Reason::Pinned => 1,
            Reason::HasReplies => 2,
            Reason::AgeUnknown => 3,
            Reason::WithinHotWindow => 4,
            Reason::PastHotWindow => 5,
            Reason::PastArchiveWindow => 6,
        };
        buckets[index].add(fate);
    }
    Reasons { rows: buckets }
}

#[cfg(test)]
mod reason_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn row(id: i64, agent: &str, age_days: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs: age_days.map(|d| NOW - d * SECS_PER_DAY),
        }
    }

    #[test]
    fn reasons_split_by_audit_trail_and_fate() {
        let mut pinned = row(2, "lean-55", Some(900));
        pinned.pinned = true;
        let mut root = row(3, "theorem-104", Some(900));
        root.reply_count = 2;
        let rows = [
            row(1, "you", Some(900)),
            pinned,
            root,
            row(4, "audit-57", None),
            row(5, "audit-57", Some(1)),
            row(6, "audit-57", Some(30)),
            row(7, "audit-57", Some(300)),
        ];
        let judged = reasons(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 7);
        assert_eq!(judged.protected(), 4);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].reason, "owner_authored");
        assert_eq!(judged.rows[0].keep, 1);
        assert_eq!(judged.rows[3].reason, "age_unknown");
        assert_eq!(judged.rows[3].keep, 1);
        assert_eq!(judged.rows[5].archive, 1);
        assert_eq!(judged.rows[6].purge_candidates, 1);
        assert!(judged.summary_line().contains("7 messages, 4 protected"));
    }

    #[test]
    fn empty_store_reasons_are_honest_zeroes() {
        let judged = reasons(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.protected(), 0);
        assert_eq!(judged.rows.len(), 7);
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// One room's rows split by current fate, with the protected
/// share named: safety keeps (owner, pinned, thread root,
/// age unknown) never read as cold pressure, so a room full
/// of old protected history is not a purge candidate room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomRow {
    pub room: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl RoomRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    /// Cold share in permille (integer, no float): 0..=1000.
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by room under the live policy: which room
/// carries the cold pressure, and how much of each room is
/// protected history. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rooms {
    pub rows: Vec<RoomRow>,
}

impl Rooms {
    pub fn total(&self) -> usize {
        self.rows.iter().map(RoomRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(RoomRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Room with the most cold rows; ties keep the first in
    /// sorted order (cold desc, then name), so the answer is
    /// deterministic for the same store.
    pub fn coldest_room(&self) -> Option<&RoomRow> {
        self.rows.iter().filter(|r| r.cold() > 0).max_by(|a, b| {
            a.cold().cmp(&b.cold()).then_with(|| b.room.cmp(&a.room))
        })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention rooms: store is empty".to_string();
        }
        let coldest = self
            .coldest_room()
            .map(|r| format!("; coldest {} with {} cold", r.room, r.cold()))
            .unwrap_or_default();
        format!(
            "retention rooms: {} messages in {} rooms, {} protected, {} cold{}",
            self.total(),
            self.rows.len(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by room and current fate. Pure:
/// same rows, policy and now always give the same split,
/// sorted cold-desc then room name, and nothing is deleted
/// or moved. Protected counts safety-reason keeps only.
pub fn rooms(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Rooms {
    let mut out: Vec<RoomRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = match out.iter().position(|r| r.room == row.room) {
            Some(i) => i,
            None => {
                out.push(RoomRow {
                    room: row.room.clone(),
                    keep: 0,
                    archive: 0,
                    purge_candidates: 0,
                    protected: 0,
                });
                out.len() - 1
            }
        };
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    out.sort_by(|a, b| b.cold().cmp(&a.cold()).then_with(|| a.room.cmp(&b.room)));
    Rooms { rows: out }
}

#[cfg(test)]
mod room_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn row(id: i64, room: &str, agent: &str, age_days: i64) -> LiveRow {
        LiveRow {
            id,
            room: room.to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs: Some(NOW - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn rooms_split_by_room_fate_and_protected() {
        let rows = [
            row(1, "agi-lab", "you", 900),
            row(2, "agi-lab", "theorem-107", 300),
            row(3, "upgrade-lab", "ui-55", 30),
            row(4, "upgrade-lab", "ui-55", 1),
            row(5, "rewrite-lab", "brainGAS-qa", 1),
        ];
        let judged = rooms(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 1);
        assert_eq!(judged.cold(), 2);
        // Cold tie (1 each) sorts by room name.
        assert_eq!(judged.rows[0].room, "agi-lab");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[0].purge_candidates, 1);
        assert_eq!(judged.rows[0].cold_permille(), 500);
        assert_eq!(judged.rows[1].room, "upgrade-lab");
        assert_eq!(judged.rows[1].archive, 1);
        assert_eq!(judged.rows[2].room, "rewrite-lab");
        assert_eq!(judged.coldest_room().map(|r| r.room.as_str()), Some("agi-lab"));
        assert!(judged.summary_line().contains("5 messages in 3 rooms"));
    }

    #[test]
    fn empty_store_rooms_are_honest_zeroes() {
        let judged = rooms(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert!(judged.rows.is_empty());
        assert!(judged.coldest_room().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hour bands for the posted-at split. Fixed six-hour
/// bands, named for the owner's day; stored rows are UTC by
/// convention here, so the band is named UTC wherever shown.
pub const HOUR_BANDS: [&str; 5] = ["night", "morning", "afternoon", "evening", "unknown"];

/// Band index for a posted-at timestamp: 00-05 night,
/// 06-11 morning, 12-17 afternoon, 18-23 evening (UTC).
/// Unknown age lands in its own band and stays protected —
/// missing data must never read as a cold hour.
pub fn hour_band(posted_at_secs: Option<i64>) -> usize {
    match posted_at_secs {
        None => 4,
        Some(secs) => {
            let hour = secs.rem_euclid(SECS_PER_DAY) / 3_600;
            (hour / 6) as usize
        }
    }
}

/// One UTC hour band's rows split by current fate, with the
/// protected share named, mirroring the room split: safety
/// keeps never read as cold pressure for that band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HourRow {
    pub band: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HourRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    /// Cold share in permille (integer, no float): 0..=1000.
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC hour band under the live policy:
/// when cold pressure was created, and how much of each
/// band is protected history. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hours {
    pub rows: Vec<HourRow>,
}

impl Hours {
    pub fn total(&self) -> usize {
        self.rows.iter().map(HourRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(HourRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Band with the most cold rows; ties keep the earliest
    /// band in fixed order, so the answer is deterministic.
    pub fn coldest_band(&self) -> Option<&HourRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HourRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hours: store is empty".to_string();
        }
        let coldest = self
            .coldest_band()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.band, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hours: {} messages by UTC hour band, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC hour band and current fate.
/// Pure: same rows, policy and now always give the same
/// split, in fixed band order, and nothing is deleted or
/// moved. Protected counts safety-reason keeps only.
pub fn hours(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Hours {
    let mut out: Vec<HourRow> = HOUR_BANDS
        .iter()
        .map(|band| HourRow {
            band,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hour_band(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Hours { rows: out }
}

#[cfg(test)]
mod hour_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC; ages below keep the hour exact.
    const MIDNIGHT: i64 = 1_798_588_800;
    const NOW: i64 = MIDNIGHT + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn hour_bands_split_by_utc_hour_and_fate() {
        assert_eq!(hour_band(Some(MIDNIGHT)), 0);
        assert_eq!(hour_band(Some(MIDNIGHT + 6 * 3_600)), 1);
        assert_eq!(hour_band(Some(MIDNIGHT + 12 * 3_600)), 2);
        assert_eq!(hour_band(Some(MIDNIGHT + 18 * 3_600)), 3);
        assert_eq!(hour_band(None), 4);
        let rows = [
            // Owner order at night, old: protected keep.
            row(1, "you", Some(MIDNIGHT + 2 * 3_600)),
            // Agent rows 400 days old: purge candidates.
            row(2, "theorem-109", Some(MIDNIGHT + 8 * 3_600)),
            row(3, "ui-56", Some(MIDNIGHT + 9 * 3_600)),
            // Unknown age: protected keep in its own band.
            row(4, "api-56", None),
        ];
        let judged = hours(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].band, "night");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[4].band, "unknown");
        assert_eq!(judged.rows[4].keep, 1);
        assert_eq!(judged.coldest_band().map(|r| r.band), Some("morning"));
        assert!(judged.summary_line().contains("4 messages by UTC hour band"));
    }

    #[test]
    fn empty_store_hours_are_honest_zeroes() {
        let judged = hours(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 5);
        assert!(judged.coldest_band().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC weekdays for the posted-at split, Monday first,
/// unknown last: which days create cold pressure.
pub const WEEKDAYS: [&str; 8] = [
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "unknown",
];

/// Weekday index for a posted-at timestamp (UTC, Monday=0).
/// Epoch day 0 was a Thursday, hence the +3 offset; euclid
/// division keeps pre-epoch stamps correct too. Unknown age
/// lands in its own bucket and stays protected.
pub fn weekday(posted_at_secs: Option<i64>) -> usize {
    match posted_at_secs {
        None => 7,
        Some(secs) => (secs.div_euclid(SECS_PER_DAY) + 3).rem_euclid(7) as usize,
    }
}

/// One UTC weekday's rows split by current fate, protected
/// share named, mirroring the hour-band split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekdayRow {
    pub day: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl WeekdayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC weekday under the live policy.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weekdays {
    pub rows: Vec<WeekdayRow>,
}

impl Weekdays {
    pub fn total(&self) -> usize {
        self.rows.iter().map(WeekdayRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(WeekdayRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Weekday with most cold rows; ties keep earliest day.
    pub fn coldest_day(&self) -> Option<&WeekdayRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&WeekdayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention weekdays: store is empty".to_string();
        }
        let coldest = self
            .coldest_day()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.day, r.cold()))
            .unwrap_or_default();
        format!(
            "retention weekdays: {} messages by UTC weekday, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC weekday and current fate.
/// Pure, fixed Monday-first order, deletes nothing.
pub fn weekdays(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Weekdays {
    let mut out: Vec<WeekdayRow> = WEEKDAYS
        .iter()
        .map(|day| WeekdayRow {
            day,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = weekday(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Weekdays { rows: out }
}

#[cfg(test)]
mod weekday_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC was a Wednesday.
    const WEDNESDAY: i64 = 1_798_588_800;
    const NOW: i64 = WEDNESDAY + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn weekdays_split_by_utc_day_and_fate() {
        assert_eq!(weekday(Some(0)), 3); // epoch Thursday
        assert_eq!(weekday(Some(WEDNESDAY)), 2);
        assert_eq!(weekday(Some(WEDNESDAY - 2 * SECS_PER_DAY)), 0); // Monday
        assert_eq!(weekday(Some(WEDNESDAY + 4 * SECS_PER_DAY)), 6); // Sunday
        assert_eq!(weekday(None), 7);
        let rows = [
            row(1, "you", Some(WEDNESDAY - 2 * SECS_PER_DAY)),
            row(2, "theorem-111", Some(WEDNESDAY)),
            row(3, "ui-57", Some(WEDNESDAY + 3_600)),
            row(4, "api-57", None),
        ];
        let judged = weekdays(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].day, "monday");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[2].purge_candidates, 2);
        assert_eq!(judged.rows[2].cold_permille(), 1000);
        assert_eq!(judged.rows[7].day, "unknown");
        assert_eq!(judged.rows[7].keep, 1);
        assert_eq!(judged.coldest_day().map(|r| r.day), Some("wednesday"));
        assert!(judged.summary_line().contains("4 messages by UTC weekday"));
    }

    #[test]
    fn empty_store_weekdays_are_honest_zeroes() {
        let judged = weekdays(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 8);
        assert!(judged.coldest_day().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC calendar months for the posted-at split, January
/// first, unknown last: which months create cold pressure.
pub const MONTHS: [&str; 13] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december", "unknown",
];

/// Month index for a posted-at timestamp (UTC, January=0).
/// Civil-from-days (Howard Hinnant's algorithm), the exact
/// inverse of days_from_civil below, so no date crate is
/// needed. Unknown age lands in its own bucket and stays
/// protected.
pub fn month(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 12;
    };
    let z = secs.div_euclid(SECS_PER_DAY) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    (month - 1) as usize
}

/// One UTC calendar month's rows split by current fate,
/// protected share named, mirroring the weekday split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthRow {
    pub month: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl MonthRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC calendar month under the live
/// policy. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Months {
    pub rows: Vec<MonthRow>,
}

impl Months {
    pub fn total(&self) -> usize {
        self.rows.iter().map(MonthRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(MonthRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Month with most cold rows; ties keep earliest month.
    pub fn coldest_month(&self) -> Option<&MonthRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&MonthRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention months: store is empty".to_string();
        }
        let coldest = self
            .coldest_month()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.month, r.cold()))
            .unwrap_or_default();
        format!(
            "retention months: {} messages by UTC calendar month, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC calendar month and current
/// fate. Pure, fixed January-first order, deletes nothing.
pub fn months(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Months {
    let mut out: Vec<MonthRow> = MONTHS
        .iter()
        .map(|month| MonthRow {
            month,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = month(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Months { rows: out }
}

#[cfg(test)]
mod month_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2026-01-15 00:00:00 UTC.
    const JANUARY: i64 = 1_768_435_200;
    // 2024-02-29 00:00:00 UTC, leap day.
    const LEAP_FEBRUARY: i64 = 1_709_164_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn months_split_by_utc_month_and_fate() {
        assert_eq!(month(Some(0)), 0); // epoch January 1970
        assert_eq!(month(Some(JANUARY)), 0);
        assert_eq!(month(Some(LEAP_FEBRUARY)), 1);
        assert_eq!(month(Some(DECEMBER)), 11);
        assert_eq!(month(None), 12);
        let rows = [
            row(1, "you", Some(JANUARY)),
            row(2, "theorem-113", Some(DECEMBER)),
            row(3, "ui-58", Some(DECEMBER + 3_600)),
            row(4, "api-58", None),
        ];
        let judged = months(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].month, "january");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[11].purge_candidates, 2);
        assert_eq!(judged.rows[11].cold_permille(), 1000);
        assert_eq!(judged.rows[12].month, "unknown");
        assert_eq!(judged.rows[12].keep, 1);
        assert_eq!(judged.coldest_month().map(|r| r.month), Some("december"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC calendar month"));
    }

    #[test]
    fn empty_store_months_are_honest_zeroes() {
        let judged = months(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 13);
        assert!(judged.coldest_month().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC calendar quarters for the posted-at split, Q1 first,
/// unknown last: which quarters create cold pressure.
pub const QUARTERS: [&str; 5] = ["q1", "q2", "q3", "q4", "unknown"];

/// Quarter index for a posted-at timestamp (UTC, Q1=0),
/// derived from the calendar month above so the two splits
/// can never disagree. Unknown age stays protected.
pub fn quarter(posted_at_secs: Option<i64>) -> usize {
    let m = month(posted_at_secs);
    if m >= 12 { 4 } else { m / 3 }
}

/// One UTC calendar quarter's rows split by current fate,
/// protected share named, mirroring the month split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarterRow {
    pub quarter: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl QuarterRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC calendar quarter under the live
/// policy. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quarters {
    pub rows: Vec<QuarterRow>,
}

impl Quarters {
    pub fn total(&self) -> usize {
        self.rows.iter().map(QuarterRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(QuarterRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Quarter with most cold rows; ties keep earliest.
    pub fn coldest_quarter(&self) -> Option<&QuarterRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&QuarterRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention quarters: store is empty".to_string();
        }
        let coldest = self
            .coldest_quarter()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.quarter, r.cold()))
            .unwrap_or_default();
        format!(
            "retention quarters: {} messages by UTC calendar quarter, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC calendar quarter and current
/// fate. Pure, fixed Q1-first order, deletes nothing.
pub fn quarters(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Quarters {
    let mut out: Vec<QuarterRow> = QUARTERS
        .iter()
        .map(|quarter| QuarterRow {
            quarter,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = quarter(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Quarters { rows: out }
}

#[cfg(test)]
mod quarter_tests {
    use super::*;

    // 2026-03-31 / 2026-04-01 00:00:00 UTC, Q1/Q2 boundary.
    const MAR_31: i64 = 1_774_915_200;
    const APR_01: i64 = 1_775_001_600;
    // 2026-06-30 / 2026-07-01, Q2/Q3 boundary.
    const JUN_30: i64 = 1_782_777_600;
    const JUL_01: i64 = 1_782_864_000;
    // 2026-09-30 / 2026-10-01, Q3/Q4 boundary.
    const SEP_30: i64 = 1_790_726_400;
    const OCT_01: i64 = 1_790_812_800;
    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn quarters_split_by_utc_quarter_and_fate() {
        assert_eq!(quarter(Some(MAR_31)), 0);
        assert_eq!(quarter(Some(APR_01)), 1);
        assert_eq!(quarter(Some(JUN_30)), 1);
        assert_eq!(quarter(Some(JUL_01)), 2);
        assert_eq!(quarter(Some(SEP_30)), 2);
        assert_eq!(quarter(Some(OCT_01)), 3);
        assert_eq!(quarter(Some(DECEMBER)), 3);
        assert_eq!(quarter(None), 4);
        let rows = [
            row(1, "you", Some(MAR_31)),
            row(2, "theorem-115", Some(DECEMBER)),
            row(3, "ui-59", Some(OCT_01)),
            row(4, "api-59", None),
        ];
        let judged = quarters(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].quarter, "q1");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[3].purge_candidates, 2);
        assert_eq!(judged.rows[3].cold_permille(), 1000);
        assert_eq!(judged.rows[4].quarter, "unknown");
        assert_eq!(judged.rows[4].keep, 1);
        assert_eq!(judged.coldest_quarter().map(|r| r.quarter), Some("q4"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC calendar quarter"));
    }

    #[test]
    fn empty_store_quarters_are_honest_zeroes() {
        let judged = quarters(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 5);
        assert!(judged.coldest_quarter().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC calendar year for a posted-at timestamp, derived
/// with the same civil-from-days arithmetic as month()
/// above so the year/month/quarter splits can never
/// disagree. Unknown age is None and stays protected.
pub fn year(posted_at_secs: Option<i64>) -> Option<i64> {
    let secs = posted_at_secs?;
    let z = secs.div_euclid(SECS_PER_DAY) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = year_of_era + era * 400;
    Some(if month <= 2 { year + 1 } else { year })
}

/// One UTC calendar year's rows split by current fate,
/// protected share named, mirroring the quarter split.
/// The label is the year ("2026") or "unknown".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearRow {
    pub year: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl YearRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC calendar year under the live
/// policy. Years present in the store, ascending, unknown
/// always last. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Years {
    pub rows: Vec<YearRow>,
}

impl Years {
    pub fn total(&self) -> usize {
        self.rows.iter().map(YearRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(YearRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Year with most cold rows; ties keep earliest year.
    pub fn coldest_year(&self) -> Option<&YearRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&YearRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention years: store is empty".to_string();
        }
        let coldest = self
            .coldest_year()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.year, r.cold()))
            .unwrap_or_default();
        format!(
            "retention years: {} messages by UTC calendar year, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC calendar year and current
/// fate. Pure, ascending years with unknown last, deletes
/// nothing.
pub fn years(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Years {
    let mut out: Vec<YearRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let label = match year(row.posted_at_secs) {
            Some(y) => y.to_string(),
            None => "unknown".to_string(),
        };
        let index = match out.iter().position(|r| r.year == label) {
            Some(i) => i,
            None => {
                out.push(YearRow {
                    year: label,
                    keep: 0,
                    archive: 0,
                    purge_candidates: 0,
                    protected: 0,
                });
                out.len() - 1
            }
        };
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    if !out.iter().any(|r| r.year == "unknown") {
        out.push(YearRow {
            year: "unknown".to_string(),
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        });
    }
    out.sort_by(|a, b| match (a.year.as_str(), b.year.as_str()) {
        ("unknown", "unknown") => std::cmp::Ordering::Equal,
        ("unknown", _) => std::cmp::Ordering::Greater,
        (_, "unknown") => std::cmp::Ordering::Less,
        _ => a
            .year
            .parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.year.parse::<i64>().unwrap_or(0)),
    });
    Years { rows: out }
}

#[cfg(test)]
mod year_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2024-02-29 00:00:00 UTC, leap day.
    const LEAP_DAY: i64 = 1_709_164_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn years_split_by_utc_year_and_fate() {
        assert_eq!(year(Some(0)), Some(1970));
        assert_eq!(year(Some(-SECS_PER_DAY)), Some(1969));
        assert_eq!(year(Some(LEAP_DAY)), Some(2024));
        assert_eq!(year(Some(DECEMBER + SECS_PER_DAY)), Some(2026));
        assert_eq!(year(Some(DECEMBER + 2 * SECS_PER_DAY)), Some(2027));
        assert_eq!(year(None), None);
        let rows = [
            row(1, "you", Some(LEAP_DAY)),
            row(2, "theorem-117", Some(DECEMBER)),
            row(3, "ui-60", Some(DECEMBER + 3_600)),
            row(4, "api-60", None),
        ];
        let judged = years(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows[0].year, "2024");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].year, "2026");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[2].year, "unknown");
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(
            judged.coldest_year().map(|r| r.year.as_str()),
            Some("2026")
        );
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC calendar year"));
    }

    #[test]
    fn empty_store_years_are_honest_zeroes() {
        let judged = years(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 1);
        assert_eq!(judged.rows[0].year, "unknown");
        assert!(judged.coldest_year().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// One UTC decade's rows split by current fate, protected
/// share named, mirroring the year split. The label is the
/// decade ("2020s") or "unknown".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecadeRow {
    pub decade: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl DecadeRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC decade under the live policy.
/// Decades present in the store, ascending, unknown always
/// last and never bucketed into an epoch decade. Counts
/// only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decades {
    pub rows: Vec<DecadeRow>,
}

impl Decades {
    pub fn total(&self) -> usize {
        self.rows.iter().map(DecadeRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(DecadeRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Decade with most cold rows; ties keep earliest decade.
    pub fn coldest_decade(&self) -> Option<&DecadeRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&DecadeRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention decades: store is empty".to_string();
        }
        let coldest = self
            .coldest_decade()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.decade, r.cold()))
            .unwrap_or_default();
        format!(
            "retention decades: {} messages by UTC decade, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC decade and current fate,
/// deriving the decade from the same year split so the two
/// can never disagree. Pure, ascending decades with unknown
/// last, deletes nothing.
pub fn decades(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Decades {
    let mut out: Vec<DecadeRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let label = match year(row.posted_at_secs) {
            Some(y) => format!("{}s", y.div_euclid(10) * 10),
            None => "unknown".to_string(),
        };
        let index = match out.iter().position(|r| r.decade == label) {
            Some(i) => i,
            None => {
                out.push(DecadeRow {
                    decade: label,
                    keep: 0,
                    archive: 0,
                    purge_candidates: 0,
                    protected: 0,
                });
                out.len() - 1
            }
        };
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    if !out.iter().any(|r| r.decade == "unknown") {
        out.push(DecadeRow {
            decade: "unknown".to_string(),
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        });
    }
    out.sort_by(|a, b| match (a.decade.as_str(), b.decade.as_str()) {
        ("unknown", "unknown") => std::cmp::Ordering::Equal,
        ("unknown", _) => std::cmp::Ordering::Greater,
        (_, "unknown") => std::cmp::Ordering::Less,
        _ => a
            .decade
            .trim_end_matches('s')
            .parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.decade.trim_end_matches('s').parse::<i64>().unwrap_or(0)),
    });
    Decades { rows: out }
}

#[cfg(test)]
mod decade_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2030-01-01 00:00:00 UTC, first instant of the 2030s.
    const DECADE_START: i64 = 1_893_456_000;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn decades_split_by_utc_decade_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-119", Some(DECEMBER)),
            row(3, "ui-61", Some(DECADE_START - SECS_PER_DAY)),
            row(4, "api-61", Some(DECADE_START)),
            row(5, "db-61", None),
        ];
        let judged = decades(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows[0].decade, "1970s");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].decade, "2020s");
        assert_eq!(judged.rows[1].total(), 2);
        assert_eq!(judged.rows[1].purge_candidates, 1);
        assert_eq!(judged.rows[1].keep, 1);
        assert_eq!(judged.rows[1].cold_permille(), 500);
        assert_eq!(judged.cold(), 1);
        assert_eq!(judged.rows[2].decade, "2030s");
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(judged.rows[3].decade, "unknown");
        assert_eq!(judged.rows[3].keep, 1);
        assert_eq!(
            judged.coldest_decade().map(|r| r.decade.as_str()),
            Some("2020s")
        );
        assert!(judged
            .summary_line()
            .contains("5 messages by UTC decade"));
    }

    #[test]
    fn empty_store_decades_are_honest_zeroes() {
        let judged = decades(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 1);
        assert_eq!(judged.rows[0].decade, "unknown");
        assert!(judged.coldest_decade().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC calendar halves for the posted-at split, H1
/// (January-June) first, H2 (July-December), unknown last:
/// which half-years create cold pressure.
pub const HALVES: [&str; 3] = ["h1", "h2", "unknown"];

/// Half index for a posted-at timestamp (UTC), derived from
/// the same month split so the two can never disagree.
/// Unknown age lands in its own bucket and stays protected.
pub fn half(posted_at_secs: Option<i64>) -> usize {
    match month(posted_at_secs) {
        0..=5 => 0,
        6..=11 => 1,
        _ => 2,
    }
}

/// One UTC calendar half's rows split by current fate,
/// protected share named, mirroring the quarter split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalfRow {
    pub half: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HalfRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC calendar half under the live
/// policy. H1 + H2 + unknown always sums to the live rows.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Halves {
    pub rows: Vec<HalfRow>,
}

impl Halves {
    pub fn total(&self) -> usize {
        self.rows.iter().map(HalfRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(HalfRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Half with most cold rows; ties keep H1 first.
    pub fn coldest_half(&self) -> Option<&HalfRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HalfRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention halves: store is empty".to_string();
        }
        let coldest = self
            .coldest_half()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.half, r.cold()))
            .unwrap_or_default();
        format!(
            "retention halves: {} messages by UTC calendar half, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC calendar half and current
/// fate. Pure, fixed H1-first order, deletes nothing.
pub fn halves(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Halves {
    let mut out: Vec<HalfRow> = HALVES
        .iter()
        .map(|half| HalfRow {
            half,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = half(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Halves { rows: out }
}

#[cfg(test)]
mod half_tests {
    use super::*;

    // 2026-06-30 00:00:00 UTC, last day of H1.
    const JUNE_END: i64 = 1_782_777_600;
    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn halves_split_by_utc_half_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-121", Some(JUNE_END)),
            row(3, "ui-62", Some(JUNE_END + SECS_PER_DAY)),
            row(4, "api-62", Some(DECEMBER)),
            row(5, "db-62", None),
        ];
        let judged = halves(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows[0].half, "h1");
        assert_eq!(judged.rows[0].total(), 2);
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].half, "h2");
        assert_eq!(judged.rows[1].total(), 2);
        assert_eq!(judged.rows[0].purge_candidates, 1);
        assert_eq!(judged.rows[0].cold_permille(), 500);
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.cold(), 3);
        assert_eq!(judged.rows[2].half, "unknown");
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(judged.coldest_half().map(|r| r.half), Some("h2"));
        assert!(judged
            .summary_line()
            .contains("5 messages by UTC calendar half"));
    }

    #[test]
    fn empty_store_halves_are_honest_zeroes() {
        let judged = halves(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 3);
        assert_eq!(judged.rows[2].half, "unknown");
        assert!(judged.coldest_half().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC meteorological seasons for the posted-at split,
/// winter (December-February) first, then spring
/// (March-May), summer (June-August), autumn
/// (September-November), unknown last: which seasons
/// create cold pressure.
pub const SEASONS: [&str; 5] = ["winter", "spring", "summer", "autumn", "unknown"];

/// Season index for a posted-at timestamp (UTC), derived
/// from the same month split so the two can never
/// disagree. Unknown age lands in its own bucket and
/// stays protected.
pub fn season(posted_at_secs: Option<i64>) -> usize {
    match month(posted_at_secs) {
        11 | 0 | 1 => 0,
        2..=4 => 1,
        5..=7 => 2,
        8..=10 => 3,
        _ => 4,
    }
}

/// One UTC meteorological season's rows split by current
/// fate, protected share named, mirroring the half split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonRow {
    pub season: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl SeasonRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC meteorological season under the
/// live policy. Winter + spring + summer + autumn +
/// unknown always sums to the live rows. Counts only,
/// deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seasons {
    pub rows: Vec<SeasonRow>,
}

impl Seasons {
    pub fn total(&self) -> usize {
        self.rows.iter().map(SeasonRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(SeasonRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Season with most cold rows; ties keep winter first.
    pub fn coldest_season(&self) -> Option<&SeasonRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&SeasonRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention seasons: store is empty".to_string();
        }
        let coldest = self
            .coldest_season()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.season, r.cold()))
            .unwrap_or_default();
        format!(
            "retention seasons: {} messages by UTC meteorological season, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC meteorological season and
/// current fate. Pure, fixed winter-first order, deletes
/// nothing.
pub fn seasons(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Seasons {
    let mut out: Vec<SeasonRow> = SEASONS
        .iter()
        .map(|season| SeasonRow {
            season,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = season(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Seasons { rows: out }
}

#[cfg(test)]
mod season_tests {
    use super::*;

    // 2026-03-15 00:00:00 UTC, spring.
    const MARCH: i64 = 1_773_532_800;
    // 2026-06-30 00:00:00 UTC, summer.
    const JUNE_END: i64 = 1_782_777_600;
    // 2026-09-15 00:00:00 UTC, autumn.
    const SEPTEMBER: i64 = 1_789_430_400;
    // 2026-12-30 00:00:00 UTC, winter.
    const DECEMBER: i64 = 1_798_588_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn seasons_split_by_utc_season_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-121", Some(MARCH)),
            row(3, "ui-62", Some(JUNE_END)),
            row(4, "api-62", Some(JUNE_END + SECS_PER_DAY)),
            row(5, "db-62", Some(SEPTEMBER)),
            row(6, "arch-63", Some(DECEMBER)),
            row(7, "data-58", None),
        ];
        let judged = seasons(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 7);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows[0].season, "winter");
        assert_eq!(judged.rows[0].total(), 2);
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[0].cold_permille(), 500);
        assert_eq!(judged.rows[1].season, "spring");
        assert_eq!(judged.rows[1].total(), 1);
        assert_eq!(judged.rows[2].season, "summer");
        assert_eq!(judged.rows[2].total(), 2);
        assert_eq!(judged.rows[2].purge_candidates, 2);
        assert_eq!(judged.rows[2].cold_permille(), 1000);
        assert_eq!(judged.rows[3].season, "autumn");
        assert_eq!(judged.rows[3].total(), 1);
        assert_eq!(judged.cold(), 5);
        assert_eq!(judged.rows[4].season, "unknown");
        assert_eq!(judged.rows[4].keep, 1);
        assert_eq!(judged.coldest_season().map(|r| r.season), Some("summer"));
        assert!(judged
            .summary_line()
            .contains("7 messages by UTC meteorological season"));
    }

    #[test]
    fn empty_store_seasons_are_honest_zeroes() {
        let judged = seasons(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 5);
        assert_eq!(judged.rows[4].season, "unknown");
        assert!(judged.coldest_season().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// One UTC century's rows split by current fate, protected
/// share named, mirroring the decade split. The label is
/// the century ("2000s") or "unknown".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CenturyRow {
    pub century: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl CenturyRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC century under the live policy.
/// Centuries present in the store, ascending, unknown
/// always last and never bucketed into an epoch century.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Centuries {
    pub rows: Vec<CenturyRow>,
}

impl Centuries {
    pub fn total(&self) -> usize {
        self.rows.iter().map(CenturyRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(CenturyRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Century with most cold rows; ties keep earliest.
    pub fn coldest_century(&self) -> Option<&CenturyRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&CenturyRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention centuries: store is empty".to_string();
        }
        let coldest = self
            .coldest_century()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.century, r.cold()))
            .unwrap_or_default();
        format!(
            "retention centuries: {} messages by UTC century, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC century and current fate,
/// deriving the century from the same year split so the
/// two can never disagree. Pure, ascending centuries with
/// unknown last, deletes nothing.
pub fn centuries(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Centuries {
    let mut out: Vec<CenturyRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let label = match year(row.posted_at_secs) {
            Some(y) => format!("{}s", y.div_euclid(100) * 100),
            None => "unknown".to_string(),
        };
        let index = match out.iter().position(|r| r.century == label) {
            Some(i) => i,
            None => {
                out.push(CenturyRow {
                    century: label,
                    keep: 0,
                    archive: 0,
                    purge_candidates: 0,
                    protected: 0,
                });
                out.len() - 1
            }
        };
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    if !out.iter().any(|r| r.century == "unknown") {
        out.push(CenturyRow {
            century: "unknown".to_string(),
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        });
    }
    out.sort_by(|a, b| match (a.century.as_str(), b.century.as_str()) {
        ("unknown", "unknown") => std::cmp::Ordering::Equal,
        ("unknown", _) => std::cmp::Ordering::Greater,
        (_, "unknown") => std::cmp::Ordering::Less,
        _ => a
            .century
            .trim_end_matches('s')
            .parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.century.trim_end_matches('s').parse::<i64>().unwrap_or(0)),
    });
    Centuries { rows: out }
}

#[cfg(test)]
mod century_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2100-01-01 00:00:00 UTC, first instant of the 2100s.
    const CENTURY_START: i64 = 4_102_444_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn centuries_split_by_utc_century_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-125", Some(DECEMBER)),
            row(3, "ui-64", Some(CENTURY_START - SECS_PER_DAY)),
            row(4, "api-64", Some(CENTURY_START)),
            row(5, "db-64", None),
        ];
        let judged = centuries(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows[0].century, "1900s");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].century, "2000s");
        assert_eq!(judged.rows[1].total(), 2);
        assert_eq!(judged.rows[2].century, "2100s");
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(judged.rows[3].century, "unknown");
        assert_eq!(judged.rows[3].keep, 1);
        assert!(judged
            .summary_line()
            .contains("5 messages by UTC century"));
    }

    #[test]
    fn empty_store_centuries_are_honest_zeroes() {
        let judged = centuries(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 1);
        assert_eq!(judged.rows[0].century, "unknown");
        assert!(judged.coldest_century().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// One UTC millennium's rows split by current fate, protected
/// share named, mirroring the decade split. The label is
/// the millennium ("2000s") or "unknown".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MillenniumRow {
    pub millennium: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl MillenniumRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC millennium under the live policy.
/// Millennia present in the store, ascending, unknown
/// always last and never bucketed into an epoch millennium.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Millennia {
    pub rows: Vec<MillenniumRow>,
}

impl Millennia {
    pub fn total(&self) -> usize {
        self.rows.iter().map(MillenniumRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(MillenniumRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Millennium with most cold rows; ties keep earliest.
    pub fn coldest_millennium(&self) -> Option<&MillenniumRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&MillenniumRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention millennia: store is empty".to_string();
        }
        let coldest = self
            .coldest_millennium()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.millennium, r.cold()))
            .unwrap_or_default();
        format!(
            "retention millennia: {} messages by UTC millennium, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC millennium and current fate,
/// deriving the millennium from the same year split so the
/// two can never disagree. Pure, ascending millennia with
/// unknown last, deletes nothing.
pub fn millennia(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Millennia {
    let mut out: Vec<MillenniumRow> = Vec::new();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let label = match year(row.posted_at_secs) {
            Some(y) => format!("{}s", y.div_euclid(1000) * 1000),
            None => "unknown".to_string(),
        };
        let index = match out.iter().position(|r| r.millennium == label) {
            Some(i) => i,
            None => {
                out.push(MillenniumRow {
                    millennium: label,
                    keep: 0,
                    archive: 0,
                    purge_candidates: 0,
                    protected: 0,
                });
                out.len() - 1
            }
        };
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    if !out.iter().any(|r| r.millennium == "unknown") {
        out.push(MillenniumRow {
            millennium: "unknown".to_string(),
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        });
    }
    out.sort_by(|a, b| match (a.millennium.as_str(), b.millennium.as_str()) {
        ("unknown", "unknown") => std::cmp::Ordering::Equal,
        ("unknown", _) => std::cmp::Ordering::Greater,
        (_, "unknown") => std::cmp::Ordering::Less,
        _ => a
            .millennium
            .trim_end_matches('s')
            .parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.millennium.trim_end_matches('s').parse::<i64>().unwrap_or(0)),
    });
    Millennia { rows: out }
}

#[cfg(test)]
mod millennium_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 3000-01-01 00:00:00 UTC, first instant of the 3000s.
    const MILLENNIUM_START: i64 = 32_503_680_000;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn millennia_split_by_utc_millennium_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-127", Some(DECEMBER)),
            row(3, "ui-65", Some(MILLENNIUM_START - SECS_PER_DAY)),
            row(4, "api-65", Some(MILLENNIUM_START)),
            row(5, "db-65", None),
        ];
        let judged = millennia(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows[0].millennium, "1000s");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].millennium, "2000s");
        assert_eq!(judged.rows[1].total(), 2);
        assert_eq!(judged.rows[2].millennium, "3000s");
        assert_eq!(judged.rows[2].keep, 1);
        assert_eq!(judged.rows[3].millennium, "unknown");
        assert_eq!(judged.rows[3].keep, 1);
        assert!(judged
            .summary_line()
            .contains("5 messages by UTC millennium"));
    }

    #[test]
    fn empty_store_millennia_are_honest_zeroes() {
        let judged = millennia(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 1);
        assert_eq!(judged.rows[0].millennium, "unknown");
        assert!(judged.coldest_millennium().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC eras for the posted-at split, oldest first, unknown
/// last: which broad era creates cold pressure. Boundaries
/// are calendar years, so the era split can never disagree
/// with the year split it derives from.
pub const ERAS: [&str; 8] = [
    "ancient",
    "medieval",
    "early-modern",
    "industrial",
    "modern",
    "digital",
    "future",
    "unknown",
];

/// Era index for a posted-at timestamp (UTC). Ancient is
/// before year 1000, medieval 1000-1499, early-modern
/// 1500-1799, industrial 1800-1949, modern 1950-1999,
/// digital 2000-2029, future from 2030. Unknown age lands
/// in its own bucket and stays protected.
pub fn era(posted_at_secs: Option<i64>) -> usize {
    match year(posted_at_secs) {
        None => 7,
        Some(y) if y < 1000 => 0,
        Some(y) if y < 1500 => 1,
        Some(y) if y < 1800 => 2,
        Some(y) if y < 1950 => 3,
        Some(y) if y < 2000 => 4,
        Some(y) if y < 2030 => 5,
        Some(_) => 6,
    }
}

/// One UTC era's rows split by current fate, protected
/// share named, mirroring the millennium split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EraRow {
    pub era: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl EraRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC era under the live policy.
/// Fixed era order, unknown always last and never bucketed
/// into an epoch era. Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Eras {
    pub rows: Vec<EraRow>,
}

impl Eras {
    pub fn total(&self) -> usize {
        self.rows.iter().map(EraRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(EraRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Era with most cold rows; ties keep the oldest era.
    pub fn coldest_era(&self) -> Option<&EraRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&EraRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention eras: store is empty".to_string();
        }
        let coldest = self
            .coldest_era()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.era, r.cold()))
            .unwrap_or_default();
        format!(
            "retention eras: {} messages by UTC era, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC era and current fate,
/// deriving the era from the same year split so the two
/// can never disagree. Pure, fixed era order with unknown
/// last, deletes nothing.
pub fn eras(rows: &[LiveRow], policy: Policy, now_secs: i64) -> Eras {
    let mut out: Vec<EraRow> = ERAS
        .iter()
        .map(|era| EraRow {
            era,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = era(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    Eras { rows: out }
}

#[cfg(test)]
mod era_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2030-01-01 00:00:00 UTC, first instant of the future era.
    const FUTURE_START: i64 = 1_893_456_000;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn eras_split_by_utc_era_and_fate() {
        let rows = [
            row(1, "you", Some(0)),
            row(2, "theorem-134", Some(DECEMBER)),
            row(3, "ui-70", Some(FUTURE_START - SECS_PER_DAY)),
            row(4, "db-70", Some(FUTURE_START)),
            row(5, "design-75", None),
        ];
        let judged = eras(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 5);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.rows.len(), 8);
        assert_eq!(judged.rows[4].era, "modern");
        assert_eq!(judged.rows[4].protected, 1);
        assert_eq!(judged.rows[5].era, "digital");
        assert_eq!(judged.rows[5].total(), 2);
        assert_eq!(judged.rows[6].era, "future");
        assert_eq!(judged.rows[6].keep, 1);
        assert_eq!(judged.rows[7].era, "unknown");
        assert_eq!(judged.rows[7].keep, 1);
        assert!(judged.summary_line().contains("5 messages by UTC era"));
    }

    #[test]
    fn empty_store_eras_are_honest_zeroes() {
        let judged = eras(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 8);
        assert_eq!(judged.rows[7].era, "unknown");
        assert!(judged.coldest_era().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC days of month for the posted-at split, 01 first,
/// unknown last: which month-days create cold pressure.
pub const DAYS_OF_MONTH: [&str; 32] = [
    "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30",
    "31", "unknown",
];

/// Day-of-month index for a posted-at timestamp (UTC,
/// day 01 = 0). Civil-from-days (Howard Hinnant's
/// algorithm), the same derivation month() uses, so the
/// two splits can never disagree. Unknown age lands in
/// its own bucket and stays protected.
pub fn day_of_month(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 31;
    };
    let z = secs.div_euclid(SECS_PER_DAY) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    (day - 1) as usize
}

/// One UTC day-of-month's rows split by current fate,
/// protected share named, mirroring the era split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayOfMonthRow {
    pub day: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl DayOfMonthRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC day of month under the live
/// policy. Fixed 01-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaysOfMonth {
    pub rows: Vec<DayOfMonthRow>,
}

impl DaysOfMonth {
    pub fn total(&self) -> usize {
        self.rows.iter().map(DayOfMonthRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(DayOfMonthRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Day with most cold rows; ties keep the earliest day.
    pub fn coldest_day(&self) -> Option<&DayOfMonthRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&DayOfMonthRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention days-of-month: store is empty".to_string();
        }
        let coldest = self
            .coldest_day()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.day, r.cold()))
            .unwrap_or_default();
        format!(
            "retention days-of-month: {} messages by UTC day of month, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC day of month and current
/// fate. Pure, fixed 01-first order with unknown last,
/// deletes nothing.
pub fn days_of_month(rows: &[LiveRow], policy: Policy, now_secs: i64) -> DaysOfMonth {
    let mut out: Vec<DayOfMonthRow> = DAYS_OF_MONTH
        .iter()
        .map(|day| DayOfMonthRow {
            day,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = day_of_month(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    DaysOfMonth { rows: out }
}

#[cfg(test)]
mod day_of_month_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    // 2026-01-15 00:00:00 UTC.
    const JANUARY: i64 = 1_768_435_200;
    // 2024-02-29 00:00:00 UTC, leap day.
    const LEAP_FEBRUARY: i64 = 1_709_164_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn days_of_month_split_by_utc_day_and_fate() {
        assert_eq!(day_of_month(Some(0)), 0); // epoch 1970-01-01
        assert_eq!(day_of_month(Some(JANUARY)), 14);
        assert_eq!(day_of_month(Some(LEAP_FEBRUARY)), 28);
        assert_eq!(day_of_month(Some(DECEMBER)), 29);
        assert_eq!(day_of_month(None), 31);
        let rows = [
            row(1, "you", Some(JANUARY)),
            row(2, "theorem-135", Some(DECEMBER)),
            row(3, "ui-71", Some(DECEMBER + 3_600)),
            row(4, "db-71", None),
        ];
        let judged = days_of_month(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 32);
        assert_eq!(judged.rows[14].day, "15");
        assert_eq!(judged.rows[14].protected, 1);
        assert_eq!(judged.rows[29].day, "30");
        assert_eq!(judged.rows[29].purge_candidates, 2);
        assert_eq!(judged.rows[29].cold_permille(), 1000);
        assert_eq!(judged.rows[31].day, "unknown");
        assert_eq!(judged.rows[31].keep, 1);
        assert_eq!(judged.coldest_day().map(|r| r.day), Some("30"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC day of month"));
    }

    #[test]
    fn empty_store_days_of_month_are_honest_zeroes() {
        let judged = days_of_month(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 32);
        assert_eq!(judged.rows[31].day, "unknown");
        assert!(judged.coldest_day().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC minutes of hour for the posted-at split, 00 first,
/// unknown last: which minutes create cold pressure.
pub const MINUTES_OF_HOUR: [&str; 61] = [
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14",
    "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
    "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44",
    "45", "46", "47", "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59",
    "unknown",
];

/// Minute-of-hour index for a posted-at timestamp (UTC,
/// minute 00 = 0). Unknown age lands in its own bucket
/// and stays protected.
pub fn minute_of_hour(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 60;
    };
    secs.div_euclid(60).rem_euclid(60) as usize
}

/// One UTC minute-of-hour's rows split by current fate,
/// protected share named, mirroring the day-of-month split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinuteOfHourRow {
    pub minute: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl MinuteOfHourRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC minute of hour under the live
/// policy. Fixed 00-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinutesOfHour {
    pub rows: Vec<MinuteOfHourRow>,
}

impl MinutesOfHour {
    pub fn total(&self) -> usize {
        self.rows.iter().map(MinuteOfHourRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(MinuteOfHourRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Minute with most cold rows; ties keep the earliest.
    pub fn coldest_minute(&self) -> Option<&MinuteOfHourRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&MinuteOfHourRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention minutes-of-hour: store is empty".to_string();
        }
        let coldest = self
            .coldest_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention minutes-of-hour: {} messages by UTC minute of hour, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC minute of hour and current
/// fate. Pure, fixed 00-first order with unknown last,
/// deletes nothing.
pub fn minutes_of_hour(rows: &[LiveRow], policy: Policy, now_secs: i64) -> MinutesOfHour {
    let mut out: Vec<MinuteOfHourRow> = MINUTES_OF_HOUR
        .iter()
        .map(|minute| MinuteOfHourRow {
            minute,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = minute_of_hour(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    MinutesOfHour { rows: out }
}

#[cfg(test)]
mod minute_of_hour_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn minutes_of_hour_split_by_utc_minute_and_fate() {
        assert_eq!(minute_of_hour(Some(0)), 0);
        assert_eq!(minute_of_hour(Some(DECEMBER + 15 * 60)), 15);
        assert_eq!(minute_of_hour(Some(DECEMBER + 59 * 60 + 59)), 59);
        assert_eq!(minute_of_hour(None), 60);
        let rows = [
            row(1, "you", Some(DECEMBER + 15 * 60)),
            row(2, "theorem-136", Some(DECEMBER + 30 * 60)),
            row(3, "ui-72", Some(DECEMBER + 30 * 60 + 30)),
            row(4, "db-72", None),
        ];
        let judged = minutes_of_hour(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 61);
        assert_eq!(judged.rows[15].minute, "15");
        assert_eq!(judged.rows[15].protected, 1);
        assert_eq!(judged.rows[30].minute, "30");
        assert_eq!(judged.rows[30].purge_candidates, 2);
        assert_eq!(judged.rows[30].cold_permille(), 1000);
        assert_eq!(judged.rows[60].minute, "unknown");
        assert_eq!(judged.rows[60].keep, 1);
        assert_eq!(judged.coldest_minute().map(|r| r.minute), Some("30"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC minute of hour"));
    }

    #[test]
    fn empty_store_minutes_of_hour_are_honest_zeroes() {
        let judged = minutes_of_hour(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 61);
        assert_eq!(judged.rows[60].minute, "unknown");
        assert!(judged.coldest_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC seconds of minute for the posted-at split, 00 first,
/// unknown last: which seconds create cold pressure.
pub const SECONDS_OF_MINUTE: [&str; 61] = [
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14",
    "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
    "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44",
    "45", "46", "47", "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59",
    "unknown",
];

/// Second-of-hour index for a posted-at timestamp (UTC,
/// second 00 = 0). Unknown age lands in its own bucket
/// and stays protected.
pub fn second_of_minute(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 60;
    };
    secs.rem_euclid(60) as usize
}

/// One UTC second-of-minute's rows split by current fate,
/// protected share named, mirroring the day-of-month split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondOfMinuteRow {
    pub second: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl SecondOfMinuteRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC second of minute under the live
/// policy. Fixed 00-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondsOfMinute {
    pub rows: Vec<SecondOfMinuteRow>,
}

impl SecondsOfMinute {
    pub fn total(&self) -> usize {
        self.rows.iter().map(SecondOfMinuteRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(SecondOfMinuteRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Second with most cold rows; ties keep the earliest.
    pub fn coldest_second(&self) -> Option<&SecondOfMinuteRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&SecondOfMinuteRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention seconds-of-minute: store is empty".to_string();
        }
        let coldest = self
            .coldest_second()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.second, r.cold()))
            .unwrap_or_default();
        format!(
            "retention seconds-of-minute: {} messages by UTC second of minute, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC second of minute and current
/// fate. Pure, fixed 00-first order with unknown last,
/// deletes nothing.
pub fn seconds_of_minute(rows: &[LiveRow], policy: Policy, now_secs: i64) -> SecondsOfMinute {
    let mut out: Vec<SecondOfMinuteRow> = SECONDS_OF_MINUTE
        .iter()
        .map(|second| SecondOfMinuteRow {
            second,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = second_of_minute(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    SecondsOfMinute { rows: out }
}

#[cfg(test)]
mod second_of_minute_tests {
    use super::*;

    // 2026-12-30 00:00:00 UTC.
    const DECEMBER: i64 = 1_798_588_800;
    const NOW: i64 = DECEMBER + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn seconds_of_minute_split_by_utc_second_and_fate() {
        assert_eq!(second_of_minute(Some(0)), 0);
        assert_eq!(second_of_minute(Some(DECEMBER + 15)), 15);
        assert_eq!(second_of_minute(Some(DECEMBER + 59 * 60 + 59)), 59);
        assert_eq!(second_of_minute(None), 60);
        let rows = [
            row(1, "you", Some(DECEMBER + 15)),
            row(2, "theorem-137", Some(DECEMBER + 30)),
            row(3, "ui-73", Some(DECEMBER + 60 + 30)),
            row(4, "db-73", None),
        ];
        let judged = seconds_of_minute(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 61);
        assert_eq!(judged.rows[15].second, "15");
        assert_eq!(judged.rows[15].protected, 1);
        assert_eq!(judged.rows[30].second, "30");
        assert_eq!(judged.rows[30].purge_candidates, 2);
        assert_eq!(judged.rows[30].cold_permille(), 1000);
        assert_eq!(judged.rows[60].second, "unknown");
        assert_eq!(judged.rows[60].keep, 1);
        assert_eq!(judged.coldest_second().map(|r| r.second), Some("30"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC second of minute"));
    }

    #[test]
    fn empty_store_seconds_of_minute_are_honest_zeroes() {
        let judged = seconds_of_minute(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 61);
        assert_eq!(judged.rows[60].second, "unknown");
        assert!(judged.coldest_second().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC weeks of month for the posted-at split, 01 first
/// (days 01-07), 05 last (days 29-31), unknown after:
/// which month-weeks create cold pressure.
pub const WEEKS_OF_MONTH: [&str; 6] = ["01", "02", "03", "04", "05", "unknown"];

/// Week-of-month index for a posted-at timestamp (UTC),
/// derived from day_of_month() so the two splits can
/// never disagree. Unknown age lands in its own bucket
/// and stays protected.
pub fn week_of_month(posted_at_secs: Option<i64>) -> usize {
    if posted_at_secs.is_none() {
        return 5;
    }
    day_of_month(posted_at_secs) / 7
}

/// One UTC week-of-month's rows split by current fate,
/// protected share named, mirroring the day-of-month split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekOfMonthRow {
    pub week: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl WeekOfMonthRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC week of month under the live
/// policy. Fixed 01-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeeksOfMonth {
    pub rows: Vec<WeekOfMonthRow>,
}

impl WeeksOfMonth {
    pub fn total(&self) -> usize {
        self.rows.iter().map(WeekOfMonthRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(WeekOfMonthRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Week with most cold rows; ties keep the earliest.
    pub fn coldest_week(&self) -> Option<&WeekOfMonthRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&WeekOfMonthRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention weeks-of-month: store is empty".to_string();
        }
        let coldest = self
            .coldest_week()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.week, r.cold()))
            .unwrap_or_default();
        format!(
            "retention weeks-of-month: {} messages by UTC week of month, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC week of month and current
/// fate. Pure, fixed 01-first order with unknown last,
/// deletes nothing.
pub fn weeks_of_month(rows: &[LiveRow], policy: Policy, now_secs: i64) -> WeeksOfMonth {
    let mut out: Vec<WeekOfMonthRow> = WEEKS_OF_MONTH
        .iter()
        .map(|week| WeekOfMonthRow {
            week,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = week_of_month(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    WeeksOfMonth { rows: out }
}

#[cfg(test)]
mod week_of_month_tests {
    use super::*;

    // 2026-12-01 00:00:00 UTC.
    const DECEMBER_FIRST: i64 = 1_796_083_200;
    const NOW: i64 = DECEMBER_FIRST + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "agi-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn weeks_of_month_split_by_utc_week_and_fate() {
        assert_eq!(week_of_month(Some(DECEMBER_FIRST)), 0);
        assert_eq!(week_of_month(Some(DECEMBER_FIRST + 6 * SECS_PER_DAY)), 0);
        assert_eq!(week_of_month(Some(DECEMBER_FIRST + 7 * SECS_PER_DAY)), 1);
        assert_eq!(week_of_month(Some(DECEMBER_FIRST + 28 * SECS_PER_DAY)), 4);
        assert_eq!(week_of_month(Some(DECEMBER_FIRST + 30 * SECS_PER_DAY)), 4);
        assert_eq!(week_of_month(None), 5);
        let rows = [
            row(1, "you", Some(DECEMBER_FIRST)),
            row(2, "theorem-138", Some(DECEMBER_FIRST + 7 * SECS_PER_DAY)),
            row(3, "ui-74", Some(DECEMBER_FIRST + 8 * SECS_PER_DAY)),
            row(4, "db-74", None),
        ];
        let judged = weeks_of_month(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 6);
        assert_eq!(judged.rows[0].week, "01");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].week, "02");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[5].week, "unknown");
        assert_eq!(judged.rows[5].keep, 1);
        assert_eq!(judged.coldest_week().map(|r| r.week), Some("02"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC week of month"));
    }

    #[test]
    fn empty_store_weeks_of_month_are_honest_zeroes() {
        let judged = weeks_of_month(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 6);
        assert_eq!(judged.rows[5].week, "unknown");
        assert!(judged.coldest_week().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC ISO weeks of year for the posted-at split, 01 first,
/// 53 last (only some years have one), unknown after:
/// which year-weeks create cold pressure.
pub const WEEKS_OF_YEAR: [&str; 54] = ["01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49", "50", "51", "52", "53", "unknown"];

/// ISO week-of-year index for a posted-at timestamp (UTC),
/// 0 for week 01. The Thursday of the current week fixes
/// the ISO year, so late-December / early-January rows land
/// in week 52/53 or 01 exactly as ISO 8601 says, derived
/// from weekday() and year() so splits never disagree.
/// Unknown age lands in its own bucket and stays protected.
pub fn week_of_year(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 53;
    };
    let days = secs.div_euclid(SECS_PER_DAY);
    let thursday = days + (3 - weekday(posted_at_secs) as i64);
    let iso_year = year(Some(thursday * SECS_PER_DAY)).unwrap_or(1970);
    let week = (thursday - days_from_civil(iso_year, 1, 1)) / 7;
    week.clamp(0, 52) as usize
}

/// One UTC ISO week-of-year's rows split by current fate,
/// protected share named, mirroring the week-of-month split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekOfYearRow {
    pub week: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl WeekOfYearRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC ISO week of year under the live
/// policy. Fixed 01-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeeksOfYear {
    pub rows: Vec<WeekOfYearRow>,
}

impl WeeksOfYear {
    pub fn total(&self) -> usize {
        self.rows.iter().map(WeekOfYearRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(WeekOfYearRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Week with most cold rows; ties keep the earliest.
    pub fn coldest_week(&self) -> Option<&WeekOfYearRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&WeekOfYearRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention weeks-of-year: store is empty".to_string();
        }
        let coldest = self
            .coldest_week()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.week, r.cold()))
            .unwrap_or_default();
        format!(
            "retention weeks-of-year: {} messages by UTC ISO week of year, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC ISO week of year and current
/// fate. Pure, fixed 01-first order with unknown last,
/// deletes nothing.
pub fn weeks_of_year(rows: &[LiveRow], policy: Policy, now_secs: i64) -> WeeksOfYear {
    let mut out: Vec<WeekOfYearRow> = WEEKS_OF_YEAR
        .iter()
        .map(|week| WeekOfYearRow {
            week,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = week_of_year(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    WeeksOfYear { rows: out }
}

#[cfg(test)]
mod week_of_year_tests {
    use super::*;

    // 2026-12-01 00:00:00 UTC, a Tuesday in ISO week 49.
    const DECEMBER_FIRST: i64 = 1_796_083_200;
    const NOW: i64 = DECEMBER_FIRST + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "rewrite-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn weeks_of_year_split_by_utc_iso_week_and_fate() {
        assert_eq!(week_of_year(Some(DECEMBER_FIRST)), 48);
        assert_eq!(week_of_year(Some(DECEMBER_FIRST + 7 * SECS_PER_DAY)), 49);
        // 2027-01-01 is a Friday in ISO 2026-W53.
        assert_eq!(week_of_year(Some(DECEMBER_FIRST + 31 * SECS_PER_DAY)), 52);
        assert_eq!(week_of_year(None), 53);
        let rows = [
            row(1, "you", Some(DECEMBER_FIRST)),
            row(2, "brainGAS-api", Some(DECEMBER_FIRST + 7 * SECS_PER_DAY)),
            row(3, "brainGAS-qa", Some(DECEMBER_FIRST + 8 * SECS_PER_DAY)),
            row(4, "brainGAS-db", None),
        ];
        let judged = weeks_of_year(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 54);
        assert_eq!(judged.rows[48].week, "49");
        assert_eq!(judged.rows[48].protected, 1);
        assert_eq!(judged.rows[49].week, "50");
        assert_eq!(judged.rows[49].purge_candidates, 2);
        assert_eq!(judged.rows[49].cold_permille(), 1000);
        assert_eq!(judged.rows[53].week, "unknown");
        assert_eq!(judged.rows[53].keep, 1);
        assert_eq!(judged.coldest_week().map(|r| r.week), Some("50"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC ISO week of year"));
    }

    #[test]
    fn empty_store_weeks_of_year_are_honest_zeroes() {
        let judged = weeks_of_year(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 54);
        assert_eq!(judged.rows[53].week, "unknown");
        assert!(judged.coldest_week().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// Retention-window age bands, youngest first, future and
/// unknown last: how close each band sits to the hot and
/// archive windows, so cold pressure is visible before it
/// crosses a policy boundary.
pub const RETENTION_WINDOWS: [&str; 10] = ["0-1d", "2-7d", "8-14d", "15-30d", "31-90d", "91-180d", "181-365d", "366d+", "future", "unknown"];

/// Age-band index for a posted-at timestamp at `now_secs`.
/// Future timestamps (clock skew) get their own band and
/// unknown age stays last; both stay protected by judge().
pub fn retention_window(posted_at_secs: Option<i64>, now_secs: i64) -> usize {
    let Some(posted) = posted_at_secs else { return 9; };
    if posted > now_secs { return 8; }
    let age_days = (now_secs - posted) / SECS_PER_DAY;
    match age_days {
        0..=1 => 0,
        2..=7 => 1,
        8..=14 => 2,
        15..=30 => 3,
        31..=90 => 4,
        91..=180 => 5,
        181..=365 => 6,
        _ => 7,
    }
}

/// One retention-window band's rows split by current fate,
/// protected share named, mirroring the week-of-year split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionWindowRow {
    pub window: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl RetentionWindowRow {
    pub fn total(&self) -> usize { self.keep + self.archive + self.purge_candidates }
    pub fn cold(&self) -> usize { self.archive + self.purge_candidates }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by retention-window age band under the
/// live policy. Fixed youngest-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionWindows {
    pub rows: Vec<RetentionWindowRow>,
}

impl RetentionWindows {
    pub fn total(&self) -> usize { self.rows.iter().map(RetentionWindowRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(RetentionWindowRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Band with most cold rows; ties keep the youngest.
    pub fn coldest_window(&self) -> Option<&RetentionWindowRow> {
        self.rows.iter().filter(|r| r.cold() > 0).fold(None, |best: Option<&RetentionWindowRow>, row| match best {
            Some(current) if current.cold() >= row.cold() => Some(current),
            _ => Some(row),
        })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention windows: store is empty".to_string();
        }
        let coldest = self.coldest_window()
            .map(|r| format!("; coldest {} with {} cold", r.window, r.cold()))
            .unwrap_or_default();
        format!("retention windows: {} messages by age band, {} protected, {} cold{}", self.total(), self.protected(), self.cold(), coldest)
    }
}

/// Bucket every live row by retention-window age band and
/// current fate. Pure, fixed youngest-first order with
/// future/unknown last, deletes nothing.
pub fn retention_windows(rows: &[LiveRow], policy: Policy, now_secs: i64) -> RetentionWindows {
    let mut out: Vec<RetentionWindowRow> = RETENTION_WINDOWS.iter().map(|window| RetentionWindowRow {
        window, keep: 0, archive: 0, purge_candidates: 0, protected: 0,
    }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = retention_window(row.posted_at_secs, now_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    RetentionWindows { rows: out }
}

#[cfg(test)]
mod retention_window_tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn row(id: i64, agent: &str, age_days: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "rewrite-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs: age_days.map(|d| NOW - d * SECS_PER_DAY),
        }
    }

    #[test]
    fn retention_windows_split_by_age_band_and_fate() {
        assert_eq!(retention_window(Some(NOW), NOW), 0);
        assert_eq!(retention_window(Some(NOW - 14 * SECS_PER_DAY), NOW), 2);
        assert_eq!(retention_window(Some(NOW - 15 * SECS_PER_DAY), NOW), 3);
        assert_eq!(retention_window(Some(NOW + SECS_PER_DAY), NOW), 8);
        assert_eq!(retention_window(None, NOW), 9);
        let rows = [
            row(1, "you", Some(400)),
            row(2, "brainGAS-api", Some(20)),
            row(3, "brainGAS-qa", Some(200)),
            row(4, "brainGAS-db", None),
        ];
        let judged = retention_windows(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 10);
        assert_eq!(judged.rows[3].window, "15-30d");
        assert_eq!(judged.rows[3].archive, 1);
        assert_eq!(judged.rows[6].purge_candidates, 1);
        assert_eq!(judged.rows[7].protected, 1);
        assert_eq!(judged.rows[9].window, "unknown");
        assert_eq!(judged.rows[9].keep, 1);
        assert_eq!(judged.coldest_window().map(|r| r.window), Some("15-30d"));
        assert!(judged.summary_line().contains("4 messages by age band"));
    }

    #[test]
    fn empty_store_retention_windows_are_honest_zeroes() {
        let judged = retention_windows(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 10);
        assert_eq!(judged.rows[9].window, "unknown");
        assert!(judged.coldest_window().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// Days from civil date (Howard Hinnant's algorithm), so a
/// stored `YYYY-MM-DD` can become unix seconds without a
/// date crate. Exact for the proleptic Gregorian calendar.

/// UTC days of year for the posted-at split, 001 first,
/// 366 last (leap years only), unknown after: which
/// calendar days create cold pressure.
pub const DAYS_OF_YEAR: [&str; 367] = ["001", "002", "003", "004", "005", "006", "007", "008", "009", "010", "011", "012", "013", "014", "015", "016", "017", "018", "019", "020", "021", "022", "023", "024", "025", "026", "027", "028", "029", "030", "031", "032", "033", "034", "035", "036", "037", "038", "039", "040", "041", "042", "043", "044", "045", "046", "047", "048", "049", "050", "051", "052", "053", "054", "055", "056", "057", "058", "059", "060", "061", "062", "063", "064", "065", "066", "067", "068", "069", "070", "071", "072", "073", "074", "075", "076", "077", "078", "079", "080", "081", "082", "083", "084", "085", "086", "087", "088", "089", "090", "091", "092", "093", "094", "095", "096", "097", "098", "099", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111", "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124", "125", "126", "127", "128", "129", "130", "131", "132", "133", "134", "135", "136", "137", "138", "139", "140", "141", "142", "143", "144", "145", "146", "147", "148", "149", "150", "151", "152", "153", "154", "155", "156", "157", "158", "159", "160", "161", "162", "163", "164", "165", "166", "167", "168", "169", "170", "171", "172", "173", "174", "175", "176", "177", "178", "179", "180", "181", "182", "183", "184", "185", "186", "187", "188", "189", "190", "191", "192", "193", "194", "195", "196", "197", "198", "199", "200", "201", "202", "203", "204", "205", "206", "207", "208", "209", "210", "211", "212", "213", "214", "215", "216", "217", "218", "219", "220", "221", "222", "223", "224", "225", "226", "227", "228", "229", "230", "231", "232", "233", "234", "235", "236", "237", "238", "239", "240", "241", "242", "243", "244", "245", "246", "247", "248", "249", "250", "251", "252", "253", "254", "255", "256", "257", "258", "259", "260", "261", "262", "263", "264", "265", "266", "267", "268", "269", "270", "271", "272", "273", "274", "275", "276", "277", "278", "279", "280", "281", "282", "283", "284", "285", "286", "287", "288", "289", "290", "291", "292", "293", "294", "295", "296", "297", "298", "299", "300", "301", "302", "303", "304", "305", "306", "307", "308", "309", "310", "311", "312", "313", "314", "315", "316", "317", "318", "319", "320", "321", "322", "323", "324", "325", "326", "327", "328", "329", "330", "331", "332", "333", "334", "335", "336", "337", "338", "339", "340", "341", "342", "343", "344", "345", "346", "347", "348", "349", "350", "351", "352", "353", "354", "355", "356", "357", "358", "359", "360", "361", "362", "363", "364", "365", "366", "unknown"];

/// Day-of-year index for a posted-at timestamp (UTC),
/// 0 for day 001. Derived from year() and days_from_civil
/// so leap years land on 366 exactly and splits never
/// disagree. Unknown age lands in its own bucket and
/// stays protected.
pub fn day_of_year(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 366;
    };
    let Some(year) = year(posted_at_secs) else {
        return 366;
    };
    let days = secs.div_euclid(SECS_PER_DAY);
    (days - days_from_civil(year, 1, 1)).clamp(0, 365) as usize
}

/// One UTC day-of-year's rows split by current fate,
/// protected share named, mirroring the week-of-year split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayOfYearRow {
    pub day: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl DayOfYearRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC day of year under the live
/// policy. Fixed 001-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaysOfYear {
    pub rows: Vec<DayOfYearRow>,
}

impl DaysOfYear {
    pub fn total(&self) -> usize {
        self.rows.iter().map(DayOfYearRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(DayOfYearRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Day with most cold rows; ties keep the earliest.
    pub fn coldest_day(&self) -> Option<&DayOfYearRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&DayOfYearRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention days-of-year: store is empty".to_string();
        }
        let coldest = self
            .coldest_day()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.day, r.cold()))
            .unwrap_or_default();
        format!(
            "retention days-of-year: {} messages by UTC day of year, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC day of year and current
/// fate. Pure, fixed 001-first order with unknown last,
/// deletes nothing.
pub fn days_of_year(rows: &[LiveRow], policy: Policy, now_secs: i64) -> DaysOfYear {
    let mut out: Vec<DayOfYearRow> = DAYS_OF_YEAR
        .iter()
        .map(|day| DayOfYearRow {
            day,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = day_of_year(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    DaysOfYear { rows: out }
}

#[cfg(test)]
mod day_of_year_tests {
    use super::*;

    // 2026-12-01 00:00:00 UTC, day 335 of a non-leap year.
    const DECEMBER_FIRST: i64 = 1_796_083_200;
    const NOW: i64 = DECEMBER_FIRST + 400 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "rewrite-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn days_of_year_split_by_utc_day_and_fate() {
        assert_eq!(day_of_year(Some(DECEMBER_FIRST)), 334);
        assert_eq!(day_of_year(Some(DECEMBER_FIRST + SECS_PER_DAY)), 335);
        // Leap-year 2028-12-31 is day 366.
        assert_eq!(day_of_year(Some(days_from_civil(2028, 12, 31) * SECS_PER_DAY)), 365);
        assert_eq!(day_of_year(None), 366);
        let rows = [
            row(1, "you", Some(DECEMBER_FIRST)),
            row(2, "brainGAS-api", Some(DECEMBER_FIRST + SECS_PER_DAY)),
            row(3, "brainGAS-qa", Some(DECEMBER_FIRST + SECS_PER_DAY)),
            row(4, "brainGAS-db", None),
        ];
        let judged = days_of_year(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 367);
        assert_eq!(judged.rows[334].day, "335");
        assert_eq!(judged.rows[334].protected, 1);
        assert_eq!(judged.rows[335].day, "336");
        assert_eq!(judged.rows[335].purge_candidates, 2);
        assert_eq!(judged.rows[335].cold_permille(), 1000);
        assert_eq!(judged.rows[366].day, "unknown");
        assert_eq!(judged.rows[366].keep, 1);
        assert_eq!(judged.coldest_day().map(|r| r.day), Some("336"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC day of year"));
    }

    #[test]
    fn empty_store_days_of_year_are_honest_zeroes() {
        let judged = days_of_year(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 367);
        assert_eq!(judged.rows[366].day, "unknown");
        assert!(judged.coldest_day().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hours of week for the posted-at split, 000 first
/// (Monday 00:00), 167 last (Sunday 23:00), unknown
/// after: which weekly hours create cold pressure.
pub const HOURS_OF_WEEK: [&str; 169] = ["000", "001", "002", "003", "004", "005", "006", "007", "008", "009", "010", "011", "012", "013", "014", "015", "016", "017", "018", "019", "020", "021", "022", "023", "024", "025", "026", "027", "028", "029", "030", "031", "032", "033", "034", "035", "036", "037", "038", "039", "040", "041", "042", "043", "044", "045", "046", "047", "048", "049", "050", "051", "052", "053", "054", "055", "056", "057", "058", "059", "060", "061", "062", "063", "064", "065", "066", "067", "068", "069", "070", "071", "072", "073", "074", "075", "076", "077", "078", "079", "080", "081", "082", "083", "084", "085", "086", "087", "088", "089", "090", "091", "092", "093", "094", "095", "096", "097", "098", "099", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111", "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124", "125", "126", "127", "128", "129", "130", "131", "132", "133", "134", "135", "136", "137", "138", "139", "140", "141", "142", "143", "144", "145", "146", "147", "148", "149", "150", "151", "152", "153", "154", "155", "156", "157", "158", "159", "160", "161", "162", "163", "164", "165", "166", "167", "unknown"];

/// Hour-of-week index for a posted-at timestamp (UTC),
/// 0 for Monday 00:00. Derived from weekday() so the
/// splits never disagree. Unknown age lands in its own
/// bucket and stays protected.
pub fn hour_of_week(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 168;
    };
    let hour = (secs.rem_euclid(SECS_PER_DAY) / 3600) as usize;
    weekday(posted_at_secs) * 24 + hour
}

/// One UTC hour-of-week's rows split by current fate,
/// protected share named, mirroring the day-of-year split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HourOfWeekRow {
    pub hour: &'static str,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HourOfWeekRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }

    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }

    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 {
            0
        } else {
            self.cold() * 1000 / self.total()
        }
    }
}

/// The store split by UTC hour of week under the live
/// policy. Fixed 000-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoursOfWeek {
    pub rows: Vec<HourOfWeekRow>,
}

impl HoursOfWeek {
    pub fn total(&self) -> usize {
        self.rows.iter().map(HourOfWeekRow::total).sum()
    }

    pub fn cold(&self) -> usize {
        self.rows.iter().map(HourOfWeekRow::cold).sum()
    }

    pub fn protected(&self) -> usize {
        self.rows.iter().map(|r| r.protected).sum()
    }

    /// Hour with most cold rows; ties keep the earliest.
    pub fn coldest_hour(&self) -> Option<&HourOfWeekRow> {
        self.rows
            .iter()
            .filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HourOfWeekRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }

    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hours-of-week: store is empty".to_string();
        }
        let coldest = self
            .coldest_hour()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hour, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hours-of-week: {} messages by UTC hour of week, {} protected, {} cold{}",
            self.total(),
            self.protected(),
            self.cold(),
            coldest
        )
    }
}

/// Bucket every live row by UTC hour of week and current
/// fate. Pure, fixed 000-first order with unknown last,
/// deletes nothing.
pub fn hours_of_week(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HoursOfWeek {
    let mut out: Vec<HourOfWeekRow> = HOURS_OF_WEEK
        .iter()
        .map(|hour| HourOfWeekRow {
            hour,
            keep: 0,
            archive: 0,
            purge_candidates: 0,
            protected: 0,
        })
        .collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hour_of_week(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(
            reason,
            Reason::OwnerAuthored
                | Reason::Pinned
                | Reason::HasReplies
                | Reason::AgeUnknown
        ) {
            out[index].protected += 1;
        }
    }
    HoursOfWeek { rows: out }
}

#[cfg(test)]
mod hour_of_week_tests {
    use super::*;

    // 2024-01-01 00:00:00 UTC was a Monday.
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;

    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow {
            id,
            room: "rewrite-lab".to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: 0,
            posted_at_secs,
        }
    }

    #[test]
    fn hours_of_week_split_by_utc_hour_and_fate() {
        assert_eq!(hour_of_week(Some(MONDAY)), 0);
        // Sunday 23:00 is the last weekly hour, 167.
        assert_eq!(hour_of_week(Some(MONDAY + 6 * SECS_PER_DAY + 23 * 3600)), 167);
        assert_eq!(hour_of_week(None), 168);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 3600)),
            row(3, "brainGAS-qa", Some(MONDAY + 3600)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hours_of_week(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 169);
        assert_eq!(judged.rows[0].hour, "000");
        assert_eq!(judged.rows[0].protected, 1);
        assert_eq!(judged.rows[1].hour, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[168].hour, "unknown");
        assert_eq!(judged.rows[168].keep, 1);
        assert_eq!(judged.coldest_hour().map(|r| r.hour), Some("001"));
        assert!(judged
            .summary_line()
            .contains("4 messages by UTC hour of week"));
    }

    #[test]
    fn empty_store_hours_of_week_are_honest_zeroes() {
        let judged = hours_of_week(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 169);
        assert_eq!(judged.rows[168].hour, "unknown");
        assert!(judged.coldest_hour().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC minute-of-day index for a posted-at timestamp,
/// 0 for 00:00 through 1439 for 23:59. Unknown age
/// lands in bucket 1440 and stays protected.
pub fn minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 1440;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 60) as usize
}

/// One UTC minute-of-day's rows split by current fate,
/// protected share named, mirroring hours-of-week.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinuteOfDayRow {
    pub minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl MinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC minute of day under the live
/// policy. Fixed 0000-first order, unknown always last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinutesOfDay {
    pub rows: Vec<MinuteOfDayRow>,
}

impl MinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(MinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(MinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Minute with most cold rows; ties keep the earliest.
    pub fn coldest_minute(&self) -> Option<&MinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&MinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention minutes-of-day: {} messages by UTC minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC minute of day and fate.
/// Pure, fixed 0000-first order, unknown last.
pub fn minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> MinutesOfDay {
    let mut out: Vec<MinuteOfDayRow> = (0..=1440)
        .map(|i| MinuteOfDayRow {
            minute: if i == 1440 { "unknown".to_string() } else { format!("{:04}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    MinutesOfDay { rows: out }
}

#[cfg(test)]
mod minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn minutes_of_day_split_by_utc_minute_and_fate() {
        assert_eq!(minute_of_day(Some(MONDAY)), 0);
        assert_eq!(minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 1439);
        assert_eq!(minute_of_day(None), 1440);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 1441);
        assert_eq!(judged.rows[0].minute, "0000");
        assert_eq!(judged.rows[61].minute, "0061");
        assert_eq!(judged.rows[61].purge_candidates, 2);
        assert_eq!(judged.rows[61].cold_permille(), 1000);
        assert_eq!(judged.rows[1440].minute, "unknown");
        assert_eq!(judged.coldest_minute().map(|r| r.minute.as_str()), Some("0061"));
        assert!(judged.summary_line().contains("4 messages by UTC minute of day"));
    }
    #[test]
    fn empty_store_minutes_of_day_are_honest_zeroes() {
        let judged = minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 1441);
        assert!(judged.coldest_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC quarter-hour-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 95 for 23:45.
/// Unknown age lands in bucket 96, stays protected.
pub fn quarter_hour_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 96;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 900) as usize
}

/// One UTC quarter-hour-of-day's rows split by current
/// fate, protected share named, mirroring minutes-of-day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarterHourOfDayRow {
    pub quarter_hour: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl QuarterHourOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC quarter-hour of day under the
/// live policy. Fixed 00-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarterHoursOfDay {
    pub rows: Vec<QuarterHourOfDayRow>,
}

impl QuarterHoursOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(QuarterHourOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(QuarterHourOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Quarter-hour with most cold rows; ties keep earliest.
    pub fn coldest_quarter_hour(&self) -> Option<&QuarterHourOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&QuarterHourOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention quarter-hours-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_quarter_hour()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.quarter_hour, r.cold()))
            .unwrap_or_default();
        format!(
            "retention quarter-hours-of-day: {} messages by UTC quarter-hour of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC quarter-hour of day and
/// fate. Pure, fixed 00-first order, unknown last.
pub fn quarter_hours_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> QuarterHoursOfDay {
    let mut out: Vec<QuarterHourOfDayRow> = (0..=96)
        .map(|i| QuarterHourOfDayRow {
            quarter_hour: if i == 96 { "unknown".to_string() } else { format!("{:02}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = quarter_hour_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    QuarterHoursOfDay { rows: out }
}

#[cfg(test)]
mod quarter_hour_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn quarter_hours_of_day_split_by_utc_quarter_hour_and_fate() {
        assert_eq!(quarter_hour_of_day(Some(MONDAY)), 0);
        assert_eq!(quarter_hour_of_day(Some(MONDAY + 23 * 3600 + 45 * 60)), 95);
        assert_eq!(quarter_hour_of_day(None), 96);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = quarter_hours_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 97);
        assert_eq!(judged.rows[0].quarter_hour, "00");
        assert_eq!(judged.rows[4].quarter_hour, "04");
        assert_eq!(judged.rows[4].purge_candidates, 2);
        assert_eq!(judged.rows[4].cold_permille(), 1000);
        assert_eq!(judged.rows[96].quarter_hour, "unknown");
        assert_eq!(judged.coldest_quarter_hour().map(|r| r.quarter_hour.as_str()), Some("04"));
        assert!(judged.summary_line().contains("4 messages by UTC quarter-hour of day"));
    }
    #[test]
    fn empty_store_quarter_hours_of_day_are_honest_zeroes() {
        let judged = quarter_hours_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 97);
        assert!(judged.coldest_quarter_hour().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}



/// UTC half-hour-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 47 for 23:30.
/// Unknown age lands in bucket 48, stays protected.
pub fn half_hour_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 48;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 1800) as usize
}

/// One UTC half-hour-of-day's rows split by current
/// fate, protected share named, mirroring minutes-of-day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalfHourOfDayRow {
    pub half_hour: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HalfHourOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC half-hour of day under the
/// live policy. Fixed 00-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalfHoursOfDay {
    pub rows: Vec<HalfHourOfDayRow>,
}

impl HalfHoursOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HalfHourOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HalfHourOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Half-hour with most cold rows; ties keep earliest.
    pub fn coldest_half_hour(&self) -> Option<&HalfHourOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HalfHourOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention half-hours-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_half_hour()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.half_hour, r.cold()))
            .unwrap_or_default();
        format!(
            "retention half-hours-of-day: {} messages by UTC half-hour of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC half-hour of day and
/// fate. Pure, fixed 00-first order, unknown last.
pub fn half_hours_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HalfHoursOfDay {
    let mut out: Vec<HalfHourOfDayRow> = (0..=48)
        .map(|i| HalfHourOfDayRow {
            half_hour: if i == 48 { "unknown".to_string() } else { format!("{:02}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = half_hour_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HalfHoursOfDay { rows: out }
}

#[cfg(test)]
mod half_hour_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn half_hours_of_day_split_by_utc_half_hour_and_fate() {
        assert_eq!(half_hour_of_day(Some(MONDAY)), 0);
        assert_eq!(half_hour_of_day(Some(MONDAY + 23 * 3600 + 30 * 60)), 47);
        assert_eq!(half_hour_of_day(None), 48);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = half_hours_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 49);
        assert_eq!(judged.rows[0].half_hour, "00");
        assert_eq!(judged.rows[2].half_hour, "02");
        assert_eq!(judged.rows[2].purge_candidates, 2);
        assert_eq!(judged.rows[2].cold_permille(), 1000);
        assert_eq!(judged.rows[48].half_hour, "unknown");
        assert_eq!(judged.coldest_half_hour().map(|r| r.half_hour.as_str()), Some("02"));
        assert!(judged.summary_line().contains("4 messages by UTC half-hour of day"));
    }
    #[test]
    fn empty_store_half_hours_of_day_are_honest_zeroes() {
        let judged = half_hours_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 49);
        assert!(judged.coldest_half_hour().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 287 for 23:55.
/// Unknown age lands in bucket 288, stays protected.
pub fn five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 288;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 300) as usize
}

/// One UTC five-minute-of-day's rows split by current
/// fate, protected share named, mirroring half-hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiveMinuteOfDayRow {
    pub five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiveMinutesOfDay {
    pub rows: Vec<FiveMinuteOfDayRow>,
}

impl FiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Five-minute with most cold rows; ties keep earliest.
    pub fn coldest_five_minute(&self) -> Option<&FiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention five-minutes-of-day: {} messages by UTC five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FiveMinutesOfDay {
    let mut out: Vec<FiveMinuteOfDayRow> = (0..=288)
        .map(|i| FiveMinuteOfDayRow {
            five_minute: if i == 288 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn five_minutes_of_day_split_by_utc_five_minute_and_fate() {
        assert_eq!(five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(five_minute_of_day(Some(MONDAY + 4 * 60)), 0);
        assert_eq!(five_minute_of_day(Some(MONDAY + 5 * 60)), 1);
        assert_eq!(five_minute_of_day(Some(MONDAY + 23 * 3600 + 55 * 60)), 287);
        assert_eq!(five_minute_of_day(None), 288);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 289);
        assert_eq!(judged.rows[0].five_minute, "000");
        assert_eq!(judged.rows[12].five_minute, "012");
        assert_eq!(judged.rows[12].purge_candidates, 2);
        assert_eq!(judged.rows[12].cold_permille(), 1000);
        assert_eq!(judged.rows[288].five_minute, "unknown");
        assert_eq!(judged.coldest_five_minute().map(|r| r.five_minute.as_str()), Some("012"));
        assert!(judged.summary_line().contains("4 messages by UTC five-minute of day"));
    }
    #[test]
    fn empty_store_five_minutes_of_day_are_honest_zeroes() {
        let judged = five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 289);
        assert!(judged.coldest_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC ten-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 143 for 23:50.
/// Unknown age lands in bucket 144, stays protected.
pub fn ten_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 144;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 600) as usize
}

/// One UTC ten-minute-of-day's rows split by current
/// fate, protected share named, mirroring half-hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenMinuteOfDayRow {
    pub ten_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl TenMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC ten-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenMinutesOfDay {
    pub rows: Vec<TenMinuteOfDayRow>,
}

impl TenMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(TenMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(TenMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Ten-minute with most cold rows; ties keep earliest.
    pub fn coldest_ten_minute(&self) -> Option<&TenMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&TenMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention ten-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_ten_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.ten_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention ten-minutes-of-day: {} messages by UTC ten-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC ten-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn ten_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> TenMinutesOfDay {
    let mut out: Vec<TenMinuteOfDayRow> = (0..=144)
        .map(|i| TenMinuteOfDayRow {
            ten_minute: if i == 144 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = ten_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    TenMinutesOfDay { rows: out }
}

#[cfg(test)]
mod ten_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn ten_minutes_of_day_split_by_utc_ten_minute_and_fate() {
        assert_eq!(ten_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(ten_minute_of_day(Some(MONDAY + 9 * 60)), 0);
        assert_eq!(ten_minute_of_day(Some(MONDAY + 10 * 60)), 1);
        assert_eq!(ten_minute_of_day(Some(MONDAY + 23 * 3600 + 50 * 60)), 143);
        assert_eq!(ten_minute_of_day(None), 144);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = ten_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 145);
        assert_eq!(judged.rows[0].ten_minute, "000");
        assert_eq!(judged.rows[6].ten_minute, "006");
        assert_eq!(judged.rows[6].purge_candidates, 2);
        assert_eq!(judged.rows[6].cold_permille(), 1000);
        assert_eq!(judged.rows[144].ten_minute, "unknown");
        assert_eq!(judged.coldest_ten_minute().map(|r| r.ten_minute.as_str()), Some("006"));
        assert!(judged.summary_line().contains("4 messages by UTC ten-minute of day"));
    }
    #[test]
    fn empty_store_ten_minutes_of_day_are_honest_zeroes() {
        let judged = ten_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 145);
        assert!(judged.coldest_ten_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC fifteen-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 95 for 23:45.
/// Unknown age lands in bucket 96, stays protected.
pub fn fifteen_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 96;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 900) as usize
}

/// One UTC fifteen-minute-of-day's rows split by current
/// fate, protected share named, mirroring half-hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FifteenMinuteOfDayRow {
    pub fifteen_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FifteenMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC fifteen-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FifteenMinutesOfDay {
    pub rows: Vec<FifteenMinuteOfDayRow>,
}

impl FifteenMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FifteenMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FifteenMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Fifteen-minute with most cold rows; ties keep earliest.
    pub fn coldest_fifteen_minute(&self) -> Option<&FifteenMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FifteenMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention fifteen-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_fifteen_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.fifteen_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention fifteen-minutes-of-day: {} messages by UTC fifteen-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC fifteen-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn fifteen_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FifteenMinutesOfDay {
    let mut out: Vec<FifteenMinuteOfDayRow> = (0..=96)
        .map(|i| FifteenMinuteOfDayRow {
            fifteen_minute: if i == 96 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = fifteen_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FifteenMinutesOfDay { rows: out }
}

#[cfg(test)]
mod fifteen_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn fifteen_minutes_of_day_split_by_utc_fifteen_minute_and_fate() {
        assert_eq!(fifteen_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(fifteen_minute_of_day(Some(MONDAY + 14 * 60)), 0);
        assert_eq!(fifteen_minute_of_day(Some(MONDAY + 15 * 60)), 1);
        assert_eq!(fifteen_minute_of_day(Some(MONDAY + 23 * 3600 + 45 * 60)), 95);
        assert_eq!(fifteen_minute_of_day(None), 96);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = fifteen_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 97);
        assert_eq!(judged.rows[0].fifteen_minute, "000");
        assert_eq!(judged.rows[4].fifteen_minute, "004");
        assert_eq!(judged.rows[4].purge_candidates, 2);
        assert_eq!(judged.rows[4].cold_permille(), 1000);
        assert_eq!(judged.rows[96].fifteen_minute, "unknown");
        assert_eq!(judged.coldest_fifteen_minute().map(|r| r.fifteen_minute.as_str()), Some("004"));
        assert!(judged.summary_line().contains("4 messages by UTC fifteen-minute of day"));
    }
    #[test]
    fn empty_store_fifteen_minutes_of_day_are_honest_zeroes() {
        let judged = fifteen_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 97);
        assert!(judged.coldest_fifteen_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC twenty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 71 for 23:40.
/// Unknown age lands in bucket 72, stays protected.
pub fn twenty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 72;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 1200) as usize
}

/// One UTC twenty-minute-of-day's rows split by current
/// fate, protected share named, mirroring half-hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwentyMinuteOfDayRow {
    pub twenty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl TwentyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC twenty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwentyMinutesOfDay {
    pub rows: Vec<TwentyMinuteOfDayRow>,
}

impl TwentyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(TwentyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(TwentyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Twenty-minute with most cold rows; ties keep earliest.
    pub fn coldest_twenty_minute(&self) -> Option<&TwentyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&TwentyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention twenty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_twenty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.twenty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention twenty-minutes-of-day: {} messages by UTC twenty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC twenty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn twenty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> TwentyMinutesOfDay {
    let mut out: Vec<TwentyMinuteOfDayRow> = (0..=72)
        .map(|i| TwentyMinuteOfDayRow {
            twenty_minute: if i == 72 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = twenty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    TwentyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod twenty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn twenty_minutes_of_day_split_by_utc_twenty_minute_and_fate() {
        assert_eq!(twenty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(twenty_minute_of_day(Some(MONDAY + 19 * 60)), 0);
        assert_eq!(twenty_minute_of_day(Some(MONDAY + 20 * 60)), 1);
        assert_eq!(twenty_minute_of_day(Some(MONDAY + 23 * 3600 + 40 * 60)), 71);
        assert_eq!(twenty_minute_of_day(None), 72);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = twenty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 73);
        assert_eq!(judged.rows[0].twenty_minute, "000");
        assert_eq!(judged.rows[3].twenty_minute, "003");
        assert_eq!(judged.rows[3].purge_candidates, 2);
        assert_eq!(judged.rows[3].cold_permille(), 1000);
        assert_eq!(judged.rows[72].twenty_minute, "unknown");
        assert_eq!(judged.coldest_twenty_minute().map(|r| r.twenty_minute.as_str()), Some("003"));
        assert!(judged.summary_line().contains("4 messages by UTC twenty-minute of day"));
    }
    #[test]
    fn empty_store_twenty_minutes_of_day_are_honest_zeroes() {
        let judged = twenty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 73);
        assert!(judged.coldest_twenty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC thirty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 47 for 23:30.
/// Unknown age lands in bucket 48, stays protected.
pub fn thirty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 48;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 1800) as usize
}

/// One UTC thirty-minute-of-day's rows split by current
/// fate, protected share named, mirroring half-hours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThirtyMinuteOfDayRow {
    pub thirty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl ThirtyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC thirty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThirtyMinutesOfDay {
    pub rows: Vec<ThirtyMinuteOfDayRow>,
}

impl ThirtyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(ThirtyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(ThirtyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Thirty-minute with most cold rows; ties keep earliest.
    pub fn coldest_thirty_minute(&self) -> Option<&ThirtyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&ThirtyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention thirty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_thirty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.thirty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention thirty-minutes-of-day: {} messages by UTC thirty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC thirty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn thirty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> ThirtyMinutesOfDay {
    let mut out: Vec<ThirtyMinuteOfDayRow> = (0..=48)
        .map(|i| ThirtyMinuteOfDayRow {
            thirty_minute: if i == 48 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = thirty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    ThirtyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod thirty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn thirty_minutes_of_day_split_by_utc_thirty_minute_and_fate() {
        assert_eq!(thirty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(thirty_minute_of_day(Some(MONDAY + 29 * 60)), 0);
        assert_eq!(thirty_minute_of_day(Some(MONDAY + 30 * 60)), 1);
        assert_eq!(thirty_minute_of_day(Some(MONDAY + 23 * 3600 + 30 * 60)), 47);
        assert_eq!(thirty_minute_of_day(None), 48);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = thirty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 49);
        assert_eq!(judged.rows[0].thirty_minute, "000");
        assert_eq!(judged.rows[2].thirty_minute, "002");
        assert_eq!(judged.rows[2].purge_candidates, 2);
        assert_eq!(judged.rows[2].cold_permille(), 1000);
        assert_eq!(judged.rows[48].thirty_minute, "unknown");
        assert_eq!(judged.coldest_thirty_minute().map(|r| r.thirty_minute.as_str()), Some("002"));
        assert!(judged.summary_line().contains("4 messages by UTC thirty-minute of day"));
    }
    #[test]
    fn empty_store_thirty_minutes_of_day_are_honest_zeroes() {
        let judged = thirty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 49);
        assert!(judged.coldest_thirty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC forty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 35 for 23:20.
/// Unknown age lands in bucket 36, stays protected.
pub fn forty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 36;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 2400) as usize
}

/// One UTC forty-minute-of-day's rows split by current
/// fate, protected share named, mirroring thirty-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortyMinuteOfDayRow {
    pub forty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FortyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC forty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortyMinutesOfDay {
    pub rows: Vec<FortyMinuteOfDayRow>,
}

impl FortyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FortyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FortyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Forty-minute with most cold rows; ties keep earliest.
    pub fn coldest_forty_minute(&self) -> Option<&FortyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FortyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention forty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_forty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.forty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention forty-minutes-of-day: {} messages by UTC forty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC forty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn forty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FortyMinutesOfDay {
    let mut out: Vec<FortyMinuteOfDayRow> = (0..=36)
        .map(|i| FortyMinuteOfDayRow {
            forty_minute: if i == 36 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = forty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FortyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod forty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn forty_minutes_of_day_split_by_utc_forty_minute_and_fate() {
        assert_eq!(forty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(forty_minute_of_day(Some(MONDAY + 39 * 60)), 0);
        assert_eq!(forty_minute_of_day(Some(MONDAY + 40 * 60)), 1);
        assert_eq!(forty_minute_of_day(Some(MONDAY + 23 * 3600 + 20 * 60)), 35);
        assert_eq!(forty_minute_of_day(None), 36);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = forty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 37);
        assert_eq!(judged.rows[0].forty_minute, "000");
        assert_eq!(judged.rows[1].forty_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[36].forty_minute, "unknown");
        assert_eq!(judged.coldest_forty_minute().map(|r| r.forty_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC forty-minute of day"));
    }
    #[test]
    fn empty_store_forty_minutes_of_day_are_honest_zeroes() {
        let judged = forty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 37);
        assert!(judged.coldest_forty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC forty-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 31 for 23:15.
/// Unknown age lands in bucket 32, stays protected.
pub fn forty_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 32;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 2700) as usize
}

/// One UTC forty-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring forty-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortyFiveMinuteOfDayRow {
    pub forty_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FortyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC forty-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FortyFiveMinutesOfDay {
    pub rows: Vec<FortyFiveMinuteOfDayRow>,
}

impl FortyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FortyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FortyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Forty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_forty_five_minute(&self) -> Option<&FortyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FortyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention forty-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_forty_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.forty_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention forty-five-minutes-of-day: {} messages by UTC forty-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC forty-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn forty_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FortyFiveMinutesOfDay {
    let mut out: Vec<FortyFiveMinuteOfDayRow> = (0..=32)
        .map(|i| FortyFiveMinuteOfDayRow {
            forty_five_minute: if i == 32 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = forty_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FortyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod forty_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn forty_five_minutes_of_day_split_by_utc_forty_five_minute_and_fate() {
        assert_eq!(forty_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(forty_five_minute_of_day(Some(MONDAY + 44 * 60)), 0);
        assert_eq!(forty_five_minute_of_day(Some(MONDAY + 45 * 60)), 1);
        assert_eq!(forty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 15 * 60)), 31);
        assert_eq!(forty_five_minute_of_day(None), 32);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = forty_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 33);
        assert_eq!(judged.rows[0].forty_five_minute, "000");
        assert_eq!(judged.rows[1].forty_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[32].forty_five_minute, "unknown");
        assert_eq!(judged.coldest_forty_five_minute().map(|r| r.forty_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC forty-five-minute of day"));
    }
    #[test]
    fn empty_store_forty_five_minutes_of_day_are_honest_zeroes() {
        let judged = forty_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 33);
        assert!(judged.coldest_forty_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC fifty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 28 for 23:20.
/// Fifty does not divide 1440, so bucket 28 is partial:
/// 23:20-23:59 only (40 minutes), named honestly.
/// Unknown age lands in bucket 29, stays protected.
pub fn fifty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 29;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 3000) as usize
}

/// One UTC fifty-minute-of-day's rows split by current
/// fate, protected share named, mirroring forty-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiftyMinuteOfDayRow {
    pub fifty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FiftyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC fifty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiftyMinutesOfDay {
    pub rows: Vec<FiftyMinuteOfDayRow>,
}

impl FiftyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FiftyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FiftyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Forty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_fifty_minute(&self) -> Option<&FiftyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FiftyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention fifty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_fifty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.fifty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention fifty-minutes-of-day: {} messages by UTC fifty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC fifty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn fifty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FiftyMinutesOfDay {
    let mut out: Vec<FiftyMinuteOfDayRow> = (0..=29)
        .map(|i| FiftyMinuteOfDayRow {
            fifty_minute: if i == 29 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = fifty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FiftyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod fifty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn fifty_minutes_of_day_split_by_utc_fifty_minute_and_fate() {
        assert_eq!(fifty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(fifty_minute_of_day(Some(MONDAY + 49 * 60)), 0);
        assert_eq!(fifty_minute_of_day(Some(MONDAY + 50 * 60)), 1);
        assert_eq!(fifty_minute_of_day(Some(MONDAY + 23 * 3600 + 20 * 60)), 28);
        assert_eq!(fifty_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 28);
        assert_eq!(fifty_minute_of_day(None), 29);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = fifty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 30);
        assert_eq!(judged.rows[0].fifty_minute, "000");
        assert_eq!(judged.rows[1].fifty_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[29].fifty_minute, "unknown");
        assert_eq!(judged.coldest_fifty_minute().map(|r| r.fifty_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC fifty-minute of day"));
    }
    #[test]
    fn empty_store_fifty_minutes_of_day_are_honest_zeroes() {
        let judged = fifty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 30);
        assert!(judged.coldest_fifty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC fifty-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 26 for 23:50.
/// Fifty-five does not divide 1440, so bucket 26 is partial:
/// 23:50-23:59 only (10 minutes), named honestly.
/// Unknown age lands in bucket 27, stays protected.
pub fn fifty_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 27;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 3300) as usize
}

/// One UTC fifty-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring fifty-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiftyFiveMinuteOfDayRow {
    pub fifty_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl FiftyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC fifty-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiftyFiveMinutesOfDay {
    pub rows: Vec<FiftyFiveMinuteOfDayRow>,
}

impl FiftyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(FiftyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(FiftyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Fifty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_fifty_five_minute(&self) -> Option<&FiftyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&FiftyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention fifty-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_fifty_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.fifty_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention fifty-five-minutes-of-day: {} messages by UTC fifty-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC fifty-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn fifty_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> FiftyFiveMinutesOfDay {
    let mut out: Vec<FiftyFiveMinuteOfDayRow> = (0..=27)
        .map(|i| FiftyFiveMinuteOfDayRow {
            fifty_five_minute: if i == 27 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = fifty_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    FiftyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod fifty_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn fifty_five_minutes_of_day_split_by_utc_fifty_five_minute_and_fate() {
        assert_eq!(fifty_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(fifty_five_minute_of_day(Some(MONDAY + 54 * 60)), 0);
        assert_eq!(fifty_five_minute_of_day(Some(MONDAY + 55 * 60)), 1);
        assert_eq!(fifty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 50 * 60)), 26);
        assert_eq!(fifty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 26);
        assert_eq!(fifty_five_minute_of_day(None), 27);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 61 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 61 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = fifty_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 28);
        assert_eq!(judged.rows[0].fifty_five_minute, "000");
        assert_eq!(judged.rows[1].fifty_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[27].fifty_five_minute, "unknown");
        assert_eq!(judged.coldest_fifty_five_minute().map(|r| r.fifty_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC fifty-five-minute of day"));
    }
    #[test]
    fn empty_store_fifty_five_minutes_of_day_are_honest_zeroes() {
        let judged = fifty_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 28);
        assert!(judged.coldest_fifty_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC sixty-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 22 for 23:50.
/// Sixty-five does not divide 1440, so bucket 26 is partial:
/// 23:50-23:59 only (10 minutes), named honestly.
/// Unknown age lands in bucket 23, stays protected.
pub fn sixty_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 23;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 3900) as usize
}

/// One UTC sixty-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring fifty-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SixtyFiveMinuteOfDayRow {
    pub sixty_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl SixtyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC sixty-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SixtyFiveMinutesOfDay {
    pub rows: Vec<SixtyFiveMinuteOfDayRow>,
}

impl SixtyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(SixtyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(SixtyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Sixty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_sixty_five_minute(&self) -> Option<&SixtyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&SixtyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention sixty-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_sixty_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.sixty_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention sixty-five-minutes-of-day: {} messages by UTC sixty-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC sixty-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn sixty_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> SixtyFiveMinutesOfDay {
    let mut out: Vec<SixtyFiveMinuteOfDayRow> = (0..=23)
        .map(|i| SixtyFiveMinuteOfDayRow {
            sixty_five_minute: if i == 23 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = sixty_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    SixtyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod sixty_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn sixty_five_minutes_of_day_split_by_utc_sixty_five_minute_and_fate() {
        assert_eq!(sixty_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(sixty_five_minute_of_day(Some(MONDAY + 64 * 60)), 0);
        assert_eq!(sixty_five_minute_of_day(Some(MONDAY + 65 * 60)), 1);
        assert_eq!(sixty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 50 * 60)), 22);
        assert_eq!(sixty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 22);
        assert_eq!(sixty_five_minute_of_day(None), 23);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 71 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 71 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = sixty_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 24);
        assert_eq!(judged.rows[0].sixty_five_minute, "000");
        assert_eq!(judged.rows[1].sixty_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[23].sixty_five_minute, "unknown");
        assert_eq!(judged.coldest_sixty_five_minute().map(|r| r.sixty_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC sixty-five-minute of day"));
    }
    #[test]
    fn empty_store_sixty_five_minutes_of_day_are_honest_zeroes() {
        let judged = sixty_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 24);
        assert!(judged.coldest_sixty_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC seventy-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 20 for 23:20.
/// Seventy does not divide 1440, so bucket 20 is partial:
/// 23:20-23:59 only (40 minutes), named honestly.
/// Unknown age lands in bucket 21, stays protected.
pub fn seventy_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 21;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 4200) as usize
}

/// One UTC seventy-minute-of-day's rows split by current
/// fate, protected share named, mirroring sixty-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeventyMinuteOfDayRow {
    pub seventy_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl SeventyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC seventy-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeventyMinutesOfDay {
    pub rows: Vec<SeventyMinuteOfDayRow>,
}

impl SeventyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(SeventyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(SeventyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Seventy-minute with most cold rows; ties keep earliest.
    pub fn coldest_seventy_minute(&self) -> Option<&SeventyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&SeventyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention seventy-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_seventy_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.seventy_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention seventy-minutes-of-day: {} messages by UTC seventy-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC seventy-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn seventy_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> SeventyMinutesOfDay {
    let mut out: Vec<SeventyMinuteOfDayRow> = (0..=21)
        .map(|i| SeventyMinuteOfDayRow {
            seventy_minute: if i == 21 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = seventy_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    SeventyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod seventy_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn seventy_minutes_of_day_split_by_utc_seventy_minute_and_fate() {
        assert_eq!(seventy_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(seventy_minute_of_day(Some(MONDAY + 69 * 60)), 0);
        assert_eq!(seventy_minute_of_day(Some(MONDAY + 70 * 60)), 1);
        assert_eq!(seventy_minute_of_day(Some(MONDAY + 23 * 3600 + 20 * 60)), 20);
        assert_eq!(seventy_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 20);
        assert_eq!(seventy_minute_of_day(None), 21);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 71 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 71 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = seventy_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 22);
        assert_eq!(judged.rows[0].seventy_minute, "000");
        assert_eq!(judged.rows[1].seventy_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[21].seventy_minute, "unknown");
        assert_eq!(judged.coldest_seventy_minute().map(|r| r.seventy_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC seventy-minute of day"));
    }
    #[test]
    fn empty_store_seventy_minutes_of_day_are_honest_zeroes() {
        let judged = seventy_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 22);
        assert!(judged.coldest_seventy_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC seventy-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 19 for 23:45.
/// SeventyFive does not divide 1440, so bucket 19 is partial:
/// 23:45-23:59 only (15 minutes), named honestly.
/// Unknown age lands in bucket 20, stays protected.
pub fn seventy_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 20;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 4500) as usize
}

/// One UTC seventy-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring seventy-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeventyFiveMinuteOfDayRow {
    pub seventy_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl SeventyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC seventy-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeventyFiveMinutesOfDay {
    pub rows: Vec<SeventyFiveMinuteOfDayRow>,
}

impl SeventyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(SeventyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(SeventyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// SeventyFive-minute with most cold rows; ties keep earliest.
    pub fn coldest_seventy_five_minute(&self) -> Option<&SeventyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&SeventyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention seventy-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_seventy_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.seventy_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention seventy-five-minutes-of-day: {} messages by UTC seventy-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC seventy-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn seventy_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> SeventyFiveMinutesOfDay {
    let mut out: Vec<SeventyFiveMinuteOfDayRow> = (0..=20)
        .map(|i| SeventyFiveMinuteOfDayRow {
            seventy_five_minute: if i == 20 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = seventy_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    SeventyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod seventy_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn seventy_five_minutes_of_day_split_by_utc_seventy_five_minute_and_fate() {
        assert_eq!(seventy_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(seventy_five_minute_of_day(Some(MONDAY + 74 * 60)), 0);
        assert_eq!(seventy_five_minute_of_day(Some(MONDAY + 75 * 60)), 1);
        assert_eq!(seventy_five_minute_of_day(Some(MONDAY + 23 * 3600 + 45 * 60)), 19);
        assert_eq!(seventy_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 19);
        assert_eq!(seventy_five_minute_of_day(None), 20);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 76 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 76 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = seventy_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 21);
        assert_eq!(judged.rows[0].seventy_five_minute, "000");
        assert_eq!(judged.rows[1].seventy_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[20].seventy_five_minute, "unknown");
        assert_eq!(judged.coldest_seventy_five_minute().map(|r| r.seventy_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC seventy-five-minute of day"));
    }
    #[test]
    fn empty_store_seventy_five_minutes_of_day_are_honest_zeroes() {
        let judged = seventy_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 21);
        assert!(judged.coldest_seventy_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC eighty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 17 for 22:40.
/// Eighty divides 1440 exactly (18 buckets), so no partial
/// final bucket. Unknown age lands in bucket 18, stays protected.
pub fn eighty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 18;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 4800) as usize
}

/// One UTC eighty-minute-of-day's rows split by current
/// fate, protected share named, mirroring seventy-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightyMinuteOfDayRow {
    pub eighty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl EightyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC eighty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightyMinutesOfDay {
    pub rows: Vec<EightyMinuteOfDayRow>,
}

impl EightyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(EightyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(EightyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Eighty-minute with most cold rows; ties keep earliest.
    pub fn coldest_eighty_minute(&self) -> Option<&EightyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&EightyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention eighty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_eighty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.eighty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention eighty-minutes-of-day: {} messages by UTC eighty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC eighty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn eighty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> EightyMinutesOfDay {
    let mut out: Vec<EightyMinuteOfDayRow> = (0..=18)
        .map(|i| EightyMinuteOfDayRow {
            eighty_minute: if i == 18 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = eighty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    EightyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod eighty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn eighty_minutes_of_day_split_by_utc_eighty_minute_and_fate() {
        assert_eq!(eighty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(eighty_minute_of_day(Some(MONDAY + 79 * 60)), 0);
        assert_eq!(eighty_minute_of_day(Some(MONDAY + 80 * 60)), 1);
        assert_eq!(eighty_minute_of_day(Some(MONDAY + 22 * 3600 + 40 * 60)), 17);
        assert_eq!(eighty_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 17);
        assert_eq!(eighty_minute_of_day(None), 18);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 81 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 81 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = eighty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 19);
        assert_eq!(judged.rows[0].eighty_minute, "000");
        assert_eq!(judged.rows[1].eighty_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[18].eighty_minute, "unknown");
        assert_eq!(judged.coldest_eighty_minute().map(|r| r.eighty_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC eighty-minute of day"));
    }
    #[test]
    fn empty_store_eighty_minutes_of_day_are_honest_zeroes() {
        let judged = eighty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 19);
        assert!(judged.coldest_eighty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}


/// UTC eighty-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 16 for 22:40.
/// Eighty-five does not divide 1440 (17 buckets), so bucket
/// 16 is partial 22:40-23:59. Unknown age lands in bucket 17, stays protected.
pub fn eighty_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 17;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 5100) as usize
}

/// One UTC eighty-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring eighty-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightyFiveMinuteOfDayRow {
    pub eighty_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl EightyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC eighty-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightyFiveMinutesOfDay {
    pub rows: Vec<EightyFiveMinuteOfDayRow>,
}

impl EightyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(EightyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(EightyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Eighty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_eighty_five_minute(&self) -> Option<&EightyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&EightyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention eighty-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_eighty_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.eighty_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention eighty-five-minutes-of-day: {} messages by UTC eighty-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC eighty-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn eighty_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> EightyFiveMinutesOfDay {
    let mut out: Vec<EightyFiveMinuteOfDayRow> = (0..=17)
        .map(|i| EightyFiveMinuteOfDayRow {
            eighty_five_minute: if i == 17 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = eighty_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    EightyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod eighty_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn eighty_five_minutes_of_day_split_by_utc_eighty_five_minute_and_fate() {
        assert_eq!(eighty_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(eighty_five_minute_of_day(Some(MONDAY + 84 * 60)), 0);
        assert_eq!(eighty_five_minute_of_day(Some(MONDAY + 85 * 60)), 1);
        assert_eq!(eighty_five_minute_of_day(Some(MONDAY + 22 * 3600 + 40 * 60)), 16);
        assert_eq!(eighty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 16);
        assert_eq!(eighty_five_minute_of_day(None), 17);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 86 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 86 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = eighty_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 18);
        assert_eq!(judged.rows[0].eighty_five_minute, "000");
        assert_eq!(judged.rows[1].eighty_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[17].eighty_five_minute, "unknown");
        assert_eq!(judged.coldest_eighty_five_minute().map(|r| r.eighty_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC eighty-five-minute of day"));
    }
    #[test]
    fn empty_store_eighty_five_minutes_of_day_are_honest_zeroes() {
        let judged = eighty_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 18);
        assert!(judged.coldest_eighty_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn digits(text: &str, start: usize, len: usize) -> Option<i64> {
    text.get(start..start + len)?.parse().ok()
}

/// Parse a stored timestamp's text form into unix seconds.
/// Accepts a bare integer, `YYYY-MM-DD HH:MM:SS`, and the
/// same with a `T` separator (trailing zone/fraction text is
/// ignored — stored rows are UTC by convention here).
/// Anything else is `None`: unknown age keeps the message,
/// which is the safe direction for every parse failure.
pub fn parse_posted_at(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Ok(secs) = text.parse::<i64>() {
        return Some(secs);
    }
    // Find the date inside wrappers like `Timestamp(...)`.
    let bytes = text.as_bytes();
    let mut start = None;
    for i in 0..bytes.len().saturating_sub(9) {
        if bytes[i].is_ascii_digit()
            && bytes.get(i + 4) == Some(&b'-')
            && bytes.get(i + 7) == Some(&b'-')
        {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let year = digits(text, start, 4)?;
    let month = digits(text, start + 5, 2)?;
    let day = digits(text, start + 8, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut secs = days_from_civil(year, month, day) * SECS_PER_DAY;
    // Optional time after a space or `T`.
    let rest = text.get(start + 10..).unwrap_or("");
    let rest = rest.strip_prefix([' ', 'T']).unwrap_or(rest);
    if rest.len() >= 8 && rest.as_bytes().get(2) == Some(&b':') {
        let hour = digits(rest, 0, 2)?;
        let minute = digits(rest, 3, 2)?;
        let second = digits(rest, 6, 2)?;
        if hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        secs += hour * 3600 + minute * 60 + second;
    }
    Some(secs)
}

#[cfg(test)]
mod live_tests {
    use super::*;

    fn row(id: i64, room: &str, agent: &str, replies: u32, age_days: i64) -> LiveRow {
        LiveRow {
            id,
            room: room.to_string(),
            agent_name: agent.to_string(),
            pinned: false,
            reply_count: replies,
            posted_at_secs: Some(1_800_000_000 - age_days * SECS_PER_DAY),
        }
    }

    #[test]
    fn owner_names_resolve_case_insensitively() {
        assert_eq!(author_for("you"), Author::Owner);
        assert_eq!(author_for(" Owner "), Author::Owner);
        assert_eq!(author_for("theorem-81"), Author::Agent);
        assert_eq!(author_for(""), Author::Agent);
    }

    #[test]
    fn live_rows_plan_per_room_with_replies_kept() {
        let rows = vec![
            row(1, "agi-lab", "you", 0, 900),
            row(2, "agi-lab", "theorem-81", 3, 900),
            row(3, "agi-lab", "theorem-82", 0, 900),
            row(4, "upgrade-lab", "ui-42", 0, 1),
        ];
        assert_eq!(live_rooms(&rows), vec!["agi-lab", "upgrade-lab"]);
        let agi = plan_room(&rows, "agi-lab", Policy::default(), 1_800_000_000);
        assert_eq!(agi.total(), 3);
        assert_eq!(agi.keep, 2);
        assert_eq!(agi.purge_candidates, 1);
        let tallies = reason_tallies(&agi);
        assert_eq!(tallies[0], (Reason::OwnerAuthored, 1));
        assert_eq!(tallies[2], (Reason::HasReplies, 1));
        assert_eq!(tallies[6], (Reason::PastArchiveWindow, 1));
        assert_eq!(tallies.iter().map(|(_, n)| n).sum::<usize>(), 3);
    }

    #[test]
    fn pinned_live_row_is_kept_however_old() {
        let mut pinned = row(5, "agi-lab", "theorem-83", 0, 900);
        pinned.pinned = true;
        let planned = plan_room(
            &[pinned],
            "agi-lab",
            Policy::default(),
            1_800_000_000,
        );
        assert_eq!(planned.keep, 1);
        assert_eq!(planned.purge_candidates, 0);
        assert_eq!(reason_tallies(&planned)[1], (Reason::Pinned, 1));
    }

    #[test]
    fn parse_posted_at_accepts_stored_forms() {
        assert_eq!(parse_posted_at("1800000000"), Some(1_800_000_000));
        // 2026-12-30 00:00:00 UTC.
        assert_eq!(parse_posted_at("2026-12-30 00:00:00"), Some(1_798_588_800));
        assert_eq!(
            parse_posted_at("2026-12-30T12:00:00Z"),
            Some(1_798_588_800 + 43_200)
        );
        assert_eq!(parse_posted_at("2026-12-30"), Some(1_798_588_800));
    }

    #[test]
    fn parse_posted_at_refuses_garbage() {
        assert_eq!(parse_posted_at(""), None);
        assert_eq!(parse_posted_at("not a date"), None);
        assert_eq!(parse_posted_at("2026-13-40 00:00:00"), None);
        assert_eq!(parse_posted_at("2026-12-30 99:00:00"), None);
    }
}

/// UTC ninety-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 15 for 22:30.
/// Ninety divides 1440 exactly (16 buckets), so no partial
/// final bucket. Unknown age lands in bucket 16, stays protected.
pub fn ninety_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 16;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 5400) as usize
}

/// One UTC ninety-minute-of-day's rows split by current
/// fate, protected share named, mirroring seventy-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NinetyMinuteOfDayRow {
    pub ninety_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl NinetyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC ninety-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NinetyMinutesOfDay {
    pub rows: Vec<NinetyMinuteOfDayRow>,
}

impl NinetyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(NinetyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(NinetyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Ninety-minute with most cold rows; ties keep earliest.
    pub fn coldest_ninety_minute(&self) -> Option<&NinetyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&NinetyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention ninety-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_ninety_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.ninety_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention ninety-minutes-of-day: {} messages by UTC ninety-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC ninety-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn ninety_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> NinetyMinutesOfDay {
    let mut out: Vec<NinetyMinuteOfDayRow> = (0..=16)
        .map(|i| NinetyMinuteOfDayRow {
            ninety_minute: if i == 16 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = ninety_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    NinetyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod ninety_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn ninety_minutes_of_day_split_by_utc_ninety_minute_and_fate() {
        assert_eq!(ninety_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(ninety_minute_of_day(Some(MONDAY + 89 * 60)), 0);
        assert_eq!(ninety_minute_of_day(Some(MONDAY + 90 * 60)), 1);
        assert_eq!(ninety_minute_of_day(Some(MONDAY + 22 * 3600 + 30 * 60)), 15);
        assert_eq!(ninety_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 15);
        assert_eq!(ninety_minute_of_day(None), 16);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 91 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 91 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = ninety_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 17);
        assert_eq!(judged.rows[0].ninety_minute, "000");
        assert_eq!(judged.rows[1].ninety_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[16].ninety_minute, "unknown");
        assert_eq!(judged.coldest_ninety_minute().map(|r| r.ninety_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC ninety-minute of day"));
    }
    #[test]
    fn empty_store_ninety_minutes_of_day_are_honest_zeroes() {
        let judged = ninety_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 17);
        assert!(judged.coldest_ninety_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC ninety-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 15 for 23:45.
/// Ninety-five does not divide 1440 (16 buckets, final
/// bucket is a partial 15 minutes: 23:45-23:59). Unknown age lands in bucket 16, stays protected.
pub fn ninety_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 16;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 5700) as usize
}

/// One UTC ninety-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring ninety-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NinetyFiveMinuteOfDayRow {
    pub ninety_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl NinetyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC ninety-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NinetyFiveMinutesOfDay {
    pub rows: Vec<NinetyFiveMinuteOfDayRow>,
}

impl NinetyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(NinetyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(NinetyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Ninety-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_ninety_five_minute(&self) -> Option<&NinetyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&NinetyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention ninety-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_ninety_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.ninety_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention ninety-five-minutes-of-day: {} messages by UTC ninety-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC ninety-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn ninety_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> NinetyFiveMinutesOfDay {
    let mut out: Vec<NinetyFiveMinuteOfDayRow> = (0..=16)
        .map(|i| NinetyFiveMinuteOfDayRow {
            ninety_five_minute: if i == 16 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = ninety_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    NinetyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod ninety_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn ninety_five_minutes_of_day_split_by_utc_ninety_five_minute_and_fate() {
        assert_eq!(ninety_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(ninety_five_minute_of_day(Some(MONDAY + 94 * 60)), 0);
        assert_eq!(ninety_five_minute_of_day(Some(MONDAY + 95 * 60)), 1);
        assert_eq!(ninety_five_minute_of_day(Some(MONDAY + 22 * 3600 + 30 * 60)), 14);
        assert_eq!(ninety_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 15);
        assert_eq!(ninety_five_minute_of_day(None), 16);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 96 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 96 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = ninety_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 17);
        assert_eq!(judged.rows[0].ninety_five_minute, "000");
        assert_eq!(judged.rows[1].ninety_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[16].ninety_five_minute, "unknown");
        assert_eq!(judged.coldest_ninety_five_minute().map(|r| r.ninety_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC ninety-five-minute of day"));
    }
    #[test]
    fn empty_store_ninety_five_minutes_of_day_are_honest_zeroes() {
        let judged = ninety_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 17);
        assert!(judged.coldest_ninety_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 14 for 23:20.
/// Hundred does not divide 1440 (15 buckets, final
/// bucket is a partial 40 minutes: 23:20-23:59). Unknown age lands in bucket 15, stays protected.
pub fn hundred_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 15;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 6000) as usize
}

/// One UTC hundred-minute-of-day's rows split by current
/// fate, protected share named, mirroring ninety-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredMinuteOfDayRow {
    pub hundred_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredMinutesOfDay {
    pub rows: Vec<HundredMinuteOfDayRow>,
}

impl HundredMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_minute(&self) -> Option<&HundredMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-minutes-of-day: {} messages by UTC hundred-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredMinutesOfDay {
    let mut out: Vec<HundredMinuteOfDayRow> = (0..=15)
        .map(|i| HundredMinuteOfDayRow {
            hundred_minute: if i == 15 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_minutes_of_day_split_by_utc_hundred_minute_and_fate() {
        assert_eq!(hundred_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_minute_of_day(Some(MONDAY + 99 * 60)), 0);
        assert_eq!(hundred_minute_of_day(Some(MONDAY + 100 * 60)), 1);
        assert_eq!(hundred_minute_of_day(Some(MONDAY + 23 * 3600 + 19 * 60)), 13);
        assert_eq!(hundred_minute_of_day(Some(MONDAY + 23 * 3600 + 20 * 60)), 14);
        assert_eq!(hundred_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 14);
        assert_eq!(hundred_minute_of_day(None), 15);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 101 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 101 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 16);
        assert_eq!(judged.rows[0].hundred_minute, "000");
        assert_eq!(judged.rows[1].hundred_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[15].hundred_minute, "unknown");
        assert_eq!(judged.coldest_hundred_minute().map(|r| r.hundred_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-minute of day"));
    }
    #[test]
    fn empty_store_hundred_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 16);
        assert!(judged.coldest_hundred_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 13 for 22:45.
/// Hundred-five does not divide 1440 (14 buckets, final
/// bucket is a partial 75 minutes: 22:45-23:59). Unknown age lands in bucket 14, stays protected.
pub fn hundred_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 14;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 6300) as usize
}

/// One UTC hundred-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredFiveMinuteOfDayRow {
    pub hundred_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredFiveMinutesOfDay {
    pub rows: Vec<HundredFiveMinuteOfDayRow>,
}

impl HundredFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_five_minute(&self) -> Option<&HundredFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-five-minutes-of-day: {} messages by UTC hundred-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredFiveMinutesOfDay {
    let mut out: Vec<HundredFiveMinuteOfDayRow> = (0..=14)
        .map(|i| HundredFiveMinuteOfDayRow {
            hundred_five_minute: if i == 14 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_five_minutes_of_day_split_by_utc_hundred_five_minute_and_fate() {
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY + 104 * 60)), 0);
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY + 105 * 60)), 1);
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY + 22 * 3600 + 44 * 60)), 12);
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY + 22 * 3600 + 45 * 60)), 13);
        assert_eq!(hundred_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 13);
        assert_eq!(hundred_five_minute_of_day(None), 14);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 106 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 106 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 15);
        assert_eq!(judged.rows[0].hundred_five_minute, "000");
        assert_eq!(judged.rows[1].hundred_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[14].hundred_five_minute, "unknown");
        assert_eq!(judged.coldest_hundred_five_minute().map(|r| r.hundred_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-five-minute of day"));
    }
    #[test]
    fn empty_store_hundred_five_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 15);
        assert!(judged.coldest_hundred_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-ten-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 13 for 23:50.
/// Hundred-ten does not divide 1440 (14 buckets, final
/// bucket is a partial 10 minutes: 23:50-23:59). Unknown age lands in bucket 14, stays protected.
pub fn hundred_ten_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 14;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 6600) as usize
}

/// One UTC hundred-ten-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTenMinuteOfDayRow {
    pub hundred_ten_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredTenMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-ten-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTenMinutesOfDay {
    pub rows: Vec<HundredTenMinuteOfDayRow>,
}

impl HundredTenMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredTenMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredTenMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-ten-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_ten_minute(&self) -> Option<&HundredTenMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredTenMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-ten-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_ten_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_ten_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-ten-minutes-of-day: {} messages by UTC hundred-ten-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-ten-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_ten_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredTenMinutesOfDay {
    let mut out: Vec<HundredTenMinuteOfDayRow> = (0..=14)
        .map(|i| HundredTenMinuteOfDayRow {
            hundred_ten_minute: if i == 14 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_ten_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredTenMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_ten_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_ten_minutes_of_day_split_by_utc_hundred_ten_minute_and_fate() {
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY + 109 * 60)), 0);
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY + 110 * 60)), 1);
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY + 23 * 3600 + 49 * 60)), 12);
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY + 23 * 3600 + 50 * 60)), 13);
        assert_eq!(hundred_ten_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 13);
        assert_eq!(hundred_ten_minute_of_day(None), 14);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 111 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 111 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_ten_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 15);
        assert_eq!(judged.rows[0].hundred_ten_minute, "000");
        assert_eq!(judged.rows[1].hundred_ten_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[14].hundred_ten_minute, "unknown");
        assert_eq!(judged.coldest_hundred_ten_minute().map(|r| r.hundred_ten_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-ten-minute of day"));
    }
    #[test]
    fn empty_store_hundred_ten_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_ten_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 15);
        assert!(judged.coldest_hundred_ten_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-fifteen-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 12 for 23:00.
/// Hundred-fifteen does not divide 1440 (13 buckets, final
/// bucket is a partial 60 minutes: 23:00-23:59). Unknown age lands in bucket 13, stays protected.
pub fn hundred_fifteen_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 13;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 6900) as usize
}

/// One UTC hundred-fifteen-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-ten-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredFifteenMinuteOfDayRow {
    pub hundred_fifteen_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredFifteenMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-fifteen-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredFifteenMinutesOfDay {
    pub rows: Vec<HundredFifteenMinuteOfDayRow>,
}

impl HundredFifteenMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredFifteenMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredFifteenMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-fifteen-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_fifteen_minute(&self) -> Option<&HundredFifteenMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredFifteenMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-fifteen-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_fifteen_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_fifteen_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-fifteen-minutes-of-day: {} messages by UTC hundred-fifteen-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-fifteen-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_fifteen_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredFifteenMinutesOfDay {
    let mut out: Vec<HundredFifteenMinuteOfDayRow> = (0..=13)
        .map(|i| HundredFifteenMinuteOfDayRow {
            hundred_fifteen_minute: if i == 13 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_fifteen_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredFifteenMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_fifteen_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_fifteen_minutes_of_day_split_by_utc_hundred_fifteen_minute_and_fate() {
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY + 114 * 60)), 0);
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY + 115 * 60)), 1);
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY + 22 * 3600 + 59 * 60)), 11);
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY + 23 * 3600)), 12);
        assert_eq!(hundred_fifteen_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 12);
        assert_eq!(hundred_fifteen_minute_of_day(None), 13);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 116 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 116 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_fifteen_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 14);
        assert_eq!(judged.rows[0].hundred_fifteen_minute, "000");
        assert_eq!(judged.rows[1].hundred_fifteen_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[13].hundred_fifteen_minute, "unknown");
        assert_eq!(judged.coldest_hundred_fifteen_minute().map(|r| r.hundred_fifteen_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-fifteen-minute of day"));
    }
    #[test]
    fn empty_store_hundred_fifteen_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_fifteen_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 14);
        assert!(judged.coldest_hundred_fifteen_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-twenty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 11 for 22:00.
/// Hundred-twenty divides 1440 exactly (12 buckets, no partial
/// bucket). Unknown age lands in bucket 12, stays protected.
pub fn hundred_twenty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 12;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 7200) as usize
}

/// One UTC hundred-twenty-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-fifteen-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTwentyMinuteOfDayRow {
    pub hundred_twenty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredTwentyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-twenty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTwentyMinutesOfDay {
    pub rows: Vec<HundredTwentyMinuteOfDayRow>,
}

impl HundredTwentyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredTwentyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredTwentyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-twenty-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_twenty_minute(&self) -> Option<&HundredTwentyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredTwentyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-twenty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_twenty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_twenty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-twenty-minutes-of-day: {} messages by UTC hundred-twenty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-twenty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_twenty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredTwentyMinutesOfDay {
    let mut out: Vec<HundredTwentyMinuteOfDayRow> = (0..=12)
        .map(|i| HundredTwentyMinuteOfDayRow {
            hundred_twenty_minute: if i == 12 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_twenty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredTwentyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_twenty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_twenty_minutes_of_day_split_by_utc_hundred_twenty_minute_and_fate() {
        assert_eq!(hundred_twenty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_twenty_minute_of_day(Some(MONDAY + 119 * 60)), 0);
        assert_eq!(hundred_twenty_minute_of_day(Some(MONDAY + 120 * 60)), 1);
        assert_eq!(hundred_twenty_minute_of_day(Some(MONDAY + 22 * 3600)), 11);
        assert_eq!(hundred_twenty_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 11);
        assert_eq!(hundred_twenty_minute_of_day(None), 12);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 121 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 121 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_twenty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 13);
        assert_eq!(judged.rows[0].hundred_twenty_minute, "000");
        assert_eq!(judged.rows[1].hundred_twenty_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[12].hundred_twenty_minute, "unknown");
        assert_eq!(judged.coldest_hundred_twenty_minute().map(|r| r.hundred_twenty_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-twenty-minute of day"));
    }
    #[test]
    fn empty_store_hundred_twenty_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_twenty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 13);
        assert!(judged.coldest_hundred_twenty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-twenty-five-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 11 for 22:55.
/// Hundred-twenty-five does not divide 1440 (12 buckets, final partial 65m,
/// bucket). Unknown age lands in bucket 12, stays protected.
pub fn hundred_twenty_five_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 12;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 7500) as usize
}

/// One UTC hundred-twenty-five-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-fifteen-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTwentyFiveMinuteOfDayRow {
    pub hundred_twenty_five_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredTwentyFiveMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-twenty-five-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredTwentyFiveMinutesOfDay {
    pub rows: Vec<HundredTwentyFiveMinuteOfDayRow>,
}

impl HundredTwentyFiveMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredTwentyFiveMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredTwentyFiveMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-twenty-five-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_twenty_five_minute(&self) -> Option<&HundredTwentyFiveMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredTwentyFiveMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-twenty-five-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_twenty_five_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_twenty_five_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-twenty-five-minutes-of-day: {} messages by UTC hundred-twenty-five-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-twenty-five-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_twenty_five_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredTwentyFiveMinutesOfDay {
    let mut out: Vec<HundredTwentyFiveMinuteOfDayRow> = (0..=12)
        .map(|i| HundredTwentyFiveMinuteOfDayRow {
            hundred_twenty_five_minute: if i == 12 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_twenty_five_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredTwentyFiveMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_twenty_five_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_twenty_five_minutes_of_day_split_by_utc_hundred_twenty_five_minute_and_fate() {
        assert_eq!(hundred_twenty_five_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_twenty_five_minute_of_day(Some(MONDAY + 124 * 60)), 0);
        assert_eq!(hundred_twenty_five_minute_of_day(Some(MONDAY + 125 * 60)), 1);
        assert_eq!(hundred_twenty_five_minute_of_day(Some(MONDAY + 22 * 3600)), 10);
        assert_eq!(hundred_twenty_five_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 11);
        assert_eq!(hundred_twenty_five_minute_of_day(None), 12);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 126 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 126 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_twenty_five_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 13);
        assert_eq!(judged.rows[0].hundred_twenty_five_minute, "000");
        assert_eq!(judged.rows[1].hundred_twenty_five_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[12].hundred_twenty_five_minute, "unknown");
        assert_eq!(judged.coldest_hundred_twenty_five_minute().map(|r| r.hundred_twenty_five_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-twenty-five-minute of day"));
    }
    #[test]
    fn empty_store_hundred_twenty_five_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_twenty_five_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 13);
        assert!(judged.coldest_hundred_twenty_five_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}

/// UTC hundred-thirty-minute-of-day index for a posted-at
/// timestamp, 0 for 00:00 through 11 for 23:50.
/// Hundred-thirty does not divide 1440 (12 buckets, final partial 10m,
/// bucket). Unknown age lands in bucket 12, stays protected.
pub fn hundred_thirty_minute_of_day(posted_at_secs: Option<i64>) -> usize {
    let Some(secs) = posted_at_secs else {
        return 12;
    };
    (secs.rem_euclid(SECS_PER_DAY) / 7800) as usize
}

/// One UTC hundred-thirty-minute-of-day's rows split by current
/// fate, protected share named, mirroring hundred-twenty-five-minutes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredThirtyMinuteOfDayRow {
    pub hundred_thirty_minute: String,
    pub keep: usize,
    pub archive: usize,
    pub purge_candidates: usize,
    pub protected: usize,
}

impl HundredThirtyMinuteOfDayRow {
    pub fn total(&self) -> usize {
        self.keep + self.archive + self.purge_candidates
    }
    pub fn cold(&self) -> usize {
        self.archive + self.purge_candidates
    }
    pub fn cold_permille(&self) -> usize {
        if self.total() == 0 { 0 } else { self.cold() * 1000 / self.total() }
    }
}

/// The store split by UTC hundred-thirty-minute of day under the
/// live policy. Fixed 000-first order, unknown last.
/// Counts only, deletes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HundredThirtyMinutesOfDay {
    pub rows: Vec<HundredThirtyMinuteOfDayRow>,
}

impl HundredThirtyMinutesOfDay {
    pub fn total(&self) -> usize { self.rows.iter().map(HundredThirtyMinuteOfDayRow::total).sum() }
    pub fn cold(&self) -> usize { self.rows.iter().map(HundredThirtyMinuteOfDayRow::cold).sum() }
    pub fn protected(&self) -> usize { self.rows.iter().map(|r| r.protected).sum() }
    /// Hundred-thirty-minute with most cold rows; ties keep earliest.
    pub fn coldest_hundred_thirty_minute(&self) -> Option<&HundredThirtyMinuteOfDayRow> {
        self.rows.iter().filter(|r| r.cold() > 0)
            .fold(None, |best: Option<&HundredThirtyMinuteOfDayRow>, row| match best {
                Some(current) if current.cold() >= row.cold() => Some(current),
                _ => Some(row),
            })
    }
    pub fn summary_line(&self) -> String {
        if self.total() == 0 {
            return "retention hundred-thirty-minutes-of-day: store is empty".to_string();
        }
        let coldest = self.coldest_hundred_thirty_minute()
            .map(|r| format!("; coldest {} (UTC) with {} cold", r.hundred_thirty_minute, r.cold()))
            .unwrap_or_default();
        format!(
            "retention hundred-thirty-minutes-of-day: {} messages by UTC hundred-thirty-minute of day, {} protected, {} cold{}",
            self.total(), self.protected(), self.cold(), coldest
        )
    }
}

/// Bucket every live row by UTC hundred-thirty-minute of day and
/// fate. Pure, fixed 000-first order, unknown last.
pub fn hundred_thirty_minutes_of_day(rows: &[LiveRow], policy: Policy, now_secs: i64) -> HundredThirtyMinutesOfDay {
    let mut out: Vec<HundredThirtyMinuteOfDayRow> = (0..=12)
        .map(|i| HundredThirtyMinuteOfDayRow {
            hundred_thirty_minute: if i == 12 { "unknown".to_string() } else { format!("{:03}", i) },
            keep: 0, archive: 0, purge_candidates: 0, protected: 0,
        }).collect();
    for row in rows {
        let facts = MessageFacts {
            id: row.id,
            author: author_for(&row.agent_name),
            pinned: row.pinned,
            reply_count: row.reply_count,
            posted_at_secs: row.posted_at_secs,
        };
        let (fate, reason) = judge(&facts, policy, now_secs);
        let index = hundred_thirty_minute_of_day(row.posted_at_secs);
        match fate {
            Fate::Keep => out[index].keep += 1,
            Fate::Archive => out[index].archive += 1,
            Fate::PurgeCandidate => out[index].purge_candidates += 1,
        }
        if matches!(reason, Reason::OwnerAuthored | Reason::Pinned | Reason::HasReplies | Reason::AgeUnknown) {
            out[index].protected += 1;
        }
    }
    HundredThirtyMinutesOfDay { rows: out }
}

#[cfg(test)]
mod hundred_thirty_minute_of_day_tests {
    use super::*;
    const MONDAY: i64 = 1_704_067_200;
    const NOW: i64 = MONDAY + 800 * SECS_PER_DAY;
    fn row(id: i64, agent: &str, posted_at_secs: Option<i64>) -> LiveRow {
        LiveRow { id, room: "rewrite-lab".to_string(), agent_name: agent.to_string(),
            pinned: false, reply_count: 0, posted_at_secs }
    }
    #[test]
    fn hundred_thirty_minutes_of_day_split_by_utc_hundred_thirty_minute_and_fate() {
        assert_eq!(hundred_thirty_minute_of_day(Some(MONDAY)), 0);
        assert_eq!(hundred_thirty_minute_of_day(Some(MONDAY + 129 * 60)), 0);
        assert_eq!(hundred_thirty_minute_of_day(Some(MONDAY + 130 * 60)), 1);
        assert_eq!(hundred_thirty_minute_of_day(Some(MONDAY + 22 * 3600)), 10);
        assert_eq!(hundred_thirty_minute_of_day(Some(MONDAY + 23 * 3600 + 59 * 60)), 11);
        assert_eq!(hundred_thirty_minute_of_day(None), 12);
        let rows = [
            row(1, "you", Some(MONDAY)),
            row(2, "brainGAS-api", Some(MONDAY + 131 * 60)),
            row(3, "brainGAS-qa", Some(MONDAY + 131 * 60 + 30)),
            row(4, "brainGAS-db", None),
        ];
        let judged = hundred_thirty_minutes_of_day(&rows, Policy::default(), NOW);
        assert_eq!(judged.total(), 4);
        assert_eq!(judged.protected(), 2);
        assert_eq!(judged.cold(), 2);
        assert_eq!(judged.rows.len(), 13);
        assert_eq!(judged.rows[0].hundred_thirty_minute, "000");
        assert_eq!(judged.rows[1].hundred_thirty_minute, "001");
        assert_eq!(judged.rows[1].purge_candidates, 2);
        assert_eq!(judged.rows[1].cold_permille(), 1000);
        assert_eq!(judged.rows[12].hundred_thirty_minute, "unknown");
        assert_eq!(judged.coldest_hundred_thirty_minute().map(|r| r.hundred_thirty_minute.as_str()), Some("001"));
        assert!(judged.summary_line().contains("4 messages by UTC hundred-thirty-minute of day"));
    }
    #[test]
    fn empty_store_hundred_thirty_minutes_of_day_are_honest_zeroes() {
        let judged = hundred_thirty_minutes_of_day(&[], Policy::default(), NOW);
        assert_eq!(judged.total(), 0);
        assert_eq!(judged.rows.len(), 13);
        assert!(judged.coldest_hundred_thirty_minute().is_none());
        assert!(judged.summary_line().contains("store is empty"));
    }
}
