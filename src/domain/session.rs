//! Owner session rules.
//!
//! A session proves the owner only inside its lifetime. Expiry is a hard
//! boundary, idle timeout is separate, and a session issued in the
//! future (clock skew beyond a small allowance) proves nothing.

pub const SESSION_LIFETIME_SECS: i64 = 12 * 60 * 60;
pub const IDLE_TIMEOUT_SECS: i64 = 60 * 60;
pub const CLOCK_SKEW_ALLOWANCE_SECS: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerSession {
    pub issued_at: i64,
    pub last_seen_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Active,
    Expired,
    Idle,
    NotYetValid,
}

pub fn state(session: OwnerSession, now: i64) -> SessionState {
    if session.issued_at > now + CLOCK_SKEW_ALLOWANCE_SECS {
        return SessionState::NotYetValid;
    }
    if now >= session.issued_at + SESSION_LIFETIME_SECS {
        return SessionState::Expired;
    }
    if now - session.last_seen_at > IDLE_TIMEOUT_SECS {
        return SessionState::Idle;
    }
    SessionState::Active
}

pub fn proves_owner(session: Option<OwnerSession>, now: i64) -> bool {
    session.is_some_and(|s| state(s, now) == SessionState::Active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_boundaries() {
        let s = OwnerSession { issued_at: 1_000, last_seen_at: 1_000 };
        assert_eq!(state(s, 1_000), SessionState::Active);
        assert_eq!(state(s, 1_000 + IDLE_TIMEOUT_SECS), SessionState::Active);
        assert_eq!(state(s, 1_001 + IDLE_TIMEOUT_SECS), SessionState::Idle);
        let fresh = OwnerSession { issued_at: 1_000, last_seen_at: 1_000 + SESSION_LIFETIME_SECS };
        assert_eq!(state(fresh, 1_000 + SESSION_LIFETIME_SECS), SessionState::Expired);
        assert_eq!(state(s, 900), SessionState::NotYetValid);
        assert!(proves_owner(Some(s), 1_000));
        assert!(!proves_owner(None, 1_000));
    }
}
