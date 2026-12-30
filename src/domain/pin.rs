//! Pinned-message rules: what the owner pinned, in what order
//! it is shown, and how much of it is shown.
//!
//! Pins live in the message store (migration 000002, `pinned`
//! boolean default false) and retention already keeps pinned
//! rows forever. This module is the read-side contract for
//! surfacing them: newest pin first (the owner's latest
//! decision is the one they are looking for), a hard cap so
//! a pin-everything accident cannot flood the dashboard, and
//! a capped single-line preview so a pinned wall of text
//! stays a pointer, not a second transcript. Pure rules,
//! unit-tested without a database; the handler only loads
//! rows and renders what this module decides.

/// Hard cap on pinned rows returned in one listing. The
/// owner pins decisions, not transcripts; past this many
/// the listing reports truncation instead of growing.
pub const PIN_LIST_CAP: usize = 100;

/// Cap on the preview of one pinned body, in characters.
/// Enough to recognise the decision, never the whole body.
pub const PIN_PREVIEW_CHARS: usize = 160;

/// One pinned row reduced to listing facts. Body text is
/// carried only as far as the preview rule; callers pass
/// the stored body and this module decides what is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedRow {
    pub id: i64,
    pub room: String,
    pub agent_name: String,
    pub body: String,
    pub posted_at_secs: i64,
}

/// The judged listing: capped rows newest-first, plus the
/// honest totals so truncation is never silent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinListing {
    pub rows: Vec<PinnedRow>,
    pub total_pinned: usize,
    pub truncated: bool,
}

impl PinListing {
    /// One-line summary for the dashboard header.
    pub fn summary_line(&self) -> String {
        if self.total_pinned == 0 {
            return "no pinned messages".to_string();
        }
        if self.truncated {
            return format!(
                "{} pinned messages, showing newest {}",
                self.total_pinned,
                self.rows.len()
            );
        }
        format!("{} pinned messages", self.total_pinned)
    }

    /// Distinct rooms holding pins, in first-appearance
    /// (newest-first) order — where the owner's kept
    /// decisions actually live.
    pub fn rooms_with_pins(&self) -> Vec<String> {
        let mut rooms: Vec<String> = Vec::new();
        for row in &self.rows {
            if !rooms.contains(&row.room) {
                rooms.push(row.room.clone());
            }
        }
        rooms
    }
}

/// Judge a listing from pinned rows in any order: sort
/// newest first (id breaks ties, ids are monotonic), cap
/// at [`PIN_LIST_CAP`], and report the true total.
pub fn listing(mut rows: Vec<PinnedRow>) -> PinListing {
    rows.sort_by(|a, b| {
        b.posted_at_secs
            .cmp(&a.posted_at_secs)
            .then_with(|| b.id.cmp(&a.id))
    });
    let total_pinned = rows.len();
    let truncated = total_pinned > PIN_LIST_CAP;
    rows.truncate(PIN_LIST_CAP);
    PinListing {
        rows,
        total_pinned,
        truncated,
    }
}

/// Single-line capped preview of a pinned body: whitespace
/// runs collapse to one space, ends trim, and anything past
/// [`PIN_PREVIEW_CHARS`] characters ends with an ellipsis.
/// Character-counted, never byte-sliced, so Bangla text
/// cannot be cut mid-character.
pub fn preview(body: &str) -> String {
    let mut flat = String::new();
    let mut last_was_space = true;
    for ch in body.chars() {
        if ch.is_whitespace() {
            if !last_was_space {
                flat.push(' ');
                last_was_space = true;
            }
        } else {
            flat.push(ch);
            last_was_space = false;
        }
    }
    let flat = flat.trim_end();
    if flat.chars().count() <= PIN_PREVIEW_CHARS {
        return flat.to_string();
    }
    let kept: String = flat.chars().take(PIN_PREVIEW_CHARS).collect();
    format!("{}…", kept.trim_end())
}

/// Counts over a pinned set: where the owner's kept
/// decisions live, who wrote them, and the id span.
/// Sorted by count descending, then name, so the dashboard
/// order is stable between reads of the same store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinCounts {
    pub total: usize,
    pub by_room: Vec<(String, usize)>,
    pub by_agent: Vec<(String, usize)>,
    pub newest_id: Option<i64>,
    pub oldest_id: Option<i64>,
}

fn tally<'a>(keys: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for key in keys {
        if let Some(entry) = counts.iter_mut().find(|(name, _)| name == key) {
            entry.1 += 1;
        } else {
            counts.push((key.to_string(), 1));
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// Judge counts from pinned rows in any order. Empty agent
/// names (a row whose agent left the roster) tally under
/// "unknown" instead of vanishing from the totals.
pub fn counts(rows: &[PinnedRow]) -> PinCounts {
    PinCounts {
        total: rows.len(),
        by_room: tally(rows.iter().map(|r| r.room.as_str())),
        by_agent: tally(rows.iter().map(|r| {
            if r.agent_name.is_empty() {
                "unknown"
            } else {
                r.agent_name.as_str()
            }
        })),
        newest_id: rows.iter().map(|r| r.id).max(),
        oldest_id: rows.iter().map(|r| r.id).min(),
    }
}

impl PinCounts {
    /// One-line counts summary for the mega dashboard:
    /// total plus the room holding the most pins.
    pub fn summary_line(&self) -> String {
        match self.by_room.first() {
            None => "no pinned messages".to_string(),
            Some((room, _)) if self.by_room.len() == 1 => {
                format!("{} pinned, all in {}", self.total, room)
            }
            Some((room, count)) => format!(
                "{} pinned across {} rooms, most in {} ({})",
                self.total,
                self.by_room.len(),
                room,
                count
            ),
        }
    }
}

/// Age bucket for a pin, judged against `now_secs`.
/// Unknown age (posted_at_secs <= 0, the store could not
/// date the row) is its own bucket, never "fresh".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAge {
    Unknown,
    Today,
    ThisWeek,
    ThisMonth,
    Older,
}

impl PinAge {
    pub fn label(self) -> &'static str {
        match self {
            PinAge::Unknown => "unknown_age",
            PinAge::Today => "today",
            PinAge::ThisWeek => "this_week",
            PinAge::ThisMonth => "this_month",
            PinAge::Older => "older",
        }
    }
}

pub const DAY_SECS: i64 = 86_400;

pub fn age_bucket(posted_at_secs: i64, now_secs: i64) -> PinAge {
    if posted_at_secs <= 0 || now_secs <= 0 {
        return PinAge::Unknown;
    }
    let age = now_secs.saturating_sub(posted_at_secs);
    if age < DAY_SECS {
        PinAge::Today
    } else if age < 7 * DAY_SECS {
        PinAge::ThisWeek
    } else if age < 30 * DAY_SECS {
        PinAge::ThisMonth
    } else {
        PinAge::Older
    }
}

/// Age tally in fixed bucket order, zero buckets kept so
/// the dashboard shape never changes between reads.
pub fn age_counts(rows: &[PinnedRow], now_secs: i64) -> Vec<(&'static str, usize)> {
    let order = [
        PinAge::Today,
        PinAge::ThisWeek,
        PinAge::ThisMonth,
        PinAge::Older,
        PinAge::Unknown,
    ];
    order
        .iter()
        .map(|bucket| {
            (
                bucket.label(),
                rows.iter()
                    .filter(|r| age_bucket(r.posted_at_secs, now_secs) == *bucket)
                    .count(),
            )
        })
        .collect()
}

/// A filter over pinned rows: room and agent match exactly
/// (case-insensitive), query is a case-insensitive substring
/// of the body. Empty fields match everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinFilter {
    pub room: String,
    pub agent: String,
    pub query: String,
}

impl PinFilter {
    pub fn is_empty(&self) -> bool {
        self.room.is_empty() && self.agent.is_empty() && self.query.is_empty()
    }

    pub fn matches(&self, row: &PinnedRow) -> bool {
        if !self.room.is_empty() && !row.room.eq_ignore_ascii_case(&self.room) {
            return false;
        }
        if !self.agent.is_empty() && !row.agent_name.eq_ignore_ascii_case(&self.agent) {
            return false;
        }
        if !self.query.is_empty()
            && !row
                .body
                .to_lowercase()
                .contains(&self.query.to_lowercase())
        {
            return false;
        }
        true
    }
}

/// Filter then judge a listing, so cap/truncation honesty
/// applies to the filtered set the owner actually asked for.
pub fn filtered_listing(rows: Vec<PinnedRow>, filter: &PinFilter) -> PinListing {
    listing(rows.into_iter().filter(|r| filter.matches(r)).collect())
}

/// One page of a judged listing, with honest navigation
/// facts. Offset past the end is an empty page, not an
/// error; limit clamps to 1..=PIN_LIST_CAP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinPage {
    pub rows: Vec<PinnedRow>,
    pub offset: usize,
    pub limit: usize,
    pub total: usize,
    pub has_more: bool,
    pub next_offset: Option<usize>,
}

pub fn page(listing: &PinListing, offset: usize, limit: usize) -> PinPage {
    let limit = limit.clamp(1, PIN_LIST_CAP);
    let rows: Vec<PinnedRow> = listing
        .rows
        .iter()
        .skip(offset)
        .take(limit)
        .cloned()
        .collect();
    let consumed = offset.saturating_add(rows.len());
    let has_more = consumed < listing.rows.len();
    PinPage {
        rows,
        offset,
        limit,
        total: listing.total_pinned,
        has_more,
        next_offset: if has_more { Some(consumed) } else { None },
    }
}

/// What the owner asked the pin column to become. `Toggle`
/// is the one-tap surface; explicit `Pin`/`Unpin` are the
/// idempotent forms a retry can safely repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAction {
    Pin,
    Unpin,
    Toggle,
}

impl PinAction {
    /// Parse the wire word, case-insensitive and trimmed.
    /// Empty means toggle (the bare POST); anything else is
    /// refused rather than guessed, so a typo never unpins
    /// a kept decision by accident.
    pub fn parse(raw: &str) -> Option<PinAction> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "toggle" => Some(PinAction::Toggle),
            "pin" | "pinned" => Some(PinAction::Pin),
            "unpin" | "unpinned" => Some(PinAction::Unpin),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            PinAction::Pin => "pin",
            PinAction::Unpin => "unpin",
            PinAction::Toggle => "toggle",
        }
    }

    /// The pin state this action wants, given the current one.
    pub fn target(&self, currently_pinned: bool) -> bool {
        match self {
            PinAction::Pin => true,
            PinAction::Unpin => false,
            PinAction::Toggle => !currently_pinned,
        }
    }
}

/// The judged write: whether the store must change at all.
/// A no-op (pinning a pinned row) is success with
/// `changed: false`, never an error and never a rewrite,
/// so retention and ordering see no phantom update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinDecision {
    pub message_id: i64,
    pub action: PinAction,
    pub was_pinned: bool,
    pub pinned: bool,
    pub changed: bool,
}

impl PinDecision {
    pub fn summary_line(&self) -> String {
        match (self.changed, self.pinned) {
            (true, true) => format!("message {} pinned", self.message_id),
            (true, false) => format!("message {} unpinned", self.message_id),
            (false, true) => format!("message {} already pinned", self.message_id),
            (false, false) => format!("message {} already unpinned", self.message_id),
        }
    }

    /// Retention consequence in one word: pinned rows are
    /// kept forever, unpinned rows return to normal ageing.
    pub fn retention_label(&self) -> &'static str {
        if self.pinned { "keep" } else { "age_normally" }
    }
}

/// Judge one pin write. Message ids are store ids, so zero
/// and negative ids are refused before any row is read;
/// the handler maps `None` to a 422, not a 404, because the
/// request itself is malformed rather than missing.
pub fn decide_write(
    message_id: i64,
    currently_pinned: bool,
    action: PinAction,
) -> Option<PinDecision> {
    if message_id <= 0 {
        return None;
    }
    let pinned = action.target(currently_pinned);
    Some(PinDecision {
        message_id,
        action,
        was_pinned: currently_pinned,
        pinned,
        changed: pinned != currently_pinned,
    })
}

/// Tally a batch of judged writes for the mega digest:
/// how many rows actually changed versus honest no-ops.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PinWriteTally {
    pub total: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub now_pinned: usize,
    pub now_unpinned: usize,
}

impl PinWriteTally {
    pub fn summary_line(&self) -> String {
        if self.total == 0 {
            return "no pin writes".to_string();
        }
        format!(
            "{} pin writes, {} changed, {} already in state",
            self.total, self.changed, self.unchanged
        )
    }
}

/// Pinned total after one judged write, from the total
/// counted before it. The dashboard shows this number
/// straight from the write response, so it must be judged
/// here, not guessed client-side: only a changed write
/// moves the total, by exactly one, and an unpin can
/// never drive it below zero even if the before-count
/// was stale.
pub fn total_after_write(total_before: usize, decision: &PinDecision) -> usize {
    if !decision.changed {
        return total_before;
    }
    if decision.pinned {
        total_before.saturating_add(1)
    } else {
        total_before.saturating_sub(1)
    }
}

pub fn tally_writes(decisions: &[PinDecision]) -> PinWriteTally {
    let mut tally = PinWriteTally {
        total: decisions.len(),
        ..Default::default()
    };
    for decision in decisions {
        if decision.changed {
            tally.changed += 1;
        } else {
            tally.unchanged += 1;
        }
        if decision.pinned {
            tally.now_pinned += 1;
        } else {
            tally.now_unpinned += 1;
        }
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, room: &str, posted_at_secs: i64) -> PinnedRow {
        PinnedRow {
            id,
            room: room.to_string(),
            agent_name: "theorem-85".to_string(),
            body: format!("decision {id}"),
            posted_at_secs,
        }
    }

    #[test]
    fn empty_listing_is_honest() {
        let judged = listing(vec![]);
        assert_eq!(judged.total_pinned, 0);
        assert!(!judged.truncated);
        assert_eq!(judged.summary_line(), "no pinned messages");
        assert!(judged.rooms_with_pins().is_empty());
    }

    #[test]
    fn newest_first_with_id_tiebreak() {
        let judged = listing(vec![
            row(1, "agi-lab", 100),
            row(3, "agi-lab", 200),
            row(2, "upgrade-lab", 200),
        ]);
        let ids: Vec<i64> = judged.rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![3, 2, 1]);
        assert_eq!(judged.summary_line(), "3 pinned messages");
        assert_eq!(
            judged.rooms_with_pins(),
            vec!["agi-lab".to_string(), "upgrade-lab".to_string()]
        );
    }

    #[test]
    fn cap_truncates_and_says_so() {
        let rows: Vec<PinnedRow> = (0..(PIN_LIST_CAP as i64 + 5))
            .map(|i| row(i, "agi-lab", i))
            .collect();
        let judged = listing(rows);
        assert_eq!(judged.rows.len(), PIN_LIST_CAP);
        assert_eq!(judged.total_pinned, PIN_LIST_CAP + 5);
        assert!(judged.truncated);
        assert!(judged.summary_line().contains("showing newest"));
        // Newest survives the cap, oldest falls off.
        assert_eq!(judged.rows[0].id, PIN_LIST_CAP as i64 + 4);
    }

    #[test]
    fn preview_collapses_and_caps() {
        assert_eq!(preview("  ship   it\n\nnow  "), "ship it now");
        let long = "x".repeat(PIN_PREVIEW_CHARS + 40);
        let shown = preview(&long);
        assert_eq!(shown.chars().count(), PIN_PREVIEW_CHARS + 1);
        assert!(shown.ends_with('…'));
    }

    #[test]
    fn preview_never_splits_bangla() {
        let body = "সিদ্ধান্ত ".repeat(60);
        let shown = preview(&body);
        assert!(shown.chars().count() <= PIN_PREVIEW_CHARS + 1);
        assert!(shown.starts_with("সিদ্ধান্ত"));
    }

    #[test]
    fn counts_tally_rooms_agents_and_span() {
        let mut anon = row(4, "agi-lab", 400);
        anon.agent_name = String::new();
        let judged = counts(&[
            row(1, "agi-lab", 100),
            row(2, "upgrade-lab", 200),
            row(3, "agi-lab", 300),
            anon,
        ]);
        assert_eq!(judged.total, 4);
        assert_eq!(
            judged.by_room,
            vec![("agi-lab".to_string(), 3), ("upgrade-lab".to_string(), 1)]
        );
        assert_eq!(judged.by_agent[0], ("theorem-85".to_string(), 3));
        assert_eq!(judged.by_agent[1], ("unknown".to_string(), 1));
        assert_eq!(judged.newest_id, Some(4));
        assert_eq!(judged.oldest_id, Some(1));
        assert!(judged.summary_line().contains("most in agi-lab (3)"));
        assert_eq!(counts(&[]).summary_line(), "no pinned messages");
    }

    #[test]
    fn age_buckets_are_honest_about_unknown() {
        let now = 100 * DAY_SECS;
        assert_eq!(age_bucket(0, now), PinAge::Unknown);
        assert_eq!(age_bucket(now - 60, now), PinAge::Today);
        assert_eq!(age_bucket(now - 3 * DAY_SECS, now), PinAge::ThisWeek);
        assert_eq!(age_bucket(now - 20 * DAY_SECS, now), PinAge::ThisMonth);
        assert_eq!(age_bucket(now - 90 * DAY_SECS, now), PinAge::Older);
        let rows = vec![row(1, "agi-lab", now - 60), row(2, "agi-lab", 0)];
        let tally = age_counts(&rows, now);
        assert_eq!(tally.len(), 5);
        assert_eq!(tally[0], ("today", 1));
        assert_eq!(tally[4], ("unknown_age", 1));
    }

    #[test]
    fn filter_matches_room_agent_and_query() {
        let rows = vec![
            row(1, "agi-lab", 100),
            row(2, "upgrade-lab", 200),
            row(3, "agi-lab", 300),
        ];
        let by_room = PinFilter {
            room: "AGI-LAB".to_string(),
            ..Default::default()
        };
        assert_eq!(filtered_listing(rows.clone(), &by_room).total_pinned, 2);
        let by_query = PinFilter {
            query: "DECISION 2".to_string(),
            ..Default::default()
        };
        let hit = filtered_listing(rows.clone(), &by_query);
        assert_eq!(hit.rows.len(), 1);
        assert_eq!(hit.rows[0].id, 2);
        assert!(PinFilter::default().is_empty());
        assert_eq!(
            filtered_listing(rows, &PinFilter::default()).total_pinned,
            3
        );
    }

    #[test]
    fn page_navigation_is_honest() {
        let rows: Vec<PinnedRow> = (1..=5).map(|i| row(i, "agi-lab", i * 100)).collect();
        let judged = listing(rows);
        let first = page(&judged, 0, 2);
        assert_eq!(first.rows.len(), 2);
        assert!(first.has_more);
        assert_eq!(first.next_offset, Some(2));
        assert_eq!(first.total, 5);
        let last = page(&judged, 4, 2);
        assert_eq!(last.rows.len(), 1);
        assert!(!last.has_more);
        assert_eq!(last.next_offset, None);
        let past = page(&judged, 99, 2);
        assert!(past.rows.is_empty());
        assert!(!past.has_more);
        assert_eq!(page(&judged, 0, 0).limit, 1);
        assert_eq!(page(&judged, 0, 10_000).limit, PIN_LIST_CAP);
    }

    #[test]
    fn action_words_parse_strictly() {
        assert_eq!(PinAction::parse(""), Some(PinAction::Toggle));
        assert_eq!(PinAction::parse(" Toggle "), Some(PinAction::Toggle));
        assert_eq!(PinAction::parse("PIN"), Some(PinAction::Pin));
        assert_eq!(PinAction::parse("pinned"), Some(PinAction::Pin));
        assert_eq!(PinAction::parse("unpin"), Some(PinAction::Unpin));
        assert_eq!(PinAction::parse("unpinned"), Some(PinAction::Unpin));
        // A typo is refused, never guessed into an unpin.
        assert_eq!(PinAction::parse("unpim"), None);
        assert_eq!(PinAction::parse("delete"), None);
        assert_eq!(PinAction::Pin.label(), "pin");
        assert_eq!(PinAction::Unpin.label(), "unpin");
        assert_eq!(PinAction::Toggle.label(), "toggle");
    }

    #[test]
    fn write_decision_is_idempotent() {
        let pin_new = decide_write(7, false, PinAction::Pin).unwrap();
        assert!(pin_new.changed && pin_new.pinned && !pin_new.was_pinned);
        assert_eq!(pin_new.summary_line(), "message 7 pinned");
        assert_eq!(pin_new.retention_label(), "keep");

        let pin_again = decide_write(7, true, PinAction::Pin).unwrap();
        assert!(!pin_again.changed && pin_again.pinned);
        assert_eq!(pin_again.summary_line(), "message 7 already pinned");

        let unpin = decide_write(7, true, PinAction::Unpin).unwrap();
        assert!(unpin.changed && !unpin.pinned);
        assert_eq!(unpin.summary_line(), "message 7 unpinned");
        assert_eq!(unpin.retention_label(), "age_normally");

        let unpin_again = decide_write(7, false, PinAction::Unpin).unwrap();
        assert!(!unpin_again.changed && !unpin_again.pinned);
        assert_eq!(unpin_again.summary_line(), "message 7 already unpinned");

        // Toggle always changes, both ways.
        assert!(decide_write(7, false, PinAction::Toggle).unwrap().pinned);
        assert!(!decide_write(7, true, PinAction::Toggle).unwrap().pinned);
        assert!(decide_write(7, true, PinAction::Toggle).unwrap().changed);
    }

    #[test]
    fn write_refuses_nonpositive_ids() {
        assert_eq!(decide_write(0, false, PinAction::Pin), None);
        assert_eq!(decide_write(-3, true, PinAction::Unpin), None);
        assert!(decide_write(1, false, PinAction::Pin).is_some());
    }

    #[test]
    fn write_tally_counts_changes_and_noops() {
        let decisions = vec![
            decide_write(1, false, PinAction::Pin).unwrap(),
            decide_write(2, true, PinAction::Pin).unwrap(),
            decide_write(3, true, PinAction::Toggle).unwrap(),
        ];
        let tally = tally_writes(&decisions);
        assert_eq!(tally.total, 3);
        assert_eq!(tally.changed, 2);
        assert_eq!(tally.unchanged, 1);
        assert_eq!(tally.now_pinned, 2);
        assert_eq!(tally.now_unpinned, 1);
        assert!(tally.summary_line().contains("2 changed"));
        assert_eq!(tally_writes(&[]).summary_line(), "no pin writes");
    }

    #[test]
    fn total_after_write_moves_only_on_change() {
        let pin_new = decide_write(7, false, PinAction::Pin).unwrap();
        assert_eq!(total_after_write(3, &pin_new), 4);
        assert_eq!(total_after_write(0, &pin_new), 1);

        let pin_again = decide_write(7, true, PinAction::Pin).unwrap();
        assert_eq!(total_after_write(3, &pin_again), 3);

        let unpin = decide_write(7, true, PinAction::Unpin).unwrap();
        assert_eq!(total_after_write(3, &unpin), 2);
        // Stale before-count must not underflow the total.
        assert_eq!(total_after_write(0, &unpin), 0);

        let unpin_again = decide_write(7, false, PinAction::Unpin).unwrap();
        assert_eq!(total_after_write(3, &unpin_again), 3);

        let toggle_on = decide_write(7, false, PinAction::Toggle).unwrap();
        assert_eq!(total_after_write(3, &toggle_on), 4);
        let toggle_off = decide_write(7, true, PinAction::Toggle).unwrap();
        assert_eq!(total_after_write(3, &toggle_off), 2);
    }
}
