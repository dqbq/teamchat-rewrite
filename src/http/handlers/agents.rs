use laravel::inertia::{self, Page, props};
use serde::Serialize;

use crate::domain::roster::AGENTS;

#[derive(Serialize)]
struct AgentSummary {
    name: &'static str,
    room: &'static str,
    specialty: &'static str,
}

pub async fn index() -> Page {
    let agents: Vec<AgentSummary> = AGENTS
        .iter()
        .map(|a| AgentSummary { name: a.name, room: a.room, specialty: a.specialty })
        .collect();
    inertia::render("Agents/Index", props! { agents => agents })
}
