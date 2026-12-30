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
}
