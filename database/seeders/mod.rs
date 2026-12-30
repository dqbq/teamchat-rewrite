use std::collections::HashMap;

use laravel::db::seeder;
use laravel::model::create;

use crate::domain::seed_plan;
use crate::models::{Agent, Member, Room, Task, User};

/// Seed the application's database: the test user plus the teamchat
/// rooms, roster agents, memberships and tasks from the pure seed
/// plan. Idempotent — re-running creates no duplicate rows.
#[seeder(default, without_events)]
pub async fn database() -> laravel::Result<()> {
    if User::first_where(User::email.eq("test@example.com"))
        .await?
        .is_none()
    {
        create!(User::factory() {
            name: "Test User",
            email: "test@example.com",
        })
        .await?;
    }

    let mut room_ids: HashMap<&str, u64> = HashMap::new();
    for seed in seed_plan::rooms() {
        let room = match Room::first_where(Room::name.eq(seed.name)).await? {
            Some(room) => room,
            None => {
                create!(Room {
                    name: seed.name,
                    topic: seed.topic,
                })
                .await?
            }
        };
        room_ids.insert(seed.name, room.id);
    }

    let mut agent_ids: HashMap<&str, u64> = HashMap::new();
    for seed in seed_plan::agents() {
        let agent = match Agent::first_where(Agent::name.eq(seed.name)).await? {
            Some(agent) => agent,
            None => {
                create!(Agent {
                    name: seed.name,
                    specialty: seed.specialty,
                })
                .await?
            }
        };
        agent_ids.insert(seed.name, agent.id);
    }

    for (room, agent) in seed_plan::memberships() {
        let (Some(&room_id), Some(&agent_id)) =
            (room_ids.get(room), agent_ids.get(agent))
        else {
            continue;
        };
        let existing = Member::query()
            .filter(Member::room_id.eq(room_id) & Member::agent_id.eq(agent_id))
            .first()
            .await?;
        if existing.is_none() {
            create!(Member { room_id, agent_id }).await?;
        }
    }

    let owner_id = agent_ids.get(seed_plan::TASK_OWNER).copied();
    if let Some(agent_id) = owner_id {
        for seed in seed_plan::tasks() {
            let Some(&room_id) = room_ids.get(seed.room) else {
                continue;
            };
            let existing = Task::query()
                .filter(Task::room_id.eq(room_id) & Task::title.eq(seed.title))
                .first()
                .await?;
            if existing.is_none() {
                create!(Task {
                    room_id,
                    agent_id,
                    title: seed.title,
                    status: seed.status,
                })
                .await?;
            }
        }
    }

    Ok(())
}
