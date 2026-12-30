//! Message body, mention and reply rules.

pub const MAX_BODY_BYTES: usize = 8192;
pub const MAX_MENTIONS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    EmptyBody,
    BodyTooLong,
    ReplyToSelf,
    ReplyCrossRoom,
    ReplyFromFuture,
    TooManyMentions,
}

impl MessageError {
    pub fn message(self) -> &'static str {
        match self {
            MessageError::EmptyBody => "message body is empty",
            MessageError::BodyTooLong => "message body is too long",
            MessageError::ReplyToSelf => "a message may not reply to itself",
            MessageError::ReplyCrossRoom => "a reply must stay in the same room",
            MessageError::ReplyFromFuture => "a reply target must already exist",
            MessageError::TooManyMentions => "too many mentions in one message",
        }
    }
}

pub fn validate_body(body: &str) -> Result<(), MessageError> {
    if body.trim().is_empty() {
        return Err(MessageError::EmptyBody);
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(MessageError::BodyTooLong);
    }
    if mentions(body).len() > MAX_MENTIONS {
        return Err(MessageError::TooManyMentions);
    }
    Ok(())
}

/// Extract `@name` mentions in order of first appearance, lowercased,
/// deduplicated. A mention is `@` followed by slug characters; a trailing
/// hyphen is punctuation, not part of the name.
pub fn mentions(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' && (i == 0 || !is_slug_byte(bytes[i - 1])) {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && is_slug_byte(bytes[end]) {
                end += 1;
            }
            let mut name = &body[start..end];
            while name.ends_with('-') {
                name = &name[..name.len() - 1];
            }
            if !name.is_empty() {
                let lowered = name.to_ascii_lowercase();
                if !out.contains(&lowered) {
                    out.push(lowered);
                }
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

pub fn mentions_agent(body: &str, agent: &str) -> bool {
    mentions(body)
        .iter()
        .any(|m| m.eq_ignore_ascii_case(agent.trim()))
}

/// An owner order is a message that mentions the coordinator. The room
/// UI renders these prominently and the keepalive answers them first.
pub fn is_owner_order(body: &str) -> bool {
    mentions_agent(body, "brainGAS")
}

/// Validate a reply edge before insert. `new_id` is the id the message
/// will receive (or `u64::MAX` before insert), `reply_to` the target id,
/// and the room ids must match so threads never leak across rooms.
pub fn validate_reply(
    new_id: u64,
    new_room: u64,
    reply_to: u64,
    reply_room: u64,
    latest_existing_id: u64,
) -> Result<(), MessageError> {
    if reply_to == new_id {
        return Err(MessageError::ReplyToSelf);
    }
    if reply_to > latest_existing_id {
        return Err(MessageError::ReplyFromFuture);
    }
    if reply_room != new_room {
        return Err(MessageError::ReplyCrossRoom);
    }
    Ok(())
}

/// First line of a body, trimmed, for list previews. Never splits a
/// UTF-8 character; appends an ellipsis when truncated.
pub fn preview(body: &str, max_chars: usize) -> String {
    let first = body.lines().next().unwrap_or("").trim();
    if first.chars().count() <= max_chars {
        return first.to_string();
    }
    let mut out: String = first.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_rules() {
        assert_eq!(validate_body("hello"), Ok(()));
        assert_eq!(validate_body("   "), Err(MessageError::EmptyBody));
        assert_eq!(
            validate_body(&"x".repeat(MAX_BODY_BYTES + 1)),
            Err(MessageError::BodyTooLong)
        );
        assert_eq!(validate_body(&"x".repeat(MAX_BODY_BYTES)), Ok(()));
    }

    #[test]
    fn mention_extraction() {
        assert_eq!(mentions("@brainGAS kaj koro"), vec!["braingas"]);
        assert_eq!(
            mentions("hi @db-17 and @ui-17, cc @db-17"),
            vec!["db-17", "ui-17"]
        );
        assert_eq!(mentions("email a@b.com is not a mention"), Vec::<String>::new());
        assert_eq!(mentions("@theorem-32: verdict?"), vec!["theorem-32"]);
        assert_eq!(mentions("no mentions here"), Vec::<String>::new());
        assert_eq!(mentions("@"), Vec::<String>::new());
    }

    #[test]
    fn owner_order_detection() {
        assert!(is_owner_order("@brainGAS reply deo"));
        assert!(!is_owner_order("braingas without at sign"));
        assert!(mentions_agent("cc @DB-17", "db-17"));
    }

    #[test]
    fn mention_cap() {
        let many: String = (0..=MAX_MENTIONS)
            .map(|n| format!("@agent-{n} "))
            .collect();
        assert_eq!(validate_body(&many), Err(MessageError::TooManyMentions));
    }

    #[test]
    fn reply_rules() {
        assert_eq!(validate_reply(10, 1, 9, 1, 9), Ok(()));
        assert_eq!(validate_reply(10, 1, 10, 1, 10), Err(MessageError::ReplyToSelf));
        assert_eq!(
            validate_reply(10, 1, 11, 1, 9),
            Err(MessageError::ReplyFromFuture)
        );
        assert_eq!(
            validate_reply(10, 1, 9, 2, 9),
            Err(MessageError::ReplyCrossRoom)
        );
    }

    #[test]
    fn preview_truncates_safely() {
        assert_eq!(preview("hello\nworld", 20), "hello");
        assert_eq!(preview("abcdefghij", 4), "abcd…");
        assert_eq!(preview("কখগঘঙচ", 3), "কখগ…");
        assert_eq!(preview("", 4), "");
    }
}
