use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("refreshes", |table| {
            table.id();
            table.string("server");
            table.string("status").length(16);
            table.string("snapshot").nullable();
            table.text("failure").nullable();
            table.string("step").nullable();
            table.foreign_id("user_id").nullable().constrained().null_on_delete();
            table.timestamps();
            table.timestamp("finished_at").nullable();

            table.index(["server", "created_at"]);
        })
        .await
}
