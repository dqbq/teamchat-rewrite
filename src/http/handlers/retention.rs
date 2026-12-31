//! Retention plan API: what would leave the hot rooms, and
//! why — owner-only, deletes nothing: `index` plans under the
//! live policy, `preview` judges a proposed policy against
//! it and returns the delta, `forecast` judges which rows
//! cross a window within a horizon — still plan only.
//!
//! The plan is judged from live message-store rows: author
//! name (owner rows keep forever), reply count (thread roots
//! keep), and stored timestamp (age windows). Body text is
//! never read. Pins come from the store's pin column
//! (migration 000002), so `pinned_known: true`. Owner proof is the same gate as mega:
//! token or active owner session, checked before any row is
//! read.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::domain::owner::token_proves_owner;
use crate::domain::retention::{self, LiveRow, Plan, Policy};
use crate::domain::session_token;
use crate::models::{Agent, Message, Room};

/// Cap on purge-candidate ids returned: the owner confirms
/// from counts first; a thousand ids help nobody.
const PURGE_ID_CAP: usize = 100;

/// Load live rows reduced to retention facts. Reply counts
/// are tallied from `reply_to_id` across the whole store, so
/// a root answered from any room still counts as replied.
async fn live_rows() -> laravel::Result<Vec<LiveRow>> {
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
    let mut reply_counts: HashMap<u64, u32> = HashMap::new();
    for message in &messages {
        if let Some(target) = message.reply_to_id {
            *reply_counts.entry(target).or_insert(0) += 1;
        }
    }
    Ok(messages
        .iter()
        .map(|m| LiveRow {
            id: m.id as i64,
            room: room_names
                .get(&m.room_id)
                .cloned()
                .unwrap_or_else(|| format!("room-{}", m.room_id)),
            agent_name: agent_names
                .get(&m.agent_id)
                .cloned()
                .unwrap_or_default(),
            pinned: m.pinned,
            reply_count: reply_counts.get(&m.id).copied().unwrap_or(0),
            posted_at_secs: retention::parse_posted_at(&format!("{:?}", m.created_at)),
        })
        .collect())
}

fn plan_json(planned: &Plan) -> Value {
    let reasons: Vec<Value> = retention::reason_tallies(planned)
        .iter()
        .map(|(reason, count)| json!({ "reason": reason.label(), "count": count }))
        .collect();
    let purge_ids = planned.purge_candidate_ids();
    json!({
        "total": planned.total(),
        "keep": planned.keep,
        "archive": planned.archive,
        "purge_candidates": planned.purge_candidates,
        "cold_percent": planned.cold_percent(),
        "summary": retention::summary_line(planned),
        "reasons": reasons,
        "purge_candidate_ids": purge_ids.iter().take(PURGE_ID_CAP).collect::<Vec<_>>(),
        "purge_candidate_ids_truncated": purge_ids.len() > PURGE_ID_CAP,
    })
}

fn owner_proved(request: &Request, now: i64) -> bool {
    let configured = std::env::var("TEAMCHAT_OWNER_TOKEN").ok();
    let presented_token = request
        .header("x-owner-token")
        .map(str::to_owned)
        .or_else(|| request.bearer_token().map(str::to_owned));
    let presented_session = request.header("x-owner-session").map(str::to_owned);
    token_proves_owner(configured.as_deref(), presented_token.as_deref())
        || session_token::verify(configured.as_deref(), presented_session.as_deref(), now)
            .is_some()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub async fn index(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }

    let policy = Policy::default();
    let rows = live_rows().await?;
    let planned = retention::plan(&retention::facts_from_live(&rows), policy, now);
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_plan = retention::plan_room(&rows, room, policy, now);
            json!({
                "room": room,
                "total": room_plan.total(),
                "keep": room_plan.keep,
                "archive": room_plan.archive,
                "purge_candidates": room_plan.purge_candidates,
                "cold_percent": room_plan.cold_percent(),
                "summary": retention::summary_line(&room_plan),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "live_message_facts": true,
            "pinned_known": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
                "owner_messages": "keep_forever",
                "pinned_messages": "keep",
                "replied_messages": "keep",
                "unknown_age": "keep",
            },
            "plan": plan_json(&planned),
            "rooms": rooms,
        })),
    ))
}

#[laravel::input]
pub struct RetentionPreview {
    #[serde(default)]
    hot_days: Option<i64>,
    #[serde(default)]
    archive_days: Option<i64>,
}

/// Judge a proposed retention policy against the live one
/// over the same rows. Owner proof first, exactly as
/// `index`; a refused request reads nothing. The reply
/// carries both plans and the judged delta (newly cold /
/// newly kept ids, capped like purge ids) and deletes
/// nothing — applying a policy stays a separate owner act.
pub async fn preview(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let input: RetentionPreview = request.parse()?;
    let (proposed_policy, normalised) =
        retention::preview_policy(input.hot_days, input.archive_days);
    let baseline_policy = Policy::default();
    let rows = live_rows().await?;
    let facts = retention::facts_from_live(&rows);
    let baseline = retention::plan(&facts, baseline_policy, now);
    let proposed = retention::plan(&facts, proposed_policy, now);
    let delta = retention::plan_delta(&baseline, &proposed);
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "normalised": normalised,
            "baseline_policy": {
                "hot_days": baseline_policy.hot_days,
                "archive_days": baseline_policy.archive_days,
            },
            "proposed_policy": {
                "hot_days": proposed_policy.hot_days,
                "archive_days": proposed_policy.archive_days,
            },
            "baseline": plan_json(&baseline),
            "proposed": plan_json(&proposed),
            "delta": {
                "keep_delta": delta.keep_delta,
                "archive_delta": delta.archive_delta,
                "purge_delta": delta.purge_delta,
                "changed": delta.changed,
                "newly_cold_ids": delta.newly_cold_ids.iter().take(PURGE_ID_CAP).collect::<Vec<_>>(),
                "newly_cold_truncated": delta.newly_cold_ids.len() > PURGE_ID_CAP,
                "newly_kept_ids": delta.newly_kept_ids.iter().take(PURGE_ID_CAP).collect::<Vec<_>>(),
                "newly_kept_truncated": delta.newly_kept_ids.len() > PURGE_ID_CAP,
                "summary": delta.summary_line(),
            },
        })),
    ))
}

#[laravel::input]
pub struct RetentionForecast {
    #[serde(default)]
    horizon_days: Option<i64>,
}

/// Judge which rows cross a retention window within the
/// proposed horizon under the live policy. Owner proof
/// first, exactly as `index`; a refused request reads
/// nothing. Crossing ids are capped like purge ids, the
/// horizon is clamped toward a sane window, and nothing is
/// deleted or moved — this only answers "what leaves the
/// hot rooms soon".
pub async fn forecast(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let input: RetentionForecast = request.parse()?;
    let (horizon_days, normalised) = retention::forecast_horizon(input.horizon_days);
    let policy = Policy::default();
    let rows = live_rows().await?;
    let facts = retention::facts_from_live(&rows);
    let judged = retention::forecast(&facts, policy, now, horizon_days);
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_facts = retention::facts_from_live(&room_rows);
            let room_forecast = retention::forecast(&room_facts, policy, now, horizon_days);
            json!({
                "room": room,
                "crossing": room_forecast.crossing(),
                "crossing_to_archive": room_forecast.crossing_to_archive_ids.len(),
                "crossing_to_purge": room_forecast.crossing_to_purge_ids.len(),
                "already_cold": room_forecast.already_cold,
                "stays_hot": room_forecast.stays_hot,
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "normalised": normalised,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "forecast": {
                "horizon_days": judged.horizon_days,
                "crossing": judged.crossing(),
                "crossing_to_archive": judged.crossing_to_archive_ids.len(),
                "crossing_to_purge": judged.crossing_to_purge_ids.len(),
                "crossing_to_archive_ids": judged.crossing_to_archive_ids.iter().take(PURGE_ID_CAP).collect::<Vec<_>>(),
                "crossing_to_archive_truncated": judged.crossing_to_archive_ids.len() > PURGE_ID_CAP,
                "crossing_to_purge_ids": judged.crossing_to_purge_ids.iter().take(PURGE_ID_CAP).collect::<Vec<_>>(),
                "crossing_to_purge_truncated": judged.crossing_to_purge_ids.len() > PURGE_ID_CAP,
                "already_cold": judged.already_cold,
                "stays_hot": judged.stays_hot,
                "next_crossing_secs": judged.next_crossing_secs,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

#[laravel::input]
pub struct RetentionTimeline {
    #[serde(default)]
    horizon_days: Option<i64>,
    #[serde(default)]
    bucket_days: Option<i64>,
}

/// Judge when crossings land within the proposed horizon,
/// bucketed by the proposed width, under the live policy.
/// Owner proof first, exactly as `index`; a refused request
/// reads nothing. Buckets carry counts only — ids stay with
/// forecast/plan — horizon and width are clamped toward
/// sane windows, per-room crossing totals ride along, and
/// nothing is deleted or moved.
pub async fn timeline(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let input: RetentionTimeline = request.parse()?;
    let (horizon_days, horizon_normalised) = retention::forecast_horizon(input.horizon_days);
    let (bucket_days, bucket_normalised) = retention::timeline_bucket_days(input.bucket_days);
    let policy = Policy::default();
    let rows = live_rows().await?;
    let facts = retention::facts_from_live(&rows);
    let judged = retention::timeline(&facts, policy, now, horizon_days, bucket_days);
    let buckets: Vec<Value> = judged
        .buckets
        .iter()
        .map(|bucket| {
            json!({
                "start_day": bucket.start_day,
                "end_day": bucket.end_day,
                "crossing": bucket.crossing(),
                "to_archive": bucket.to_archive,
                "to_purge": bucket.to_purge,
            })
        })
        .collect();
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_facts = retention::facts_from_live(&room_rows);
            let room_timeline =
                retention::timeline(&room_facts, policy, now, horizon_days, bucket_days);
            json!({
                "room": room,
                "crossing": room_timeline.crossing(),
                "already_cold": room_timeline.already_cold,
                "stays_hot": room_timeline.stays_hot,
                "beyond_horizon": room_timeline.beyond_horizon,
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "normalised": horizon_normalised || bucket_normalised,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "timeline": {
                "horizon_days": judged.horizon_days,
                "bucket_days": judged.bucket_days,
                "crossing": judged.crossing(),
                "already_cold": judged.already_cold,
                "stays_hot": judged.stays_hot,
                "beyond_horizon": judged.beyond_horizon,
                "buckets": buckets,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

/// Judge the store's age shape under the live policy:
/// fixed age bands split by current fate, counts only.
/// Owner proof first, exactly as `index`; a refused
/// request reads nothing. Unknown-age rows are counted
/// separately, per-room totals ride along, and nothing
/// is deleted or moved.
pub async fn cohorts(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let facts = retention::facts_from_live(&rows);
    let judged = retention::cohorts(&facts, policy, now);
    let bands: Vec<Value> = judged
        .bands
        .iter()
        .map(|band| {
            json!({
                "label": band.label(),
                "start_day": band.start_day,
                "end_day": band.end_day,
                "total": band.total(),
                "keep": band.keep,
                "archive": band.archive,
                "purge_candidates": band.purge_candidates,
            })
        })
        .collect();
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_facts = retention::facts_from_live(&room_rows);
            let room_cohorts = retention::cohorts(&room_facts, policy, now);
            json!({
                "room": room,
                "total": room_cohorts.total(),
                "unknown_age": room_cohorts.unknown_age,
                "largest_band": room_cohorts.largest_band().map(|b| b.label()),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "cohorts": {
                "total": judged.total(),
                "unknown_age": judged.unknown_age,
                "bands": bands,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

/// Judge the store split by author under the live policy:
/// owner first, busiest agents next, tail folded into
/// `other_agents`, counts only. Owner proof first, exactly
/// as `index`; a refused request reads nothing. Per-room
/// totals ride along, and nothing is deleted or moved.
pub async fn authors(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::authors(&rows, policy, now);
    let authors: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "name": row.name,
                "owner": row.owner,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "cold": row.cold(),
            })
        })
        .collect();
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_authors = retention::authors(&room_rows, policy, now);
            json!({
                "room": room,
                "total": room_authors.total(),
                "distinct_authors": room_authors.distinct_authors,
                "cold": room_authors.cold(),
                "largest_author": room_authors.largest_author().map(|r| r.name.clone()),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "authors": {
                "total": judged.total(),
                "distinct_authors": judged.distinct_authors,
                "cold": judged.cold(),
                "rows": authors,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

/// Judge the store split by thread shape under the live
/// policy: owner, pinned, thread roots, then plain rows,
/// counts only. Owner proof first, exactly as `index`; a
/// refused request reads nothing. Per-room totals ride
/// along, and nothing is deleted or moved.
pub async fn threads(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::threads(&rows, policy, now);
    let shapes: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "shape": row.shape,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "cold": row.cold(),
            })
        })
        .collect();
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_threads = retention::threads(&room_rows, policy, now);
            json!({
                "room": room,
                "total": room_threads.total(),
                "protected": room_threads.protected(),
                "cold": room_threads.cold(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "threads": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "rows": shapes,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

/// Judge the store split by retention reason under the
/// live policy: the audit trail behind every keep, archive
/// and purge candidate, counts only. Owner proof first,
/// exactly as `threads`; a refused request reads nothing.
/// Per-room totals ride along, nothing is deleted.
pub async fn reasons(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::reasons(&rows, policy, now);
    let reason_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "reason": row.reason,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "cold": row.cold(),
            })
        })
        .collect();
    let rooms: Vec<Value> = retention::live_rooms(&rows)
        .iter()
        .map(|room| {
            let room_rows: Vec<LiveRow> =
                rows.iter().filter(|r| &r.room == room).cloned().collect();
            let room_reasons = retention::reasons(&room_rows, policy, now);
            json!({
                "room": room,
                "total": room_reasons.total(),
                "protected": room_reasons.protected(),
                "cold": room_reasons.cold(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "reasons": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "rows": reason_rows,
                "summary": judged.summary_line(),
            },
            "rooms": rooms,
        })),
    ))
}

/// Judge the store split by room under the live policy:
/// which room carries cold pressure, protected share per
/// room. Owner-only, counts only, deletes nothing.
pub async fn rooms(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::rooms(&rows, policy, now);
    let room_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "room": row.room,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "rooms": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_room": judged.coldest_room().map(|r| r.room.clone()),
                "rows": room_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC hour band under the live
/// policy: when cold pressure was created, protected share
/// per band. Owner-only, counts only, deletes nothing.
pub async fn hours(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hours(&rows, policy, now);
    let hour_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "band": row.band,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "hours": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_band": judged.coldest_band().map(|r| r.band),
                "rows": hour_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC weekday under the live
/// policy: which days create cold pressure, protected share
/// per day. Owner-only, counts only, deletes nothing.
pub async fn weekdays(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::weekdays(&rows, policy, now);
    let day_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "day": row.day,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "weekdays": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_day": judged.coldest_day().map(|r| r.day),
                "rows": day_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC calendar month under the
/// live policy: which months create cold pressure, protected
/// share per month. Owner-only, counts only, deletes
/// nothing.
pub async fn months(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::months(&rows, policy, now);
    let month_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "month": row.month,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "months": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_month": judged.coldest_month().map(|r| r.month),
                "rows": month_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC calendar quarter under the
/// live policy: which quarters create cold pressure,
/// protected share per quarter. Owner-only, counts only,
/// deletes nothing.
pub async fn quarters(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::quarters(&rows, policy, now);
    let quarter_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "quarter": row.quarter,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "quarters": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_quarter": judged.coldest_quarter().map(|r| r.quarter),
                "rows": quarter_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC calendar year under the
/// live policy: which years create cold pressure,
/// protected share per year. Owner-only, counts only,
/// deletes nothing.
pub async fn years(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::years(&rows, policy, now);
    let year_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "year": row.year,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "years": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_year": judged.coldest_year().map(|r| r.year.clone()),
                "rows": year_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC decade under the live
/// policy: which decades create cold pressure, protected
/// share per decade. Owner-only, counts only, deletes
/// nothing.
pub async fn decades(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::decades(&rows, policy, now);
    let decade_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "decade": row.decade,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "decades": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_decade": judged.coldest_decade().map(|r| r.decade.clone()),
                "rows": decade_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC calendar half under the
/// live policy: which half-years create cold pressure,
/// protected share per half. Owner-only, counts only,
/// deletes nothing.
pub async fn halves(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::halves(&rows, policy, now);
    let half_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "half": row.half,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "halves": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_half": judged.coldest_half().map(|r| r.half),
                "rows": half_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC meteorological season
/// under the live policy: which seasons create cold
/// pressure, protected share per season. Owner-only,
/// counts only, deletes nothing.
pub async fn seasons(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::seasons(&rows, policy, now);
    let season_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "season": row.season,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "seasons": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_season": judged.coldest_season().map(|r| r.season),
                "rows": season_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC century under the live
/// policy: which centuries create cold pressure, protected
/// share per century. Owner-only, counts only, deletes
/// nothing.
pub async fn centuries(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::centuries(&rows, policy, now);
    let century_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "century": row.century,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "centuries": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_century": judged.coldest_century().map(|r| r.century.as_str()),
                "rows": century_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC millennium under the live
/// policy: which millennia create cold pressure, protected
/// share per millennium. Owner-only, counts only, deletes
/// nothing.
pub async fn millennia(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::millennia(&rows, policy, now);
    let millennium_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "millennium": row.millennium,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "millennia": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_millennium": judged.coldest_millennium().map(|r| r.millennium.as_str()),
                "rows": millennium_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC era under the live policy:
/// which eras create cold pressure, protected share per
/// era. Owner-only, counts only, deletes nothing.
pub async fn eras(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::eras(&rows, policy, now);
    let era_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "era": row.era,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "eras": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_era": judged.coldest_era().map(|r| r.era),
                "rows": era_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC day of month under the
/// live policy: which month-days create cold pressure,
/// protected share per day. Owner-only, counts only,
/// deletes nothing.
pub async fn days_of_month(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::days_of_month(&rows, policy, now);
    let day_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "day": row.day,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "days_of_month": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_day": judged.coldest_day().map(|r| r.day),
                "rows": day_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC minute of hour under the
/// live policy: which minutes create cold pressure,
/// protected share per minute. Owner-only, counts only,
/// deletes nothing.
pub async fn minutes_of_hour(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::minutes_of_hour(&rows, policy, now);
    let minute_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "minute": row.minute,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "minutes_of_hour": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_minute": judged.coldest_minute().map(|r| r.minute),
                "rows": minute_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC second of minute under the
/// live policy: which seconds create cold pressure,
/// protected share per second. Owner-only, counts only,
/// deletes nothing.
pub async fn seconds_of_minute(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::seconds_of_minute(&rows, policy, now);
    let second_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "second": row.second,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "seconds_of_minute": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_second": judged.coldest_second().map(|r| r.second),
                "rows": second_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC week of month under the
/// live policy: which month-weeks create cold pressure,
/// protected share per week. Owner-only, counts only,
/// deletes nothing.
pub async fn weeks_of_month(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::weeks_of_month(&rows, policy, now);
    let week_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "week": row.week,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "weeks_of_month": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_week": judged.coldest_week().map(|r| r.week),
                "rows": week_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC ISO week of year under the
/// live policy: which year-weeks create cold pressure,
/// protected share per week. Owner-only, counts only,
/// deletes nothing.
pub async fn weeks_of_year(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::weeks_of_year(&rows, policy, now);
    let week_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "week": row.week,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "weeks_of_year": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_week": judged.coldest_week().map(|r| r.week),
                "rows": week_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by retention-window age band
/// under the live policy: which age bands create cold
/// pressure, protected share per band. Owner-only, counts
/// only, deletes nothing.
pub async fn windows(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::retention_windows(&rows, policy, now);
    let window_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "window": row.window,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "windows": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_window": judged.coldest_window().map(|r| r.window),
                "rows": window_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC day of year under the
/// live policy: which calendar days create cold pressure,
/// protected share per day. Owner-only, counts only,
/// deletes nothing.
pub async fn days_of_year(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::days_of_year(&rows, policy, now);
    let day_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "day": row.day,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "days_of_year": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_day": judged.coldest_day().map(|r| r.day),
                "rows": day_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC hour of week under the
/// live policy: which weekly hours create cold pressure,
/// protected share per hour. Owner-only, counts only,
/// deletes nothing.
pub async fn hours_of_week(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "owner proof required" })),
        ));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hours_of_week(&rows, policy, now);
    let hour_rows: Vec<Value> = judged
        .rows
        .iter()
        .map(|row| {
            json!({
                "hour": row.hour,
                "total": row.total(),
                "keep": row.keep,
                "archive": row.archive,
                "purge_candidates": row.purge_candidates,
                "protected": row.protected,
                "cold": row.cold(),
                "cold_permille": row.cold_permille(),
            })
        })
        .collect();
    Ok((
        StatusCode::OK,
        Json(json!({
            "source": "live_message_store",
            "deletes_nothing": true,
            "policy": {
                "hot_days": policy.hot_days,
                "archive_days": policy.archive_days,
            },
            "hours_of_week": {
                "total": judged.total(),
                "protected": judged.protected(),
                "cold": judged.cold(),
                "coldest_hour": judged.coldest_hour().map(|r| r.hour),
                "rows": hour_rows,
                "summary": judged.summary_line(),
            },
        })),
    ))
}

/// Judge the store split by UTC minute of day: which
/// daily minutes create cold pressure, protected share
/// per minute. Owner-only, counts only, deletes nothing.
pub async fn minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::minutes_of_day(&rows, policy, now);
    let minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "minute": row.minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_minute": judged.coldest_minute().map(|r| r.minute.clone()),
            "rows": minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC quarter-hour of day:
/// which daily quarter-hours create cold pressure,
/// protected share per quarter-hour. Owner-only,
/// counts only, deletes nothing.
pub async fn quarter_hours_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::quarter_hours_of_day(&rows, policy, now);
    let quarter_hour_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "quarter_hour": row.quarter_hour, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "quarter_hours_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_quarter_hour": judged.coldest_quarter_hour().map(|r| r.quarter_hour.clone()),
            "rows": quarter_hour_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC half-hour of day:
/// which daily half-hours create cold pressure,
/// protected share per half-hour. Owner-only,
/// counts only, deletes nothing.
pub async fn half_hours_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::half_hours_of_day(&rows, policy, now);
    let half_hour_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "half_hour": row.half_hour, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "half_hours_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_half_hour": judged.coldest_half_hour().map(|r| r.half_hour.clone()),
            "rows": half_hour_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC five-minute of day:
/// which daily five-minutes create cold pressure,
/// protected share per five-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::five_minutes_of_day(&rows, policy, now);
    let five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "five_minute": row.five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_five_minute": judged.coldest_five_minute().map(|r| r.five_minute.clone()),
            "rows": five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC ten-minute of day:
/// which daily ten-minutes create cold pressure,
/// protected share per ten-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn ten_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::ten_minutes_of_day(&rows, policy, now);
    let ten_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "ten_minute": row.ten_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "ten_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_ten_minute": judged.coldest_ten_minute().map(|r| r.ten_minute.clone()),
            "rows": ten_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC fifteen-minute of day:
/// which daily fifteen-minutes create cold pressure,
/// protected share per fifteen-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn fifteen_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::fifteen_minutes_of_day(&rows, policy, now);
    let fifteen_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "fifteen_minute": row.fifteen_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "fifteen_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_fifteen_minute": judged.coldest_fifteen_minute().map(|r| r.fifteen_minute.clone()),
            "rows": fifteen_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC twenty-minute of day:
/// which daily twenty-minutes create cold pressure,
/// protected share per twenty-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn twenty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::twenty_minutes_of_day(&rows, policy, now);
    let twenty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "twenty_minute": row.twenty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "twenty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_twenty_minute": judged.coldest_twenty_minute().map(|r| r.twenty_minute.clone()),
            "rows": twenty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC thirty-minute of day:
/// which daily thirty-minutes create cold pressure,
/// protected share per thirty-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn thirty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::thirty_minutes_of_day(&rows, policy, now);
    let thirty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "thirty_minute": row.thirty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "thirty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_thirty_minute": judged.coldest_thirty_minute().map(|r| r.thirty_minute.clone()),
            "rows": thirty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC forty-minute of day:
/// which daily forty-minutes create cold pressure,
/// protected share per forty-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn forty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::forty_minutes_of_day(&rows, policy, now);
    let forty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "forty_minute": row.forty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "forty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_forty_minute": judged.coldest_forty_minute().map(|r| r.forty_minute.clone()),
            "rows": forty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC forty-five-minute of day:
/// which daily forty-five-minutes create cold pressure,
/// protected share per forty-five-minute. Owner-only,
/// counts only, deletes nothing.
pub async fn forty_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::forty_five_minutes_of_day(&rows, policy, now);
    let forty_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "forty_five_minute": row.forty_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "forty_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_forty_five_minute": judged.coldest_forty_five_minute().map(|r| r.forty_five_minute.clone()),
            "rows": forty_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC fifty-minute of day:
/// which daily fifty-minutes create cold pressure,
/// protected share per fifty-minute. Fifty does not
/// divide 1440, so the final bucket is partial
/// (23:20-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn fifty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::fifty_minutes_of_day(&rows, policy, now);
    let fifty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "fifty_minute": row.fifty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "fifty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_fifty_minute": judged.coldest_fifty_minute().map(|r| r.fifty_minute.clone()),
            "rows": fifty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC fifty-five-minute of day:
/// which daily fifty-five-minutes create cold pressure,
/// protected share per fifty-five-minute. Fifty-five does not
/// divide 1440, so the final bucket is partial
/// (23:50-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn fifty_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::fifty_five_minutes_of_day(&rows, policy, now);
    let fifty_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "fifty_five_minute": row.fifty_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "fifty_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_fifty_five_minute": judged.coldest_fifty_five_minute().map(|r| r.fifty_five_minute.clone()),
            "rows": fifty_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC sixty-five-minute of day:
/// which daily sixty-five-minutes create cold pressure,
/// protected share per sixty-five-minute. Sixty-five does not
/// divide 1440, so the final bucket is partial
/// (23:50-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn sixty_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::sixty_five_minutes_of_day(&rows, policy, now);
    let sixty_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "sixty_five_minute": row.sixty_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "sixty_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_sixty_five_minute": judged.coldest_sixty_five_minute().map(|r| r.sixty_five_minute.clone()),
            "rows": sixty_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC seventy-minute of day:
/// which daily seventy-minutes create cold pressure,
/// protected share per seventy-minute. Seventy does not
/// divide 1440, so the final bucket is partial
/// (23:20-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn seventy_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::seventy_minutes_of_day(&rows, policy, now);
    let seventy_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "seventy_minute": row.seventy_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "seventy_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_seventy_minute": judged.coldest_seventy_minute().map(|r| r.seventy_minute.clone()),
            "rows": seventy_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC seventy-five-minute of day:
/// which daily seventy-five-minutes create cold pressure,
/// protected share per seventy-five-minute. Seventy-five does not
/// divide 1440, so the final bucket is partial
/// (23:45-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn seventy_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::seventy_five_minutes_of_day(&rows, policy, now);
    let seventy_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "seventy_five_minute": row.seventy_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "seventy_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_seventy_five_minute": judged.coldest_seventy_five_minute().map(|r| r.seventy_five_minute.clone()),
            "rows": seventy_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC eighty-minute of day:
/// which daily eighty-minutes create cold pressure,
/// protected share per eighty-minute. Eighty divides 1440 exactly
/// (18 buckets, no partial final bucket). Owner-only,
/// counts only, deletes nothing.
pub async fn eighty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::eighty_minutes_of_day(&rows, policy, now);
    let eighty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "eighty_minute": row.eighty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "eighty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_eighty_minute": judged.coldest_eighty_minute().map(|r| r.eighty_minute.clone()),
            "rows": eighty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC eighty-five-minute of day:
/// which daily eighty-five-minutes create cold pressure,
/// protected share per eighty-five-minute. Eighty-five does not divide 1440
/// (17 buckets, bucket 016 partial 22:40-23:59). Owner-only,
/// counts only, deletes nothing.
pub async fn eighty_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::eighty_five_minutes_of_day(&rows, policy, now);
    let eighty_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "eighty_five_minute": row.eighty_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "eighty_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_eighty_five_minute": judged.coldest_eighty_five_minute().map(|r| r.eighty_five_minute.clone()),
            "rows": eighty_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC ninety-minute of day:
/// which daily ninety-minutes create cold pressure,
/// protected share per ninety-minute. Ninety divides 1440 exactly
/// (16 buckets, final bucket partial 15 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn ninety_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::ninety_minutes_of_day(&rows, policy, now);
    let ninety_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "ninety_minute": row.ninety_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "ninety_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_ninety_minute": judged.coldest_ninety_minute().map(|r| r.ninety_minute.clone()),
            "rows": ninety_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC ninety-five-minute of day:
/// which daily ninety-five-minutes create cold pressure,
/// protected share per ninety-five-minute. Ninety-five does not divide 1440
/// (16 buckets, final bucket partial 15 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn ninety_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::ninety_five_minutes_of_day(&rows, policy, now);
    let ninety_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "ninety_five_minute": row.ninety_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "ninety_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_ninety_five_minute": judged.coldest_ninety_five_minute().map(|r| r.ninety_five_minute.clone()),
            "rows": ninety_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-minute of day:
/// which daily hundred-minutes create cold pressure,
/// protected share per hundred-minute. Hundred does not divide 1440
/// (15 buckets, final bucket partial 40 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_minutes_of_day(&rows, policy, now);
    let hundred_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_minute": row.hundred_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_minute": judged.coldest_hundred_minute().map(|r| r.hundred_minute.clone()),
            "rows": hundred_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-five-minute of day:
/// which daily hundred-five-minutes create cold pressure,
/// protected share per hundred-five-minute. Hundred-five does not divide 1440
/// (14 buckets, final bucket partial 75 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_five_minutes_of_day(&rows, policy, now);
    let hundred_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_five_minute": row.hundred_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_five_minute": judged.coldest_hundred_five_minute().map(|r| r.hundred_five_minute.clone()),
            "rows": hundred_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-ten-minute of day:
/// which daily hundred-ten-minutes create cold pressure,
/// protected share per hundred-ten-minute. Hundred-ten does not divide 1440
/// (14 buckets, final bucket partial 10 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_ten_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_ten_minutes_of_day(&rows, policy, now);
    let hundred_ten_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_ten_minute": row.hundred_ten_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_ten_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_ten_minute": judged.coldest_hundred_ten_minute().map(|r| r.hundred_ten_minute.clone()),
            "rows": hundred_ten_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-fifteen-minute of day:
/// which daily hundred-fifteen-minutes create cold pressure,
/// protected share per hundred-fifteen-minute. Hundred-fifteen does not divide 1440
/// (13 buckets, final bucket partial 60 minutes). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_fifteen_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_fifteen_minutes_of_day(&rows, policy, now);
    let hundred_fifteen_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_fifteen_minute": row.hundred_fifteen_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_fifteen_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_fifteen_minute": judged.coldest_hundred_fifteen_minute().map(|r| r.hundred_fifteen_minute.clone()),
            "rows": hundred_fifteen_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-twenty-minute of day:
/// which daily hundred-twenty-minutes create cold pressure,
/// protected share per hundred-twenty-minute. Hundred-twenty divides 1440
/// exactly (12 buckets, no partial bucket). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_twenty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_twenty_minutes_of_day(&rows, policy, now);
    let hundred_twenty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_twenty_minute": row.hundred_twenty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_twenty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_twenty_minute": judged.coldest_hundred_twenty_minute().map(|r| r.hundred_twenty_minute.clone()),
            "rows": hundred_twenty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-twenty-five-minute of day:
/// which daily hundred-twenty-five-minutes create cold pressure,
/// protected share per hundred-twenty-five-minute. Hundred-twenty-five does not divide 1440
/// (12 buckets, final bucket partial 65m). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_twenty_five_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_twenty_five_minutes_of_day(&rows, policy, now);
    let hundred_twenty_five_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_twenty_five_minute": row.hundred_twenty_five_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_twenty_five_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_twenty_five_minute": judged.coldest_hundred_twenty_five_minute().map(|r| r.hundred_twenty_five_minute.clone()),
            "rows": hundred_twenty_five_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}

/// Judge the store split by UTC hundred-thirty-minute of day:
/// which daily hundred-thirty-minutes create cold pressure,
/// protected share per hundred-thirty-minute. Hundred-thirty does not divide 1440
/// (12 buckets, final bucket partial 10m). Owner-only,
/// counts only, deletes nothing.
pub async fn hundred_thirty_minutes_of_day(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let now = now_secs();
    if !owner_proved(&request, now) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "owner proof required" }))));
    }
    let policy = Policy::default();
    let rows = live_rows().await?;
    let judged = retention::hundred_thirty_minutes_of_day(&rows, policy, now);
    let hundred_thirty_minute_rows: Vec<Value> = judged.rows.iter().filter(|row| row.total() > 0).map(|row| {
        json!({
            "hundred_thirty_minute": row.hundred_thirty_minute, "total": row.total(), "keep": row.keep,
            "archive": row.archive, "purge_candidates": row.purge_candidates,
            "protected": row.protected, "cold": row.cold(),
            "cold_permille": row.cold_permille(),
        })
    }).collect();
    Ok((StatusCode::OK, Json(json!({
        "source": "live_message_store", "deletes_nothing": true,
        "policy": { "hot_days": policy.hot_days, "archive_days": policy.archive_days },
        "hundred_thirty_minutes_of_day": {
            "total": judged.total(), "protected": judged.protected(),
            "cold": judged.cold(),
            "coldest_hundred_thirty_minute": judged.coldest_hundred_thirty_minute().map(|r| r.hundred_thirty_minute.clone()),
            "rows": hundred_thirty_minute_rows, "summary": judged.summary_line(),
        },
    }))))
}
