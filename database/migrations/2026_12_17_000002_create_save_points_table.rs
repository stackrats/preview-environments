use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("save_points", |table| {
            table.id();
            table.foreign_id("environment_id").constrained().cascade_on_delete();
            table.string("name").length(40);
            table.string("label");
            table.foreign_id("user_id").nullable().constrained().null_on_delete();
            table.timestamps();

            table.unique(["environment_id", "name"]);
        })
        .await
}
