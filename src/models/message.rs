use laravel::model::{BelongsTo, model};
use laravel::time::Timestamp;
use crate::models::{Agent, Room};

#[model]
pub struct Message {
    pub id: u64,
    pub room_id: u64,
    pub agent_id: u64,
    pub reply_to_id: Option<u64>,
    pub body: String,
    pub pinned: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[belongs_to]
    pub room: BelongsTo<Room>,
    #[belongs_to]
    pub agent: BelongsTo<Agent>,
}
