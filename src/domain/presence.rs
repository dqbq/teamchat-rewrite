//! Agent presence from heartbeats.
//!
//! The owner must see who is actually working. Presence is derived from
//! the last heartbeat timestamp (unix seconds) instead of a stored flag
//! that can go stale when a worker dies.

pub const ONLINE_WINDOW_SECS: i64 = 120;
pub const IDLE_WINDOW_SECS: i64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Online,
    Idle,
    Offline,
    NeverSeen,
}

impl Presence {
    pub fn as_str(self) -> &'static str {
        match self {
            Presence::Online => "online",
            Presence::Idle => "idle",
            Presence::Offline => "offline",
            Presence::NeverSeen => "never-seen",
        }
    }
}

pub fn presence_at(last_heartbeat: Option<i64>, now: i64) -> Presence {
    let Some(last) = last_heartbeat else {
        return Presence::NeverSeen;
    };
    let age = now - last;
    if age < 0 {
        // Clock skew between worker and server: treat a heartbeat from
        // the near future as fresh rather than punishing the agent.
        return Presence::Online;
    }
    if age <= ONLINE_WINDOW_SECS {
        Presence::Online
    } else if age <= IDLE_WINDOW_SECS {
        Presence::Idle
    } else {
        Presence::Offline
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PresenceCounts {
    pub online: usize,
    pub idle: usize,
    pub offline: usize,
    pub never_seen: usize,
}

pub fn counts(heartbeats: impl IntoIterator<Item = Option<i64>>, now: i64) -> PresenceCounts {
    let mut out = PresenceCounts::default();
    for heartbeat in heartbeats {
        match presence_at(heartbeat, now) {
            Presence::Online => out.online += 1,
            Presence::Idle => out.idle += 1,
            Presence::Offline => out.offline += 1,
            Presence::NeverSeen => out.never_seen += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows() {
        let now = 1_000_000;
        assert_eq!(presence_at(Some(now), now), Presence::Online);
        assert_eq!(presence_at(Some(now - ONLINE_WINDOW_SECS), now), Presence::Online);
        assert_eq!(presence_at(Some(now - ONLINE_WINDOW_SECS - 1), now), Presence::Idle);
        assert_eq!(presence_at(Some(now - IDLE_WINDOW_SECS), now), Presence::Idle);
        assert_eq!(presence_at(Some(now - IDLE_WINDOW_SECS - 1), now), Presence::Offline);
        assert_eq!(presence_at(None, now), Presence::NeverSeen);
        assert_eq!(presence_at(Some(now + 30), now), Presence::Online);
    }

    #[test]
    fn counting() {
        let now = 1_000_000;
        let counted = counts([Some(now), Some(now - 300), Some(now - 99_999), None], now);
        assert_eq!(counted.online, 1);
        assert_eq!(counted.idle, 1);
        assert_eq!(counted.offline, 1);
        assert_eq!(counted.never_seen, 1);
    }
}
