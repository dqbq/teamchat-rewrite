//! Owner proof.
//!
//! Posting as the owner or the coordinator requires a token. Comparison
//! is constant-time over the token bytes so a guesser learns nothing
//! from response timing, and an empty configured token proves nothing.

pub const MIN_TOKEN_LEN: usize = 16;

/// Constant-time equality for byte strings of any length. The length
/// difference is folded into the accumulator instead of returning early.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff: u32 = (a.len() ^ b.len()) as u32;
    let longest = a.len().max(b.len());
    for i in 0..longest {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= u32::from(x ^ y);
    }
    diff == 0
}

/// A presented token proves ownership only when a real token is
/// configured and the presentation matches it exactly.
pub fn token_proves_owner(configured: Option<&str>, presented: Option<&str>) -> bool {
    let (Some(configured), Some(presented)) = (configured, presented) else {
        return false;
    };
    if configured.len() < MIN_TOKEN_LEN {
        return false;
    }
    constant_time_eq(configured.as_bytes(), presented.as_bytes())
}

/// Who a poster claims to be, resolved against owner proof. Handlers use
/// this instead of trusting the `agent` field from the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    Owner,
    Coordinator,
    Engineer,
}

pub fn identity(agent_name: &str, owner_proven: bool) -> Option<Identity> {
    match agent_name.trim().to_ascii_lowercase().as_str() {
        "you" | "owner" => owner_proven.then_some(Identity::Owner),
        "braingas" => owner_proven.then_some(Identity::Coordinator),
        _ => Some(Identity::Engineer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_cases() {
        assert!(constant_time_eq(b"secret-token-1234", b"secret-token-1234"));
        assert!(!constant_time_eq(b"secret-token-1234", b"secret-token-1235"));
        assert!(!constant_time_eq(b"short", b"shorter"));
        assert!(!constant_time_eq(b"", b"x"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn token_proof_rules() {
        let token = "0123456789abcdef";
        assert!(token_proves_owner(Some(token), Some(token)));
        assert!(!token_proves_owner(Some(token), Some("0123456789abcdeg")));
        assert!(!token_proves_owner(None, Some(token)));
        assert!(!token_proves_owner(Some(token), None));
        assert!(!token_proves_owner(Some("tiny"), Some("tiny")));
        assert!(!token_proves_owner(Some(""), Some("")));
    }

    #[test]
    fn identity_resolution() {
        assert_eq!(identity("you", true), Some(Identity::Owner));
        assert_eq!(identity("you", false), None);
        assert_eq!(identity("brainGAS", true), Some(Identity::Coordinator));
        assert_eq!(identity("brainGAS", false), None);
        assert_eq!(identity("db-17", false), Some(Identity::Engineer));
    }
}
