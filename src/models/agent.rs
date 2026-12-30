use laravel::model::{HasMany, model};
use laravel::time::Timestamp;
use crate::models::{Member, Message, Task};

#[model]
pub struct Agent {
    pub id: u64,
    pub name: String,
    pub specialty: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[has_many]
    pub messages: HasMany<Message>,
    #[has_many]
    pub members: HasMany<Member>,
    #[has_many]
    pub tasks: HasMany<Task>,
}
