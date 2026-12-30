//! Mention room check: a mention only notifies agents who are members
//! of the room the message was posted in. Mentioning an outsider is
//! recorded as text, never as a notification leak across rooms.

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum MentionBinding {
    /// Mentioned agent is a member of this room: notify.
    Member,
    /// Mentioned agent exists but is not in this room: do not notify.
    Outsider,
    /// No such agent.
    Unknown,
}

impl MentionBinding {
    pub fn name(self) -> &'static str {
        match self {
            MentionBinding::Member => "member",
            MentionBinding::Outsider => "outsider",
            MentionBinding::Unknown => "unknown",
        }
    }

    /// Only a room member is ever notified by a mention.
    pub fn notifies(self) -> bool {
        matches!(self, MentionBinding::Member)
    }
}

pub fn bind_mention(agent: &str, room_members: &[&str], known_agents: &[&str]) -> MentionBinding {
    let name = agent.trim().trim_start_matches('@');
    if name.is_empty() {
        return MentionBinding::Unknown;
    }
    if room_members.iter().any(|m| m.eq_ignore_ascii_case(name)) {
        return MentionBinding::Member;
    }
    if known_agents.iter().any(|a| a.eq_ignore_ascii_case(name)) {
        return MentionBinding::Outsider;
    }
    MentionBinding::Unknown
}

/// Extract @mentions from a body, in order, without duplicates.
pub fn extract_mentions(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in body.split_whitespace() {
        if let Some(rest) = word.strip_prefix('@') {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !name.is_empty() && !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
    }
    out
}

/// Bind every mention in `body` against one room, in mention order.
/// The composer preview and the posting path share this so the UI can
/// never promise a notification the room boundary would refuse.
pub fn bind_mentions(
    body: &str,
    room_members: &[&str],
    known_agents: &[&str],
) -> Vec<(String, MentionBinding)> {
    extract_mentions(body)
        .into_iter()
        .map(|name| {
            let binding = bind_mention(&name, room_members, known_agents);
            (name, binding)
        })
        .collect()
}

/// Names a draft would actually notify: members only, mention order.
pub fn notified_names(
    body: &str,
    room_members: &[&str],
    known_agents: &[&str],
) -> Vec<String> {
    bind_mentions(body, room_members, known_agents)
        .into_iter()
        .filter(|(_, binding)| binding.notifies())
        .map(|(name, _)| name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_mention_notifies() {
        assert_eq!(
            bind_mention("@rewrite-ui", &["rewrite-ui", "brainGAS"], &["rewrite-ui"]),
            MentionBinding::Member
        );
    }

    #[test]
    fn outsider_mention_does_not_notify() {
        assert_eq!(
            bind_mention("theorem-01", &["rewrite-ui"], &["theorem-01", "rewrite-ui"]),
            MentionBinding::Outsider
        );
    }

    #[test]
    fn unknown_mention() {
        assert_eq!(bind_mention("nobody", &["a"], &["b"]), MentionBinding::Unknown);
        assert_eq!(bind_mention("@", &["a"], &["a"]), MentionBinding::Unknown);
    }

    #[test]
    fn bind_mentions_separates_member_outsider_unknown() {
        let bound = bind_mentions(
            "@rewrite-ui @theorem-01 @nobody",
            &["rewrite-ui", "brainGAS"],
            &["rewrite-ui", "theorem-01"],
        );
        assert_eq!(
            bound,
            vec![
                ("rewrite-ui".to_string(), MentionBinding::Member),
                ("theorem-01".to_string(), MentionBinding::Outsider),
                ("nobody".to_string(), MentionBinding::Unknown),
            ]
        );
        assert_eq!(MentionBinding::Member.name(), "member");
        assert_eq!(MentionBinding::Outsider.name(), "outsider");
        assert_eq!(MentionBinding::Unknown.name(), "unknown");
    }

    #[test]
    fn notified_names_are_members_only() {
        assert_eq!(
            notified_names(
                "@theorem-01 @rewrite-ui @nobody",
                &["rewrite-ui"],
                &["rewrite-ui", "theorem-01"],
            ),
            vec!["rewrite-ui".to_string()]
        );
        assert!(notified_names("no mentions", &["a"], &["a"]).is_empty());
    }

    #[test]
    fn extract_dedupes_and_strips_punctuation() {
        assert_eq!(
            extract_mentions("@brainGAS kaj koro, @rewrite-ui dekho. @brainGAS abar"),
            vec!["brainGAS".to_string(), "rewrite-ui".to_string()]
        );
    }
}
