use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("teams", |table| {
            table.ulid("id").primary();
            table.string("name");
        })
        .await?;
    tx.schema()
        .create("members", |table| {
            table.ulid("id").primary();
            table.foreign_ulid("team_id");
            table.string("name");
        })
        .await
}
