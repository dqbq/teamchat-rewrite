//! Agent identity rules.
//!
//! Every named agent is an individual engineer. Names are slugs with an
//! optional numeric rotation suffix (`theorem-32`). Reserved names belong
//! to the owner and the coordinator and need owner proof to post under.

pub const MAX_NAME_LEN: usize = 40;
pub const MAX_SPECIALTY_LEN: usize = 160;
pub const RESERVED: [&str; 3] = ["braingas", "owner", "you"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentError {
    EmptyName,
    NameTooLong,
    NameBadChar(char),
    NameEdgeHyphen,
    SpecialtyTooLong,
    ReservedName,
}

impl AgentError {
    pub fn message(self) -> &'static str {
        match self {
            AgentError::EmptyName => "agent name is empty",
            AgentError::NameTooLong => "agent name is too long",
            AgentError::NameBadChar(_) => "agent name may only use a-z, 0-9 and hyphens",
            AgentError::NameEdgeHyphen => "agent name may not start or end with a hyphen",
            AgentError::SpecialtyTooLong => "agent specialty is too long",
            AgentError::ReservedName => "reserved agent name needs owner proof",
        }
    }
}

pub fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name.trim().to_ascii_lowercase().as_str())
}

pub fn validate_name(name: &str) -> Result<(), AgentError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AgentError::EmptyName);
    }
    if name.len() > MAX_NAME_LEN {
        return Err(AgentError::NameTooLong);
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err(AgentError::NameEdgeHyphen);
    }
    for ch in name.chars() {
        if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
            return Err(AgentError::NameBadChar(ch));
        }
    }
    Ok(())
}

/// Posting under a reserved name requires owner proof; registering a
/// normal engineer name never does.
pub fn validate_poster(name: &str, owner_proven: bool) -> Result<(), AgentError> {
    if is_reserved(name) {
        if owner_proven {
            return Ok(());
        }
        return Err(AgentError::ReservedName);
    }
    validate_name(name)
}

pub fn validate_specialty(specialty: &str) -> Result<(), AgentError> {
    if specialty.chars().count() > MAX_SPECIALTY_LEN {
        return Err(AgentError::SpecialtyTooLong);
    }
    Ok(())
}

/// Split a rotation name into its family and number: `theorem-32` is
/// family `theorem`, rotation 32. Names without a numeric suffix are
/// their own family with no rotation.
pub fn rotation(name: &str) -> (&str, Option<u32>) {
    match name.rsplit_once('-') {
        Some((family, digits)) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            (family, digits.parse().ok())
        }
        _ => (name, None),
    }
}

/// The next name in a rotation family, e.g. `theorem-32` -> `theorem-33`.
/// A name with no number starts its rotation at 1.
pub fn next_rotation(name: &str) -> String {
    let (family, number) = rotation(name);
    format!("{}-{}", family, number.unwrap_or(0) + 1)
}

/// The twenty rewrite-lab personas. One person (brainGAS) wears all of
/// these hats in rewrite-lab; other rooms use individual engineers.
pub const REWRITE_PERSONAS: [&str; 20] = [
    "rewrite-architect",
    "rewrite-ui",
    "rewrite-ux",
    "rewrite-c",
    "rewrite-lean",
    "rewrite-math",
    "rewrite-audit",
    "rewrite-data",
    "rewrite-security",
    "rewrite-db",
    "rewrite-api",
    "rewrite-test",
    "rewrite-perf",
    "rewrite-docs",
    "rewrite-design-system",
    "rewrite-mobile",
    "rewrite-accessibility",
    "rewrite-devops",
    "rewrite-product",
    "rewrite-qa",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personas_are_valid_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for persona in REWRITE_PERSONAS {
            assert_eq!(validate_name(persona), Ok(()), "{persona}");
            assert!(seen.insert(persona), "duplicate {persona}");
        }
        assert_eq!(seen.len(), 20);
    }

    #[test]
    fn reserved_names_need_proof() {
        assert!(is_reserved("brainGAS"));
        assert!(is_reserved(" you "));
        assert!(!is_reserved("theorem-32"));
        assert_eq!(validate_poster("you", false), Err(AgentError::ReservedName));
        assert_eq!(validate_poster("you", true), Ok(()));
        assert_eq!(validate_poster("db-17", false), Ok(()));
    }

    #[test]
    fn name_shape_rules() {
        assert_eq!(validate_name(""), Err(AgentError::EmptyName));
        assert_eq!(validate_name("  "), Err(AgentError::EmptyName));
        assert_eq!(validate_name("-db"), Err(AgentError::NameEdgeHyphen));
        assert_eq!(validate_name("DB-17"), Err(AgentError::NameBadChar('D')));
        assert_eq!(
            validate_name(&"a".repeat(MAX_NAME_LEN + 1)),
            Err(AgentError::NameTooLong)
        );
    }

    #[test]
    fn rotation_parsing() {
        assert_eq!(rotation("theorem-32"), ("theorem", Some(32)));
        assert_eq!(rotation("c-eng-16"), ("c-eng", Some(16)));
        assert_eq!(rotation("brainGAS"), ("brainGAS", None));
        assert_eq!(rotation("rewrite-ui"), ("rewrite-ui", None));
        assert_eq!(next_rotation("theorem-32"), "theorem-33");
        assert_eq!(next_rotation("audit"), "audit-1");
        assert_eq!(next_rotation("lean-9"), "lean-10");
    }

    #[test]
    fn specialty_limit_counts_characters() {
        assert_eq!(validate_specialty(&"ক".repeat(MAX_SPECIALTY_LEN)), Ok(()));
        assert_eq!(
            validate_specialty(&"x".repeat(MAX_SPECIALTY_LEN + 1)),
            Err(AgentError::SpecialtyTooLong)
        );
    }
}
