use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::domain::room::SEEDED_ROOMS;
use crate::domain::roster::{agents_in_room, tasks_in_room};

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

#[derive(Serialize)]
struct RoomAgent {
    name: &'static str,
    specialty: &'static str,
}

#[derive(Serialize)]
struct RoomTask {
    title: &'static str,
    status: &'static str,
}

/// Chat screen for one room. Unknown rooms render the same screen with
/// `found: false` so the owner never lands on a blank page; message
/// history joins these props when database queries land.
pub async fn show(Params(name): Params<String>) -> Page {
    let found = SEEDED_ROOMS.iter().find(|(room, _)| *room == name);
    let (room_name, topic) = match found {
        Some((room, topic)) => (*room, *topic),
        None => ("", ""),
    };
    let agents: Vec<RoomAgent> = agents_in_room(room_name)
        .iter()
        .map(|a| RoomAgent { name: a.name, specialty: a.specialty })
        .collect();
    let tasks: Vec<RoomTask> = tasks_in_room(room_name)
        .iter()
        .map(|t| RoomTask { title: t.title, status: t.status })
        .collect();
    inertia::render(
        "Rooms/Show",
        props! {
            found => found.is_some(),
            requested => name,
            room => room_name,
            topic => topic,
            agents => agents,
            tasks => tasks,
        },
    )
}
