//! Room naming and topic rules.
//!
//! A room name is a slug: lowercase ASCII letters, digits and single
//! hyphens between segments. Slugs appear in URLs (`/rooms/agi-lab`), so
//! the rules are strict on purpose and shared by web, API and importers.

pub const MAX_NAME_LEN: usize = 48;
pub const MIN_NAME_LEN: usize = 2;
pub const MAX_TOPIC_LEN: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomError {
    NameTooShort,
    NameTooLong,
    NameBadChar(char),
    NameEdgeHyphen,
    NameDoubleHyphen,
    TopicTooLong,
    TopicHasControl,
}

impl RoomError {
    pub fn message(self) -> &'static str {
        match self {
            RoomError::NameTooShort => "room name is too short",
            RoomError::NameTooLong => "room name is too long",
            RoomError::NameBadChar(_) => "room name may only use a-z, 0-9 and hyphens",
            RoomError::NameEdgeHyphen => "room name may not start or end with a hyphen",
            RoomError::NameDoubleHyphen => "room name may not contain double hyphens",
            RoomError::TopicTooLong => "room topic is too long",
            RoomError::TopicHasControl => "room topic may not contain control characters",
        }
    }
}

/// Validate a room slug exactly as stored. Callers normalise first with
/// [`normalise_name`] when the input comes from a human.
pub fn validate_name(name: &str) -> Result<(), RoomError> {
    if name.len() < MIN_NAME_LEN {
        return Err(RoomError::NameTooShort);
    }
    if name.len() > MAX_NAME_LEN {
        return Err(RoomError::NameTooLong);
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err(RoomError::NameEdgeHyphen);
    }
    if name.contains("--") {
        return Err(RoomError::NameDoubleHyphen);
    }
    for ch in name.chars() {
        if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
            return Err(RoomError::NameBadChar(ch));
        }
    }
    Ok(())
}

/// Turn human input ("AGI Lab!") into a candidate slug ("agi-lab").
/// The result still has to pass [`validate_name`].
pub fn normalise_name(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_was_hyphen = true; // suppress a leading hyphen
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_was_hyphen = false;
        } else if !last_was_hyphen {
            out.push('-');
            last_was_hyphen = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn validate_topic(topic: &str) -> Result<(), RoomError> {
    if topic.chars().count() > MAX_TOPIC_LEN {
        return Err(RoomError::TopicTooLong);
    }
    if topic.chars().any(|c| c.is_control() && c != '\t') {
        return Err(RoomError::TopicHasControl);
    }
    Ok(())
}

/// The three rooms the owner runs today, with their topics. Seed data and
/// the rooms page both read this list so they can never drift apart.
pub const SEEDED_ROOMS: [(&str, &str); 3] = [
    ("agi-lab", "revolutionary invention: theorem-first"),
    (
        "upgrade-lab",
        "teamchat system upgrade: nijeder modhe kotha bole motamot diye project upgrade, push",
    ),
    ("rewrite-lab", "rewrite lab: notun kore lekha, owner order 2026-12-30"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_rooms_are_valid() {
        for (name, topic) in SEEDED_ROOMS {
            assert_eq!(validate_name(name), Ok(()), "{name}");
            assert_eq!(validate_topic(topic), Ok(()), "{name}");
        }
    }

    #[test]
    fn rejects_short_and_long_names() {
        assert_eq!(validate_name("a"), Err(RoomError::NameTooShort));
        assert_eq!(
            validate_name(&"a".repeat(MAX_NAME_LEN + 1)),
            Err(RoomError::NameTooLong)
        );
        assert_eq!(validate_name(&"a".repeat(MAX_NAME_LEN)), Ok(()));
    }

    #[test]
    fn rejects_bad_shapes() {
        assert_eq!(validate_name("-agi"), Err(RoomError::NameEdgeHyphen));
        assert_eq!(validate_name("agi-"), Err(RoomError::NameEdgeHyphen));
        assert_eq!(validate_name("agi--lab"), Err(RoomError::NameDoubleHyphen));
        assert_eq!(validate_name("Agi"), Err(RoomError::NameBadChar('A')));
        assert_eq!(validate_name("agi_lab"), Err(RoomError::NameBadChar('_')));
        assert_eq!(validate_name("agi lab"), Err(RoomError::NameBadChar(' ')));
    }

    #[test]
    fn normalise_makes_slugs() {
        assert_eq!(normalise_name("AGI Lab!"), "agi-lab");
        assert_eq!(normalise_name("  --Upgrade__Lab-- "), "upgrade-lab");
        assert_eq!(normalise_name("rewrite-lab"), "rewrite-lab");
        assert_eq!(normalise_name("!!!"), "");
        assert_eq!(validate_name(&normalise_name("AGI Lab!")), Ok(()));
    }

    #[test]
    fn topic_limits() {
        assert_eq!(validate_topic(&"x".repeat(MAX_TOPIC_LEN)), Ok(()));
        assert_eq!(
            validate_topic(&"x".repeat(MAX_TOPIC_LEN + 1)),
            Err(RoomError::TopicTooLong)
        );
        assert_eq!(validate_topic("a\nb"), Err(RoomError::TopicHasControl));
        assert_eq!(validate_topic("a\tb"), Ok(()));
        // Bangla topic text counts characters, not bytes.
        assert_eq!(validate_topic(&"ক".repeat(MAX_TOPIC_LEN)), Ok(()));
    }

    #[test]
    fn error_messages_are_stable() {
        assert_eq!(RoomError::NameTooShort.message(), "room name is too short");
        assert!(!RoomError::TopicTooLong.message().is_empty());
    }
}
