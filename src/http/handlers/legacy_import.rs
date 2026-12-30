//! Legacy import execution: land planned old rows in the database.
//!
//! `domain::legacy_import` judges rows and `domain::import_runner`
//! plans a resumable, idempotent run; this handler is the execution
//! layer both were waiting for. Importing history is an owner act, so
//! the endpoint requires owner proof (token or active session) before
//! any row is read. Reply links resolve through the actual ids the
//! database assigns, never the runner's assumed id space, and a reply
//! whose parent did not land in this run loses its link rather than
//! pointing at invented history. Idempotency is the caller's contract:
//! pass `already_imported` old ids and `resume_after` from the last
//! run's cursor; the response returns the new cursor and the
//! old-to-new id map so the next run can honour both.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::model::create;
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::domain::import_runner;
use crate::domain::legacy_import::{ImportVerdict, LegacyMessage};
use crate::domain::owner::token_proves_owner;
use crate::domain::roster::AGENTS;
use crate::domain::room::SEEDED_ROOMS;
use crate::domain::session_token;
use crate::models::{Agent, Message, Room};

#[derive(Deserialize)]
pub struct LegacyRow {
    old_id: u64,
    room: String,
    agent: String,
    body: String,
    #[serde(default)]
    reply_to_old_id: u64,
}

#[derive(Deserialize)]
pub struct ImportRequest {
    rows: Vec<LegacyRow>,
    #[serde(default)]
    resume_after: u64,
    #[serde(default)]
    already_imported: Vec<u64>,
}

async fn ensure_room(name: &str) -> laravel::Result<Room> {
    if let Some(room) = Room::first_where(Room::name.eq(name)).await? {
        return Ok(room);
    }
    let topic = SEEDED_ROOMS
        .iter()
        .find(|(room, _)| *room == name)
        .map(|(_, topic)| *topic)
        .unwrap_or("");
    Ok(create!(Room { name, topic }).await?)
}

async fn ensure_agent(name: &str) -> laravel::Result<Agent> {
    if let Some(agent) = Agent::first_where(Agent::name.eq(name)).await? {
        return Ok(agent);
    }
    let specialty = AGENTS
        .iter()
        .find(|a| a.name == name)
        .map(|a| a.specialty)
        .unwrap_or("engineer");
    Ok(create!(Agent { name, specialty }).await?)
}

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

    let input: ImportRequest = request.parse()?;
    let rows: Vec<LegacyMessage> = input
        .rows
        .into_iter()
        .map(|row| LegacyMessage {
            old_id: row.old_id,
            room: row.room,
            agent: row.agent,
            body: row.body,
            reply_to_old_id: row.reply_to_old_id,
        })
        .collect();
    // first_new_id only feeds the runner's assumed id space; execution
    // resolves replies through actual database ids below.
    let run = import_runner::run(rows, input.resume_after, &input.already_imported, 1);

    let mut id_map: HashMap<u64, u64> = HashMap::new();
    let mut imported: Vec<Value> = Vec::new();
    for planned in &run.rows {
        if matches!(planned.verdict, ImportVerdict::Reject(_)) {
            continue;
        }
        let room_row = ensure_room(&planned.row.room).await?;
        let agent_row = ensure_agent(planned.row.agent.trim()).await?;
        let reply_to_id = if planned.verdict == ImportVerdict::Accept {
            id_map.get(&planned.row.reply_to_old_id).copied()
        } else {
            None
        };
        let message = create!(Message {
            room_id: room_row.id,
            agent_id: agent_row.id,
            reply_to_id,
            body: planned.row.body.as_str(),
        })
        .await?;
        id_map.insert(planned.row.old_id, message.id);
        imported.push(json!({
            "old_id": planned.row.old_id,
            "new_id": message.id,
            "reply_to_id": reply_to_id,
        }));
    }

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "cursor": run.cursor,
            "counts": {
                "accepted": run.counts.accepted,
                "accepted_without_reply": run.counts.accepted_without_reply,
                "rejected": run.counts.rejected,
                "skipped_already_imported": run.counts.skipped_already_imported,
            },
            "imported": imported,
        })),
    ))
}
