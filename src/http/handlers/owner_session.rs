//! Owner session exchange: prove ownership once, post by session.
//!
//! `POST /api/owner/session` with the owner token (header
//! `x-owner-token` or bearer) mints a signed session token; presenting
//! a still-active session (`x-owner-session`) refreshes its idle clock
//! without extending the hard lifetime. Anything else is refused, and
//! an unconfigured server mints nothing.

use std::time::{SystemTime, UNIX_EPOCH};

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::owner::token_proves_owner;
use crate::domain::session::SESSION_LIFETIME_SECS;
use crate::domain::session_token;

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

    let minted = if token_proves_owner(
        configured.as_deref(),
        presented_token.as_deref(),
    ) {
        session_token::issue(configured.as_deref(), now)
    } else {
        session_token::refresh(
            configured.as_deref(),
            presented_session.as_deref(),
            now,
        )
    };

    match minted {
        Some(session_token) => Ok((
            StatusCode::CREATED,
            Json(json!({
                "session_token": session_token,
                "lifetime_secs": SESSION_LIFETIME_SECS,
            })),
        )),
        None => Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        )),
    }
}
