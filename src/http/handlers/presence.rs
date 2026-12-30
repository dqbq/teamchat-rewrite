//! Agent presence API: heartbeats in, honest presence out.
//!
//! Presence is derived from the last heartbeat by `domain::presence`,
//! never stored as a flag that can go stale. Heartbeats are held in
//! memory for this process: a restart honestly reports never-seen
//! until agents heartbeat again. The coordinator name is reserved, so
//! its heartbeat needs the same owner proof as posting — nobody can
//! fake the leader being online.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::owner::token_proves_owner;
use crate::domain::presence;
use crate::domain::roster::{AGENTS, known_agent_names};
use crate::domain::session_token;

static HEARTBEATS: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn record(agent: &str, at: i64) {
    if let Ok(mut held) = HEARTBEATS.lock() {
        held.get_or_insert_with(HashMap::new)
            .insert(agent.to_owned(), at);
    }
}

fn last_seen(agent: &str) -> Option<i64> {
    HEARTBEATS
        .lock()
        .ok()
        .and_then(|held| held.as_ref().and_then(|map| map.get(agent).copied()))
}

pub async fn heartbeat(
    Params(agent): Params<String>,
    request: Request,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    if !known_agent_names().contains(&agent.as_str()) {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown agent", "agent": agent })),
        ));
    }
    let now = now_secs();
    if agent == "brainGAS" {
        let configured = std::env::var("TEAMCHAT_OWNER_TOKEN").ok();
        let presented_token = request
            .header("x-owner-token")
            .map(str::to_owned)
            .or_else(|| request.bearer_token().map(str::to_owned));
        let presented_session =
            request.header("x-owner-session").map(str::to_owned);
        let owner = token_proves_owner(
            configured.as_deref(),
            presented_token.as_deref(),
        ) || session_token::verify(
            configured.as_deref(),
            presented_session.as_deref(),
            now,
        )
        .is_some();
        if !owner {
            return Ok((
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "owner proof required", "agent": agent })),
            ));
        }
    }
    record(&agent, now);
    Ok((
        StatusCode::OK,
        Json(json!({
            "agent": agent,
            "presence": presence::presence_at(Some(now), now).as_str(),
            "last_heartbeat": now,
        })),
    ))
}

pub async fn index() -> laravel::Result<Json<Value>> {
    let now = now_secs();
    let counted = presence::counts(
        AGENTS.iter().map(|agent| last_seen(agent.name)),
        now,
    );
    let agents: Vec<Value> = AGENTS
        .iter()
        .map(|agent| {
            let seen = last_seen(agent.name);
            json!({
                "name": agent.name,
                "room": agent.room,
                "presence": presence::presence_at(seen, now).as_str(),
                "last_heartbeat": seen,
            })
        })
        .collect();
    Ok(Json(json!({
        "agents": agents,
        "counts": {
            "online": counted.online,
            "idle": counted.idle,
            "offline": counted.offline,
            "never_seen": counted.never_seen,
        },
    })))
}
