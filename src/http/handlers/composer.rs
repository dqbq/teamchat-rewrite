//! Composer preview API: the draft rules over HTTP, read-only.
//!
//! The handler is thin over `domain::composer`: it resolves the reply
//! target's body when one is named, then returns exactly the view the
//! domain decided. It writes nothing and grants no posting permission
//! — `domain::posting` still owns that gate at store time — so a
//! preview can never become a back door around the owner proof.

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::composer::{DraftState, compose, reply_binding};
use crate::domain::mention::bind_mentions;
use crate::domain::roster::{AGENTS, agents_in_room, is_known_room};
use crate::models::{Message, Room};

#[laravel::input]
pub struct ComposerDraft {
    // Optional: an empty draft is a real composer state, not a
    // validation error, so absence/blank must reach the domain.
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    reply_to: Option<u64>,
}

fn state_name(state: DraftState) -> &'static str {
    match state {
        DraftState::Empty => "empty",
        DraftState::Ready => "ready",
        DraftState::TooLong => "too_long",
        DraftState::TooManyMentions => "too_many_mentions",
    }
}

pub async fn store(
    Params(room): Params<String>,
    request: Request,
) -> laravel::Result<(StatusCode, Json<Value>)> {
    if !is_known_room(&room) {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "unknown room", "room": room })),
        ));
    }
    let input: ComposerDraft = request.parse()?;
    let room_id = Room::first_where(Room::name.eq(room.as_str()))
        .await?
        .map(|row| row.id)
        .unwrap_or(0);
    let (target_body, target_room_id) = match input.reply_to {
        Some(reply_to) => match Message::find(reply_to).await? {
            Some(target) => (Some(target.body), Some(target.room_id)),
            None => (None, None),
        },
        None => (None, None),
    };
    let binding = reply_binding(room_id, input.reply_to.is_some(), target_room_id);
    // Cross-room target: found, but its body stays in its own room.
    let reply_body = if binding.allows_reply() {
        target_body
    } else {
        None
    };
    let reply_found = target_room_id.is_some();
    let view = compose(input.body.as_deref().unwrap_or(""), reply_body.as_deref());
    // Mention room check over the seeded roster (the roster is the
    // source until DB member queries land); the coordinator is a
    // member of every room, outsiders/unknowns never notify.
    let mut room_members: Vec<&str> = agents_in_room(&room).iter().map(|a| a.name).collect();
    if !room_members.contains(&"brainGAS") {
        room_members.push("brainGAS");
    }
    let known_agents: Vec<&str> = AGENTS.iter().map(|a| a.name).collect();
    let mention_bindings: Vec<Value> = bind_mentions(&view.normalized, &room_members, &known_agents)
        .into_iter()
        .map(|(name, binding)| {
            json!({
                "name": name,
                "binding": binding.name(),
                "notify": binding.notifies(),
            })
        })
        .collect();
    let mentions_notify: Vec<String> = mention_bindings
        .iter()
        .filter(|entry| entry["notify"] == json!(true))
        .filter_map(|entry| entry["name"].as_str().map(str::to_string))
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "room": room,
            "normalized": view.normalized,
            "state": state_name(view.state),
            "can_send": view.state.can_send(),
            "hint": view.state.hint(),
            "bytes": view.bytes,
            "bytes_left": view.bytes_left,
            "lines": view.lines,
            "mentions": view.mentions,
            "mention_bindings": mention_bindings,
            "mentions_notify": mentions_notify,
            "reply_preview": view.reply_preview,
            "reply_found": reply_found,
            "reply_binding": binding.name(),
            "reply_allowed": binding.allows_reply(),
        })),
    ))
}
