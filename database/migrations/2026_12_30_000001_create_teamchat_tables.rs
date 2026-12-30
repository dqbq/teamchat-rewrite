use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema().create("rooms", |table| {
        table.id();
        table.string("name").unique();
        table.string("topic");
        table.timestamps();
    }).await?;
    tx.schema().create("agents", |table| {
        table.id();
        table.string("name").unique();
        table.string("specialty");
        table.timestamps();
    }).await?;
    tx.schema().create("members", |table| {
        table.id();
        table.foreign_id("room_id").constrained().cascade_on_delete();
        table.foreign_id("agent_id").constrained().cascade_on_delete();
        table.timestamps();
        table.unique(["room_id", "agent_id"]);
    }).await?;
    tx.schema().create("messages", |table| {
        table.id();
        table.foreign_id("room_id").constrained().cascade_on_delete();
        table.foreign_id("agent_id").constrained().cascade_on_delete();
        table.unsigned_big_integer("reply_to_id").nullable();
        table.text("body");
        table.timestamps();
        table.index(["room_id", "id"]);
    }).await?;
    tx.schema().create("tasks", |table| {
        table.id();
        table.foreign_id("room_id").constrained().cascade_on_delete();
        table.foreign_id("agent_id").constrained().cascade_on_delete();
        table.string("title");
        table.string("status").default("open");
        table.timestamps();
    }).await
}
