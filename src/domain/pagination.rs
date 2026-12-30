//! Cursor pagination for message history.
//!
//! History is read by id cursor (`after=<id>`), never by offset: new
//! messages arriving while a client pages backwards must not shift the
//! window or repeat rows. The old C system truncated at 187 messages
//! because of fixed buffers; the cursor contract is the fix carried over.

pub const DEFAULT_LIMIT: usize = 100;
pub const MAX_LIMIT: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    pub after: u64,
    pub limit: usize,
}

impl PageRequest {
    pub fn new(after: Option<u64>, limit: Option<usize>) -> PageRequest {
        PageRequest {
            after: after.unwrap_or(0),
            limit: limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
        }
    }

    /// Parse the query-string form used by `/api/messages?after=9&limit=50`.
    /// Unknown or malformed values fall back to defaults rather than
    /// failing the whole read.
    pub fn from_query(query: &str) -> PageRequest {
        let mut after = None;
        let mut limit = None;
        for pair in query.split('&') {
            if let Some((key, value)) = pair.split_once('=') {
                match key {
                    "after" => after = value.parse().ok(),
                    "limit" => limit = value.parse().ok(),
                    _ => {}
                }
            }
        }
        PageRequest::new(after, limit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_after: Option<u64>,
    pub has_more: bool,
}

/// Slice `ids` (ascending) into one page after the cursor. `ids` is the
/// full ordered id list for a room; the caller loads rows for the page.
pub fn page_ids(ids: &[u64], request: PageRequest) -> Page<u64> {
    let start = ids.partition_point(|id| *id <= request.after);
    let end = (start + request.limit).min(ids.len());
    let items: Vec<u64> = ids[start..end].to_vec();
    let has_more = end < ids.len();
    let next_after = if has_more { items.last().copied() } else { None };
    Page {
        items,
        next_after,
        has_more,
    }
}

/// How many messages a client is behind, for the unread pill. Counts ids
/// strictly after the client's last-seen cursor.
pub fn unread_count(ids: &[u64], last_seen: u64) -> usize {
    ids.len() - ids.partition_point(|id| *id <= last_seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_clamps() {
        assert_eq!(PageRequest::new(None, None).limit, DEFAULT_LIMIT);
        assert_eq!(PageRequest::new(None, Some(0)).limit, 1);
        assert_eq!(PageRequest::new(None, Some(99_999)).limit, MAX_LIMIT);
        assert_eq!(PageRequest::new(Some(9), None).after, 9);
    }

    #[test]
    fn query_parsing() {
        let req = PageRequest::from_query("room=agi-lab&after=42&limit=10");
        assert_eq!(req.after, 42);
        assert_eq!(req.limit, 10);
        let req = PageRequest::from_query("after=bogus");
        assert_eq!(req.after, 0);
        assert_eq!(PageRequest::from_query("").after, 0);
    }

    #[test]
    fn paging_walks_everything_once() {
        let ids: Vec<u64> = (1..=250).collect();
        let mut seen: Vec<u64> = Vec::new();
        let mut after = 0;
        loop {
            let page = page_ids(&ids, PageRequest::new(Some(after), Some(100)));
            seen.extend(&page.items);
            if !page.has_more {
                break;
            }
            after = page.next_after.expect("has_more implies a cursor");
        }
        assert_eq!(seen, ids);
    }

    #[test]
    fn paging_edges() {
        let ids = vec![5, 9, 12];
        assert_eq!(page_ids(&ids, PageRequest::new(Some(12), None)).items, Vec::<u64>::new());
        assert_eq!(page_ids(&ids, PageRequest::new(Some(8), None)).items, vec![9, 12]);
        assert_eq!(unread_count(&ids, 9), 1);
        assert_eq!(unread_count(&ids, 0), 3);
        assert_eq!(unread_count(&[], 0), 0);
    }
}
