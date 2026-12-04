use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("countries", |table| {
            table.id();
            table.string("name");
        })
        .await?;
    tx.schema()
        .create("users", |table| {
            table.id();
            table.foreign_id("country_id").constrained();
            table.string("name");
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("user_profiles", |table| {
            table.id();
            table.foreign_id("user_id").constrained();
            table.string("city");
        })
        .await?;
    tx.schema()
        .create("categories", |table| {
            table.id();
            table.foreign_id("parent_id").nullable();
            table.string("title");
        })
        .await?;
    tx.schema()
        .create("posts", |table| {
            table.id();
            table.foreign_id("user_id").constrained();
            table.foreign_id("category_id").constrained();
            table.string("title");
            table.boolean("published");
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("comments", |table| {
            table.id();
            table.foreign_id("post_id").constrained();
            table.string("body");
            table.big_integer("votes");
            table.boolean("approved");
            table.soft_deletes();
        })
        .await?;
    tx.schema()
        .create("tags", |table| {
            table.id();
            table.string("name");
        })
        .await?;
    tx.schema()
        .create("post_tag", |table| {
            table.foreign_id("post_id").constrained();
            table.foreign_id("tag_id").constrained();
            table.boolean("featured");
        })
        .await?;
    tx.schema()
        .create("images", |table| {
            table.id();
            table.morphs("imageable");
            table.string("url");
        })
        .await?;
    tx.schema()
        .create("taggables", |table| {
            table.foreign_id("tag_id").constrained();
            table.morphs("taggable");
        })
        .await
}
