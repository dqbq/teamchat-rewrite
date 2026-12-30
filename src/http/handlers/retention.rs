//! Retention plan API: what would leave the hot rooms, and
//! why — owner-only, read-only, deletes nothing.
//!
//! The plan is judged from seeded room facts until the live
//! message store lands; the response says so plainly
//! (`source: seeded_roster`) instead of dressing seed data up
//! as live counts. Owner proof is the same gate as mega:
//! token or active owner session, checked before any plan is
//! computed.

use std::time::{SystemTime, UNIX_EPOCH};

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::digest;
use crate::domain::owner::token_proves_owner;
use crate::domain::retention::{self, MessageFacts, Policy};
use crate::domain::session_token;

/// Seeded facts standing in for the live store: one synthetic
/// row per room summarising its roster age profile is *not*
/// invented here — instead each room contributes its digest
/// counts as context and the plan rows stay empty until real
/// message facts exist. An empty plan is honest no-data.
fn seeded_facts() -> Vec<MessageFacts> {
    Vec::new()
}

pub async fn index(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let configured = std::env::var("TEAMCHAT_OWNER_TOKEN").ok();
    let presented_token = request
        .header("x-owner-token")
        .map(str::to_owned)
        .or_else(|| request.bearer_token().map(str::to_owned));
    let presented_session = request.header("x-owner-session").map(str::to_owned);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let owner = token_proves_owner(configured.as_deref(), presented_token.as_deref())
        || session_token::verify(
            configured.as_deref(),
            presented_session.as_deref(),
            now,
        )
        .is_some();
    if !owner {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }

    let policy = Policy::default();
    let planned = retention::plan(&seeded_facts(), policy, now);
    let rooms: Vec<Value> = digest::all_digests()
        .iter()
        .map(|d| {
            json!({
                "room": d.room,
                "agents_count": d.agents_count(),
                "tasks_total": d.tasks_total(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "seeded_roster",
            "live_message_facts": false,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
                "owner_messages": "keep_forever",
                "pinned_messages": "keep",
                "replied_messages": "keep",
                "unknown_age": "keep",
            },
            "plan": {
                "total": planned.total(),
                "keep": planned.keep,
                "archive": planned.archive,
                "purge_candidates": planned.purge_candidates,
                "cold_percent": planned.cold_percent(),
                "summary": retention::summary_line(&planned),
            },
            "rooms": rooms,
        })),
    ))
}
