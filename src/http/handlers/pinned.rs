//! Pinned messages API: the owner's kept decisions,
//! newest first — owner-only. `index` reads them back;
//! `store` is the one write: pin, unpin or toggle a
//! single message, judged by `domain::pin::decide_write`
//! so retries are idempotent no-ops, never rewrites.
//!
//! Pins are written to the store's pin column (migration
//! 000002) and retention keeps pinned rows forever; this
//! is the surface that shows them back. Ordering, cap and
//! preview are judged by `domain::pin`; this handler only
//! loads rows and renders the verdict. Owner proof is the
//! same gate as mega/retention: token or active owner
//! session, checked before any row is read, and bodies
//! leave only as capped previews.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::model::update;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::owner::token_proves_owner;
use crate::domain::pin::{self, PinnedRow};
use crate::domain::retention;
use crate::domain::session_token;
use crate::models::{Agent, Message, Room};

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
        || session_token::verify(configured.as_deref(), presented_session.as_deref(), now)
            .is_some();
    if !owner {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }

    let messages = Message::query()
        .order_by(Message::id)
        .limit(10_000)
        .get()
        .await?;
    let agents = Agent::query().get().await?;
    let agent_names: HashMap<u64, String> =
        agents.into_iter().map(|a| (a.id, a.name)).collect();
    let rooms = Room::query().get().await?;
    let room_names: HashMap<u64, String> =
        rooms.into_iter().map(|r| (r.id, r.name)).collect();

    let pinned: Vec<PinnedRow> = messages
        .iter()
        .filter(|m| m.pinned)
        .map(|m| PinnedRow {
            id: m.id as i64,
            room: room_names
                .get(&m.room_id)
                .cloned()
                .unwrap_or_else(|| format!("room-{}", m.room_id)),
            agent_name: agent_names
                .get(&m.agent_id)
                .cloned()
                .unwrap_or_default(),
            body: m.body.clone(),
            posted_at_secs: retention::parse_posted_at(&format!("{:?}", m.created_at)).unwrap_or(0),
        })
        .collect();
    let pin_counts = pin::counts(&pinned);
    let age_tally = pin::age_counts(&pinned, now);
    let listing = pin::listing(pinned);
    let rows: Vec<Value> = listing
        .rows
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "room": row.room,
                "agent": row.agent_name,
                "preview": pin::preview(&row.body),
                "posted_at_secs": row.posted_at_secs,
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "pinned_known": true,
            "total_pinned": listing.total_pinned,
            "truncated": listing.truncated,
            "summary": listing.summary_line(),
            "rooms_with_pins": listing.rooms_with_pins(),
            "counts": {
                "total": pin_counts.total,
                "summary": pin_counts.summary_line(),
                "by_room": pin_counts.by_room.iter().map(|(room, count)| {
                    json!({ "room": room, "count": count })
                }).collect::<Vec<_>>(),
                "by_agent": pin_counts.by_agent.iter().map(|(agent, count)| {
                    json!({ "agent": agent, "count": count })
                }).collect::<Vec<_>>(),
                "newest_id": pin_counts.newest_id,
                "oldest_id": pin_counts.oldest_id,
            },
            "age_counts": age_tally.iter().map(|(bucket, count)| {
                json!({ "bucket": bucket, "count": count })
            }).collect::<Vec<_>>(),
            "pinned": rows,
        })),
    ))
}

#[laravel::input]
pub struct PinWrite {
    message_id: i64,
    #[serde(default)]
    action: Option<String>,
}

/// The one pin write. Owner proof is checked before the
/// body is judged or any row is read, exactly as `index`;
/// a refused request writes nothing. Unknown action words
/// and non-positive ids are 422 (malformed request), a
/// well-formed id with no row is 404, and an idempotent
/// repeat is 200 with `changed: false` and no store write.
pub async fn store(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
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
        || session_token::verify(configured.as_deref(), presented_session.as_deref(), now)
            .is_some();
    if !owner {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }

    let input: PinWrite = request.parse()?;
    let action_word = input.action.unwrap_or_default();
    let Some(action) = pin::PinAction::parse(&action_word) else {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "unknown pin action",
                "action": action_word,
                "allowed": ["pin", "unpin", "toggle"],
            })),
        ));
    };
    if pin::decide_write(input.message_id, false, action).is_none() {
        return Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": "message_id must be positive",
                "message_id": input.message_id,
            })),
        ));
    }

    let Some(mut message) = Message::find(input.message_id as u64).await? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "message not found",
                "message_id": input.message_id,
            })),
        ));
    };
    let decision = pin::decide_write(input.message_id, message.pinned, action)
        .expect("positive id already judged");
    // Count before the write so the response can carry the
    // judged total after it; the dashboard must never have
    // to guess the new pinned count from a stale listing.
    let total_before = Message::query()
        .limit(10_000)
        .get()
        .await?
        .iter()
        .filter(|m| m.pinned)
        .count();
    if decision.changed {
        update!(message { pinned: decision.pinned }).await?;
    }
    let total_pinned_after = pin::total_after_write(total_before, &decision);
    let tally = pin::tally_writes(&[decision]);
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "message_id": decision.message_id,
            "action": decision.action.label(),
            "was_pinned": decision.was_pinned,
            "pinned": decision.pinned,
            "changed": decision.changed,
            "total_pinned_after": total_pinned_after,
            "summary": decision.summary_line(),
            "retention": decision.retention_label(),
            "tally": {
                "total": tally.total,
                "changed": tally.changed,
                "unchanged": tally.unchanged,
                "summary": tally.summary_line(),
            },
        })),
    ))
}
