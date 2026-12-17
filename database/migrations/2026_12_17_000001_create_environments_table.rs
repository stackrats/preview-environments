use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("environments", |table| {
            table.id();
            table.string("name").length(20);
            table.string("active_name").length(20).nullable().unique();
            table.string("server");
            table.string("status").length(16);
            table.json("sites");
            table.text("connection").nullable();
            table.integer("redis_first").nullable();
            table.foreign_id("user_id").nullable().constrained().null_on_delete();
            table.uuid("run_id").nullable();
            table.text("failure").nullable();
            table.text("notice").nullable();
            table.timestamps();
            table.timestamp("deleted_at").nullable();

            table.unique(["server", "redis_first"]);
            table.index(["status", "created_at"]);
        })
        .await
}
