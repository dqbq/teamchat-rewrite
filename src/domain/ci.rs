//! CI state in the software layer of the mega system.
//!
//! The deploy environment may stamp the exact commit it shipped
//! (TEAMCHAT_CI_SHA / TEAMCHAT_CI_RUN / TEAMCHAT_CI_CONCLUSION).
//! This module only judges that stamp: green is claimed solely
//! when conclusion, a full 40-hex SHA and a numeric run id are
//! all present and well formed. Anything missing or malformed is
//! `unknown` — the dashboard must never invent a green verdict,
//! matching the owner's exact-SHA CI rule.

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum CiConclusion {
    Success,
    Failure,
    InProgress,
    Unknown,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct CiState {
    pub conclusion: CiConclusion,
    pub sha: Option<String>,
    pub run_id: Option<u64>,
}

impl CiState {
    pub fn unknown() -> Self {
        Self { conclusion: CiConclusion::Unknown, sha: None, run_id: None }
    }
    /// Green only with proof: success + exact SHA + run id.
    pub fn is_green(&self) -> bool {
        self.conclusion == CiConclusion::Success && self.sha.is_some() && self.run_id.is_some()
    }
    pub fn label(&self) -> &'static str {
        match self.conclusion {
            CiConclusion::Success if self.is_green() => "green",
            CiConclusion::Success => "unknown",
            CiConclusion::Failure => "red",
            CiConclusion::InProgress => "running",
            CiConclusion::Unknown => "unknown",
        }
    }
}

fn valid_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn parse_ci_state(conclusion: Option<&str>, sha: Option<&str>, run: Option<&str>) -> CiState {
    let sha = sha.map(str::trim).filter(|s| valid_sha(s)).map(str::to_owned);
    let run_id = run.map(str::trim).and_then(|s| {
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse::<u64>().ok().filter(|n| *n > 0)
        } else { None }
    });
    let conclusion = match conclusion.map(str::trim) {
        Some("success") => CiConclusion::Success,
        Some("failure") | Some("cancelled") | Some("timed_out") => CiConclusion::Failure,
        Some("in_progress") | Some("queued") | Some("pending") => CiConclusion::InProgress,
        _ => CiConclusion::Unknown,
    };
    // A success stamp without exact proof degrades to unknown,
    // never to green; keep parsed proof fields for diagnosis.
    if conclusion == CiConclusion::Success && (sha.is_none() || run_id.is_none()) {
        return CiState { conclusion: CiConclusion::Unknown, sha, run_id };
    }
    CiState { conclusion, sha, run_id }
}

/// Read the deploy stamp from the environment (handler-side IO
/// stays here so the parser above remains pure and testable).
pub fn from_env() -> CiState {
    parse_ci_state(
        std::env::var("TEAMCHAT_CI_CONCLUSION").ok().as_deref(),
        std::env::var("TEAMCHAT_CI_SHA").ok().as_deref(),
        std::env::var("TEAMCHAT_CI_RUN").ok().as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const SHA: &str = "9d07e639c0302fd0919a27dfa49d3c8b45ed6179";
    #[test]
    fn green_requires_exact_proof() {
        let s = parse_ci_state(Some("success"), Some(SHA), Some("52715073628"));
        assert!(s.is_green());
        assert_eq!(s.label(), "green");
        assert_eq!(s.run_id, Some(52715073628));
    }
    #[test]
    fn success_without_proof_is_unknown() {
        for s in [
            parse_ci_state(Some("success"), None, Some("1")),
            parse_ci_state(Some("success"), Some(SHA), None),
            parse_ci_state(Some("success"), Some("abc"), Some("1")),
            parse_ci_state(Some("success"), Some(SHA), Some("0")),
            parse_ci_state(Some("success"), Some(SHA), Some("12x")),
        ] {
            assert!(!s.is_green());
            assert_eq!(s.label(), "unknown");
        }
    }
    #[test]
    fn red_and_running_and_absent() {
        assert_eq!(parse_ci_state(Some("failure"), Some(SHA), Some("7")).label(), "red");
        assert_eq!(parse_ci_state(Some("in_progress"), None, None).label(), "running");
        assert_eq!(parse_ci_state(None, None, None), CiState::unknown());
        assert_eq!(parse_ci_state(Some("SUCCESS"), Some(SHA), Some("7")).label(), "unknown");
    }
    #[test]
    fn uppercase_sha_rejected() {
        let up = SHA.to_uppercase();
        assert_eq!(parse_ci_state(Some("success"), Some(&up), Some("7")).label(), "unknown");
    }
}
