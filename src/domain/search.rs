//! Message search: tokenise, match, rank.
//!
//! Search must work across English and Bangla text, so tokenisation is
//! Unicode-aware (split on non-alphanumeric) and matching is a plain
//! case-insensitive substring test per token. Ranking prefers messages
//! matching more distinct tokens, then newer messages.

pub const MAX_QUERY_TOKENS: usize = 8;
pub const MIN_TOKEN_CHARS: usize = 2;

pub fn tokenise(query: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    for raw in query.split(|c: char| !c.is_alphanumeric()) {
        if raw.chars().count() < MIN_TOKEN_CHARS {
            continue;
        }
        let token = raw.to_lowercase();
        if !tokens.contains(&token) {
            tokens.push(token);
        }
        if tokens.len() >= MAX_QUERY_TOKENS {
            break;
        }
    }
    tokens
}

/// Number of distinct query tokens present in `body`.
pub fn match_count(body: &str, tokens: &[String]) -> usize {
    let lowered = body.to_lowercase();
    tokens.iter().filter(|t| lowered.contains(t.as_str())).count()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub id: u64,
    pub matched: usize,
}

/// Rank `(id, body)` pairs: all-token matches first, then partial,
/// newest first inside each band. Non-matches are dropped.
pub fn rank<'a>(messages: impl IntoIterator<Item = (u64, &'a str)>, query: &str) -> Vec<Hit> {
    let tokens = tokenise(query);
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Hit> = messages
        .into_iter()
        .filter_map(|(id, body)| {
            let matched = match_count(body, &tokens);
            (matched > 0).then_some(Hit { id, matched })
        })
        .collect();
    hits.sort_by(|a, b| b.matched.cmp(&a.matched).then(b.id.cmp(&a.id)));
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenise_rules() {
        assert_eq!(tokenise("CI green!"), vec!["ci", "green"]);
        assert_eq!(tokenise("a bb a bb"), vec!["bb"]);
        assert_eq!(tokenise(""), Vec::<String>::new());
        assert_eq!(tokenise("কাজ করো"), vec!["কাজ", "করো"]);
    }

    #[test]
    fn token_cap() {
        let query = "aa bb cc dd ee ff gg hh ii jj";
        assert_eq!(tokenise(query).len(), MAX_QUERY_TOKENS);
    }

    #[test]
    fn ranking_prefers_more_tokens_then_newer() {
        let messages = [
            (1, "ci is red"),
            (2, "ci green at last"),
            (3, "green only"),
            (4, "unrelated"),
            (5, "ci green again"),
        ];
        let hits = rank(messages, "ci green");
        assert_eq!(
            hits.iter().map(|h| h.id).collect::<Vec<_>>(),
            vec![5, 2, 3, 1]
        );
        assert_eq!(hits[0].matched, 2);
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(rank([(1, "hello")], "").is_empty());
        assert!(rank([(1, "hello")], "x").is_empty());
    }
}
