use laravel::inertia::{self, Page, props};
use serde::Serialize;

use crate::domain::roster::TASKS;

#[derive(Serialize)]
struct TaskSummary {
    room: &'static str,
    title: &'static str,
    status: &'static str,
}

pub async fn index() -> Page {
    let tasks: Vec<TaskSummary> = TASKS
        .iter()
        .map(|t| TaskSummary { room: t.room, title: t.title, status: t.status })
        .collect();
    inertia::render("Tasks/Index", props! { tasks => tasks })
}
