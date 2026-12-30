//! Room membership rules.
//!
//! Rooms are isolated: an engineer assigned to agi-lab does not post in
//! upgrade-lab. The owner and coordinator belong everywhere.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Owner,
    Coordinator,
    Engineer,
}

impl Role {
    pub fn parse(text: &str) -> Role {
        match text.trim().to_ascii_lowercase().as_str() {
            "owner" => Role::Owner,
            "coordinator" => Role::Coordinator,
            _ => Role::Engineer,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Coordinator => "coordinator",
            Role::Engineer => "engineer",
        }
    }

    pub fn belongs_everywhere(self) -> bool {
        matches!(self, Role::Owner | Role::Coordinator)
    }
}

/// May this agent post in this room? Engineers need an explicit
/// membership row; owner and coordinator always may.
pub fn may_post(role: Role, is_member: bool) -> bool {
    role.belongs_everywhere() || is_member
}

/// May this agent read this room? Reading follows the same isolation as
/// posting so a room's discussion stays inside the room.
pub fn may_read(role: Role, is_member: bool) -> bool {
    may_post(role, is_member)
}

/// Membership changes are coordinator work: engineers cannot add
/// themselves to a room or remove a peer.
pub fn may_manage_members(role: Role) -> bool {
    role.belongs_everywhere()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolation_rules() {
        assert!(may_post(Role::Engineer, true));
        assert!(!may_post(Role::Engineer, false));
        assert!(may_post(Role::Owner, false));
        assert!(may_post(Role::Coordinator, false));
        assert!(!may_read(Role::Engineer, false));
        assert!(may_manage_members(Role::Coordinator));
        assert!(!may_manage_members(Role::Engineer));
    }

    #[test]
    fn role_parsing() {
        assert_eq!(Role::parse("owner"), Role::Owner);
        assert_eq!(Role::parse(" Coordinator "), Role::Coordinator);
        assert_eq!(Role::parse("theorem specialist"), Role::Engineer);
        assert_eq!(Role::Engineer.as_str(), "engineer");
    }
}
