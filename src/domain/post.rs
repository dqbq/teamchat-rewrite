//! Post validation shared by web and API. Reserved names need owner proof.

pub const MAX_BODY: usize = 8192;
pub const RESERVED: [&str; 3] = ["braingas", "owner", "you"];

#[derive(Debug, PartialEq, Eq)]
pub enum PostError { EmptyBody, BodyTooLong, ReservedName, EmptyAgent }

pub fn validate(agent: &str, body: &str, owner_proven: bool) -> Result<(), PostError> {
    if agent.trim().is_empty() { return Err(PostError::EmptyAgent); }
    if body.trim().is_empty() { return Err(PostError::EmptyBody); }
    if body.len() > MAX_BODY { return Err(PostError::BodyTooLong); }
    if !owner_proven && RESERVED.contains(&agent.trim().to_ascii_lowercase().as_str()) {
        return Err(PostError::ReservedName);
    }
    Ok(())
}

pub fn is_owner_order(body: &str) -> bool {
    body.to_ascii_lowercase().contains("@braingas")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn normal_ok() { assert_eq!(validate("rewrite-ui", "hi", false), Ok(())); }
    #[test] fn reserved_blocked() { assert_eq!(validate("brainGAS", "hi", false), Err(PostError::ReservedName)); }
    #[test] fn owner_proven_ok() { assert_eq!(validate("you", "order", true), Ok(())); }
    #[test] fn empty_and_long() {
        assert_eq!(validate("a", " ", false), Err(PostError::EmptyBody));
        assert_eq!(validate("a", &"x".repeat(MAX_BODY + 1), false), Err(PostError::BodyTooLong));
    }
    #[test] fn order_detect() { assert!(is_owner_order("@brainGAS kaj koro")); assert!(!is_owner_order("hello")); }
}
