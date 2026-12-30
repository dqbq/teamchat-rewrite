//! Add the pin column retention planning has been waiting
//! for. Existing rows default to unpinned — honest, because
//! nobody pinned them — and from here a pinned message is
//! kept by the retention plan however old it gets.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .table("messages", |table| {
            table.boolean("pinned").default(false);
        })
        .await
}
