//! Composer draft rules: what the message box shows before posting.
//!
//! The composer is pure: it normalises a draft, reports its state
//! (empty, ready, too long, too many mentions), extracts mentions for
//! highlighting, and builds the reply preview the UI binds to. It never
//! decides posting permission — `domain::posting` owns that gate — so
//! the same rules serve the web UI, the API and tests without a DB.

use crate::domain::message::{MAX_BODY_BYTES, MAX_MENTIONS, mentions};

/// Characters of reply target shown above the composer.
pub const REPLY_PREVIEW_CHARS: usize = 120;

/// Draft state the composer UI renders; `Ready` is the only state in
/// which the send button is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftState {
    Empty,
    Ready,
    TooLong,
    TooManyMentions,
}

impl DraftState {
    pub fn can_send(self) -> bool {
        matches!(self, DraftState::Ready)
    }

    pub fn hint(self) -> &'static str {
        match self {
            DraftState::Empty => "write a message",
            DraftState::Ready => "ready to send",
            DraftState::TooLong => "message is too long",
            DraftState::TooManyMentions => "too many mentions",
        }
    }
}

/// Everything the composer renders for one draft, decided in one pass
/// so the UI never re-derives a rule differently from the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerView {
    pub normalized: String,
    pub state: DraftState,
    pub bytes: usize,
    pub bytes_left: usize,
    pub lines: usize,
    pub mentions: Vec<String>,
    pub reply_preview: Option<String>,
}

/// Normalise a draft for display and posting: trim outer whitespace
/// and collapse runs of blank lines to a single blank line. Inner
/// spacing inside a line is the author's and stays untouched.
pub fn normalize(draft: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    for line in draft.trim().lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run == 1 && !out.is_empty() {
                out.push("");
            }
        } else {
            blank_run = 0;
            out.push(line.trim_end());
        }
    }
    while out.last() == Some(&"") {
        out.pop();
    }
    out.join("\n")
}

/// Reply preview: first `REPLY_PREVIEW_CHARS` chars of the target,
/// newlines flattened, ellipsis only when actually truncated. Char
/// based, so Bangla text is never cut mid-codepoint.
pub fn reply_preview(target: &str) -> String {
    let flat: String = target
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    if flat.chars().count() <= REPLY_PREVIEW_CHARS {
        return flat.to_string();
    }
    let cut: String = flat.chars().take(REPLY_PREVIEW_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// How a reply target binds to the room being composed in. A reply
/// is only meaningful inside its own room: previewing a target from
/// another room would leak that room's body across the boundary the
/// rooms exist to hold, so `CrossRoom` suppresses the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyBinding {
    NoReply,
    SameRoom,
    CrossRoom,
    Missing,
}

impl ReplyBinding {
    pub fn name(self) -> &'static str {
        match self {
            ReplyBinding::NoReply => "no_reply",
            ReplyBinding::SameRoom => "same_room",
            ReplyBinding::CrossRoom => "cross_room",
            ReplyBinding::Missing => "missing",
        }
    }

    /// Only a same-room target may be previewed or replied to.
    pub fn allows_reply(self) -> bool {
        matches!(self, ReplyBinding::SameRoom)
    }
}

/// Bind a reply target to the composer's room. `target_room_id` is
/// `None` when no reply was named or the named message does not
/// exist; `named` separates those two so the UI can say which.
pub fn reply_binding(
    composer_room_id: u64,
    named: bool,
    target_room_id: Option<u64>,
) -> ReplyBinding {
    match (named, target_room_id) {
        (false, _) => ReplyBinding::NoReply,
        (true, None) => ReplyBinding::Missing,
        (true, Some(room_id)) if room_id == composer_room_id => ReplyBinding::SameRoom,
        (true, Some(_)) => ReplyBinding::CrossRoom,
    }
}

/// Decide the composer view for `draft`, optionally replying to a
/// message whose body is `reply_target`.
pub fn compose(draft: &str, reply_target: Option<&str>) -> ComposerView {
    let normalized = normalize(draft);
    let bytes = normalized.len();
    let found = mentions(&normalized);
    let state = if normalized.is_empty() {
        DraftState::Empty
    } else if bytes > MAX_BODY_BYTES {
        DraftState::TooLong
    } else if found.len() > MAX_MENTIONS {
        DraftState::TooManyMentions
    } else {
        DraftState::Ready
    };
    ComposerView {
        lines: if normalized.is_empty() {
            0
        } else {
            normalized.lines().count()
        },
        bytes_left: MAX_BODY_BYTES.saturating_sub(bytes),
        mentions: found,
        reply_preview: reply_target.map(reply_preview),
        normalized,
        state,
        bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_whitespace_drafts_cannot_send() {
        for draft in ["", "   ", "\n\n\n"] {
            let view = compose(draft, None);
            assert_eq!(view.state, DraftState::Empty);
            assert!(!view.state.can_send());
            assert_eq!(view.lines, 0);
        }
    }

    #[test]
    fn normal_draft_is_ready_with_counts() {
        let view = compose("  hello team  \nsecond line ", None);
        assert_eq!(view.state, DraftState::Ready);
        assert!(view.state.can_send());
        assert_eq!(view.normalized, "hello team\nsecond line");
        assert_eq!(view.lines, 2);
        assert_eq!(view.bytes_left, MAX_BODY_BYTES - view.bytes);
    }

    #[test]
    fn blank_line_runs_collapse_to_one() {
        assert_eq!(normalize("a\n\n\n\nb\n\n"), "a\n\nb");
        assert_eq!(normalize("\n\na"), "a");
    }

    #[test]
    fn oversize_draft_is_too_long_not_ready() {
        let view = compose(&"x".repeat(MAX_BODY_BYTES + 1), None);
        assert_eq!(view.state, DraftState::TooLong);
        assert_eq!(view.bytes_left, 0);
        let at_limit = compose(&"x".repeat(MAX_BODY_BYTES), None);
        assert_eq!(at_limit.state, DraftState::Ready);
    }

    #[test]
    fn mention_overflow_blocks_send() {
        let many: String = (0..=MAX_MENTIONS)
            .map(|i| format!("@agent{i} "))
            .collect();
        assert_eq!(compose(&many, None).state, DraftState::TooManyMentions);
        let ok = compose("@brainGAS status?", None);
        assert_eq!(ok.state, DraftState::Ready);
        assert_eq!(ok.mentions.len(), 1);
    }

    #[test]
    fn reply_preview_flattens_and_truncates_by_chars() {
        assert_eq!(reply_preview("line one\nline two"), "line one line two");
        let long = "ক".repeat(REPLY_PREVIEW_CHARS + 10);
        let preview = reply_preview(&long);
        assert_eq!(preview.chars().count(), REPLY_PREVIEW_CHARS + 1);
        assert!(preview.ends_with('…'));
        let exact = "ক".repeat(REPLY_PREVIEW_CHARS);
        assert_eq!(reply_preview(&exact), exact);
    }

    #[test]
    fn reply_binding_separates_no_reply_missing_and_cross_room() {
        assert_eq!(reply_binding(1, false, None), ReplyBinding::NoReply);
        assert_eq!(reply_binding(1, true, None), ReplyBinding::Missing);
        assert_eq!(reply_binding(1, true, Some(1)), ReplyBinding::SameRoom);
        assert_eq!(reply_binding(1, true, Some(2)), ReplyBinding::CrossRoom);
        assert!(ReplyBinding::SameRoom.allows_reply());
        for binding in [
            ReplyBinding::NoReply,
            ReplyBinding::Missing,
            ReplyBinding::CrossRoom,
        ] {
            assert!(!binding.allows_reply());
        }
        assert_eq!(ReplyBinding::CrossRoom.name(), "cross_room");
    }

    #[test]
    fn compose_carries_reply_preview_only_when_replying() {
        assert_eq!(compose("hi", None).reply_preview, None);
        assert_eq!(
            compose("hi", Some("target")).reply_preview.as_deref(),
            Some("target")
        );
    }
}
