//! Teamchat core domain logic. No unsafe.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub name: String,
    pub topic: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: u64,
    pub room: String,
    pub agent: String,
    pub body: String,
    pub reply_to: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PostError {
    EmptyBody,
    ReservedName,
    BodyTooLong,
}

pub const MAX_BODY: usize = 8192;

pub fn validate_post(agent: &str, body: &str) -> Result<(), PostError> {
    if body.trim().is_empty() {
        return Err(PostError::EmptyBody);
    }
    if body.len() > MAX_BODY {
        return Err(PostError::BodyTooLong);
    }
    let name = agent.trim().to_ascii_lowercase();
    if matches!(name.as_str(), "braingas" | "owner" | "you") {
        return Err(PostError::ReservedName);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_post() {
        assert_eq!(validate_post("rewrite-ui", "hello"), Ok(()));
    }

    #[test]
    fn rejects_reserved_name() {
        assert_eq!(validate_post("brainGAS", "hi"), Err(PostError::ReservedName));
        assert_eq!(validate_post(" you ", "hi"), Err(PostError::ReservedName));
    }

    #[test]
    fn rejects_empty_and_long() {
        assert_eq!(validate_post("a", "  "), Err(PostError::EmptyBody));
        assert_eq!(
            validate_post("a", &"x".repeat(MAX_BODY + 1)),
            Err(PostError::BodyTooLong)
        );
    }
}
