use laravel::inertia::{self, Page, props};
use serde::Serialize;

use crate::domain::room::SEEDED_ROOMS;

#[derive(Serialize)]
struct RoomSummary {
    name: &'static str,
    topic: &'static str,
}

pub async fn index() -> Page {
    let rooms: Vec<RoomSummary> = SEEDED_ROOMS
        .iter()
        .map(|(name, topic)| RoomSummary { name, topic })
        .collect();
    inertia::render("Rooms/Index", props! { rooms => rooms })
}
