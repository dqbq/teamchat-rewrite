//! Room messages API: DB-backed timeline and the posting gate.
//!
//! Reads come from the database once rows exist; a fresh database
//! honestly reports an empty timeline. Writes pass
//! `domain::posting::decide` before any row is created, so a reserved
//! name without owner proof never reaches storage.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::model::create;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::mention::bind_mentions;
use crate::domain::posting::{PostingRequest, decide};
use crate::domain::room::SEEDED_ROOMS;
use crate::domain::session_token;
use crate::domain::roster::{AGENTS, is_known_room, known_agent_names, room_member_names};
use crate::models::{Agent, Message, Room};

pub async fn index(
    Params(room): Params<String>,
) -> laravel::Result<Json<Value>> {
    let Some(room_row) = Room::first_where(Room::name.eq(room.as_str())).await?
    else {
        return Ok(Json(if is_known_room(&room) {
            json!({ "room": room, "messages": [], "imported": false })
        } else {
            json!({ "room": room, "messages": [], "imported": false, "found": false })
        }));
    };
    // Latest 200, returned oldest-first for the timeline. Ordering
    // ascending with a limit would freeze the room at its first 200
    // messages and hide everything newer from the owner.
    let mut messages = Message::query()
        .filter(Message::room_id.eq(room_row.id))
        .order_by(Message::id.desc())
        .limit(200)
        .get()
        .await?;
    messages.reverse();
    let agents = Agent::query().get().await?;
    let names: HashMap<u64, String> =
        agents.into_iter().map(|a| (a.id, a.name)).collect();
    let rows: Vec<Value> = messages
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "agent": names.get(&m.agent_id).cloned().unwrap_or_default(),
                "body": m.body,
                "reply_to_id": m.reply_to_id,
            })
        })
        .collect();
    let imported = !rows.is_empty();
    Ok(Json(json!({
        "room": room,
        "messages": rows,
        "imported": imported,
    })))
}

#[laravel::input]
pub struct NewMessage {
    agent: String,
    body: String,
    #[serde(default)]
    reply_to: Option<u64>,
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

pub async fn store(
    Params(room): Params<String>,
    request: Request,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    let presented = request
        .header("x-owner-token")
        .map(str::to_owned)
        .or_else(|| request.bearer_token().map(str::to_owned));
    let presented_session = request.header("x-owner-session").map(str::to_owned);
    let input: NewMessage = request.parse()?;
    let configured = std::env::var("TEAMCHAT_OWNER_TOKEN").ok();
    let room_row = Room::first_where(Room::name.eq(room.as_str())).await?;
    let room_id = room_row.as_ref().map(|r| r.id).unwrap_or(0);
    let reply = match input.reply_to {
        Some(reply_to) => {
            let target = Message::find(reply_to).await?;
            let latest = Message::query()
                .order_by(Message::id.desc())
                .first()
                .await?
                .map(|m| m.id)
                .unwrap_or(0);
            Some((
                reply_to,
                target.map(|m| m.room_id).unwrap_or(0),
                latest,
                room_id,
            ))
        }
        None => None,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let session = session_token::verify(
        configured.as_deref(),
        presented_session.as_deref(),
        now,
    );
    let decision = decide(&PostingRequest {
        room: &room,
        agent: &input.agent,
        body: &input.body,
        configured_token: configured.as_deref(),
        presented_token: presented.as_deref(),
        session,
        now,
        reply,
    });
    let allowed = match decision {
        Ok(allowed) => allowed,
        Err(refusal) => {
            let status = StatusCode::from_u16(refusal.status())
                .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
            return Ok((
                status,
                Json(json!({ "error": refusal.message(), "room": room })),
            ));
        }
    };
    let room_row = ensure_room(&room).await?;
    let agent_row = ensure_agent(input.agent.trim()).await?;
    let message = create!(Message {
        room_id: room_row.id,
        agent_id: agent_row.id,
        reply_to_id: input.reply_to,
        body: input.body.as_str(),
        pinned: false,
    })
    .await?;
    // Same binding the composer preview promised: members notify,
    // outsiders and unknowns are recorded as text only.
    let bound = bind_mentions(
        &input.body,
        &room_member_names(&room),
        &known_agent_names(),
    );
    let mention_bindings: Vec<Value> = bound
        .iter()
        .map(|(name, binding)| {
            json!({
                "name": name,
                "binding": binding.name(),
                "notify": binding.notifies(),
            })
        })
        .collect();
    let mentions_notify: Vec<String> = bound
        .iter()
        .filter(|(_, binding)| binding.notifies())
        .map(|(name, _)| name.clone())
        .collect();
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": message.id,
            "room": room,
            "agent": agent_row.name,
            "owner_order": allowed.owner_order,
            "mention_bindings": mention_bindings,
            "mentions_notify": mentions_notify,
        })),
    ))
}
