//! Composer preview API: the draft rules over HTTP, read-only.
//!
//! The handler is thin over `domain::composer`: it resolves the reply
//! target's body when one is named, then returns exactly the view the
//! domain decided. It writes nothing and grants no posting permission
//! — `domain::posting` still owns that gate at store time — so a
//! preview can never become a back door around the owner proof.

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::composer::{DraftState, compose};
use crate::domain::roster::is_known_room;
use crate::models::Message;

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
    let (reply_body, reply_found) = match input.reply_to {
        Some(reply_to) => match Message::find(reply_to).await? {
            Some(target) => (Some(target.body), true),
            None => (None, false),
        },
        None => (None, false),
    };
    let view = compose(input.body.as_deref().unwrap_or(""), reply_body.as_deref());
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
            "reply_preview": view.reply_preview,
            "reply_found": reply_found,
        })),
    ))
}
