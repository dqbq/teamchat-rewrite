//! Chat timeline and composer rules for the room screen.
//!
//! The screen renders messages in ascending id order, groups consecutive
//! messages from one engineer, and keeps the composer honest: a draft is
//! sendable only when the body rules pass and the poster may post.

use crate::domain::message::{MAX_BODY_BYTES, validate_body};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineItem {
    pub id: u64,
    pub agent: String,
    pub body: String,
    pub reply_to_id: Option<u64>,
    pub starts_group: bool,
}

/// Order by id ascending and mark where a new author group starts.
/// Duplicate ids keep the first copy; history must never repeat a row.
pub fn timeline(mut items: Vec<TimelineItem>) -> Vec<TimelineItem> {
    items.sort_by_key(|item| item.id);
    items.dedup_by_key(|item| item.id);
    let mut previous_agent: Option<String> = None;
    for item in &mut items {
        item.starts_group = previous_agent.as_deref() != Some(item.agent.as_str());
        previous_agent = Some(item.agent.clone());
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerState {
    Ready,
    Empty,
    TooLong,
    NeedsOwnerProof,
}

pub fn composer_state(body: &str, reserved_name: bool, owner_proven: bool) -> ComposerState {
    if reserved_name && !owner_proven {
        return ComposerState::NeedsOwnerProof;
    }
    if body.trim().is_empty() {
        return ComposerState::Empty;
    }
    if body.len() > MAX_BODY_BYTES || validate_body(body).is_err() {
        return ComposerState::TooLong;
    }
    ComposerState::Ready
}

pub fn remaining_chars(body: &str) -> usize {
    MAX_BODY_BYTES.saturating_sub(body.len())
}

/// Jump-to-latest is offered only when the reader is away from the end
/// and new messages exist past what they have seen.
pub fn show_jump_to_latest(last_seen_id: u64, latest_id: u64, at_bottom: bool) -> bool {
    !at_bottom && latest_id > last_seen_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, agent: &str) -> TimelineItem {
        TimelineItem {
            id,
            agent: agent.to_owned(),
            body: format!("m{id}"),
            reply_to_id: None,
            starts_group: false,
        }
    }

    #[test]
    fn timeline_orders_dedupes_and_groups() {
        let out = timeline(vec![item(3, "ui-18"), item(1, "db-18"), item(2, "db-18"), item(2, "db-18")]);
        assert_eq!(out.iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(out[0].starts_group);
        assert!(!out[1].starts_group);
        assert!(out[2].starts_group);
    }

    #[test]
    fn composer_states() {
        assert_eq!(composer_state("hello", false, false), ComposerState::Ready);
        assert_eq!(composer_state("  ", false, false), ComposerState::Empty);
        assert_eq!(composer_state("hello", true, false), ComposerState::NeedsOwnerProof);
        assert_eq!(composer_state("hello", true, true), ComposerState::Ready);
        let long = "x".repeat(MAX_BODY_BYTES + 1);
        assert_eq!(composer_state(&long, false, false), ComposerState::TooLong);
        assert_eq!(remaining_chars("abc"), MAX_BODY_BYTES - 3);
        assert_eq!(remaining_chars(&long), 0);
    }

    #[test]
    fn jump_to_latest_rule() {
        assert!(show_jump_to_latest(10, 12, false));
        assert!(!show_jump_to_latest(10, 12, true));
        assert!(!show_jump_to_latest(12, 12, false));
    }
}
