use app::support::cleaning::{self, Cleaning, Column, ForeignKey};
use app::support::database::Engine;

fn rules(text: &str) -> Cleaning {
    let mut problems = Vec::new();
    let cleaning = cleaning::parse(Some(toml::from_str(text).expect("the rules are TOML")), &mut problems);

    assert!(problems.is_empty(), "unexpected problems: {problems:?}");

    cleaning
}

fn column(table: &str, name: &str, sql_type: &str) -> Column {
    Column {
        table: table.into(),
        name: name.into(),
        sql_type: sql_type.into(),
    }
}

fn columns(pairs: &[(&str, &str)]) -> Vec<Column> {
    pairs
        .iter()
        .map(|(table, name)| column(table, name, "varchar(255)"))
        .collect()
}

fn foreign_key(table: &str, columns: &[&str], references: &str) -> ForeignKey {
    ForeignKey {
        table: table.into(),
        columns: columns.iter().map(|column| column.to_string()).collect(),
        references: references.into(),
    }
}

fn update_of<'a>(statements: &'a str, start: &str) -> &'a str {
    statements
        .lines()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("expected a line starting {start} in:\n{statements}"))
}

const RULES: &str = r#"
[tables]
countries = { name = "keep" }
orders = "keep"
audits = "empty"
users = { name = "name", email = "email", phone = "phone", street = "address", password = "password", remember_token = "null", nickname = "empty", company = { value = "O'Brien \\ Co" }, note = { sql = "LEFT(note, 0)" } }
"#;

fn backup() -> Vec<Column> {
    columns(&[
        ("audits", "id"),
        ("countries", "id"),
        ("countries", "name"),
        ("migrations", "migration"),
        ("orders", "id"),
        ("orders", "total"),
        ("sessions", "id"),
        ("sessions", "payload"),
        ("users", "id"),
        ("users", "name"),
        ("users", "email"),
        ("users", "phone"),
        ("users", "street"),
        ("users", "password"),
        ("users", "remember_token"),
        ("users", "nickname"),
        ("users", "company"),
        ("users", "note"),
    ])
}

#[test]
fn mariadb_and_mysql_cleaning_rewrites_personal_columns_and_empties_tables() {
    let cleaning = rules(RULES);

    assert!(cleaning.problems(&backup()).is_empty());

    for engine in [Engine::MariaDb, Engine::MySql] {
        let statements = cleaning.statements(&backup(), engine);
        let lines: Vec<&str> = statements.lines().collect();

        assert_eq!(lines.first(), Some(&"SET FOREIGN_KEY_CHECKS = 0;"));
        assert_eq!(lines.last(), Some(&"SET FOREIGN_KEY_CHECKS = 1;"));
        assert!(lines.contains(&"TRUNCATE TABLE `audits`;"));
        assert!(lines.contains(&"TRUNCATE TABLE `sessions`;"));
        assert!(!statements.contains("countries"));
        assert!(!statements.contains("migrations"));
        assert!(!statements.contains("orders"));

        let users = update_of(&statements, "UPDATE `users` SET ");

        for assignment in [
            "`name` = CASE WHEN `name` IS NULL THEN NULL ELSE CONCAT('Person ', `id`) END",
            "`email` = CASE WHEN `email` IS NULL THEN NULL ELSE CONCAT('person-', `id`, '@example.test') END",
            "`phone` = CASE WHEN `phone` IS NULL THEN NULL ELSE CONCAT('000 ', LPAD(CAST(`id` AS CHAR), 7, '0')) END",
            "`street` = CASE WHEN `street` IS NULL THEN NULL ELSE CONCAT(`id`, ' Example Street') END",
            "`password` = CASE WHEN `password` IS NULL THEN NULL \
             ELSE '$2y$10$92IXUNpkjO0rOQ5byMi.Ye4oKoEa3Ro9llC/.og/at2.uheWG/igi' END",
            "`remember_token` = NULL",
            "`nickname` = CASE WHEN `nickname` IS NULL THEN NULL ELSE '' END",
            r"`company` = CASE WHEN `company` IS NULL THEN NULL ELSE 'O''Brien \\ Co' END",
            "`note` = LEFT(note, 0)",
        ] {
            assert!(users.contains(assignment), "expected {assignment} in {users}");
        }
    }
}

#[test]
fn postgresql_cleaning_keeps_each_column_type_and_deletes_rows() {
    let cleaning = rules(
        r#"
        [tables]
        "audit.logs" = "empty"
        users = { email = "email", phone = "phone", age = { value = "40" }, company = { value = "O'Brien \\ Co" }, remember_token = "null" }
        "#,
    );
    let backup = vec![
        column("audit.logs", "id", "bigint"),
        column("users", "id", "bigint"),
        column("users", "email", "character varying(255)"),
        column("users", "phone", "text"),
        column("users", "age", "smallint"),
        column("users", "company", "character varying(100)"),
        column("users", "remember_token", "character varying(100)"),
    ];

    assert!(cleaning.problems(&backup).is_empty());

    let statements = cleaning.statements(&backup, Engine::PostgreSql);
    let lines: Vec<&str> = statements.lines().collect();

    assert_eq!(lines.first(), Some(&"SET session_replication_role = replica;"));
    assert_eq!(lines.last(), Some(&"SET session_replication_role = origin;"));
    assert!(lines.contains(&r#"DELETE FROM "audit"."logs";"#));

    let users = update_of(&statements, r#"UPDATE "users" SET "#);

    for assignment in [
        r#""email" = CASE WHEN "email" IS NULL THEN NULL ELSE CAST(CONCAT('person-', "id", '@example.test') AS character varying(255)) END"#,
        r#""phone" = CASE WHEN "phone" IS NULL THEN NULL ELSE CAST(CONCAT('000 ', LPAD(CAST("id" AS TEXT), 7, '0')) AS text) END"#,
        r#""age" = CASE WHEN "age" IS NULL THEN NULL ELSE CAST('40' AS smallint) END"#,
        r#""company" = CASE WHEN "company" IS NULL THEN NULL ELSE CAST('O''Brien \ Co' AS character varying(100)) END"#,
        r#""remember_token" = NULL"#,
    ] {
        assert!(users.contains(assignment), "expected {assignment} in {users}");
    }
}

#[test]
fn sqlite_cleaning_joins_text_without_concat_and_deletes_rows() {
    let cleaning = rules(RULES);
    let statements = cleaning.statements(&backup(), Engine::Sqlite);
    let lines: Vec<&str> = statements.lines().collect();

    assert_eq!(lines.first(), Some(&"PRAGMA foreign_keys = OFF;"));
    assert_eq!(lines.last(), Some(&"PRAGMA foreign_keys = ON;"));
    assert!(lines.contains(&r#"DELETE FROM "audits";"#));
    assert!(lines.contains(&r#"DELETE FROM "sessions";"#));

    let users = update_of(&statements, r#"UPDATE "users" SET "#);

    for assignment in [
        r#""name" = CASE WHEN "name" IS NULL THEN NULL ELSE 'Person ' || "id" END"#,
        r#""email" = CASE WHEN "email" IS NULL THEN NULL ELSE 'person-' || "id" || '@example.test' END"#,
        r#""phone" = CASE WHEN "phone" IS NULL THEN NULL ELSE '000 ' || substr('0000000' || "id", -7) END"#,
        r#""street" = CASE WHEN "street" IS NULL THEN NULL ELSE "id" || ' Example Street' END"#,
        r#""company" = CASE WHEN "company" IS NULL THEN NULL ELSE 'O''Brien \ Co' END"#,
        r#""remember_token" = NULL"#,
    ] {
        assert!(users.contains(assignment), "expected {assignment} in {users}");
    }
}

#[test]
fn tables_nobody_mentioned_stop_the_clean() {
    let backup = columns(&[
        ("users", "id"),
        ("invoices", "id"),
        ("payments", "id"),
        ("jobs", "payload"),
    ]);
    let cleaning = rules(r#"tables = { users = "keep" }"#);

    let problems = cleaning.problems(&backup);

    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("invoices, payments"), "{problems:?}");
}

#[test]
fn columns_that_look_personal_must_be_mentioned() {
    let backup = columns(&[
        ("contacts", "id"),
        ("contacts", "first_name"),
        ("contacts", "mobile_number"),
        ("contacts", "date_of_birth"),
        ("contacts", "work_email_address"),
        ("contacts", "created_at"),
        ("countries", "name"),
    ]);
    let cleaning = rules(r#"tables = { contacts = { first_name = "name" }, countries = "keep" }"#);

    let problems = cleaning.problems(&backup).join("\n");

    assert!(problems.contains("`contacts.mobile_number` looks like"));
    assert!(problems.contains("`contacts.date_of_birth` looks like"));
    assert!(problems.contains("`contacts.work_email_address` looks like"));
    assert!(problems.contains("`countries.name` looks like"));
    assert!(!problems.contains("first_name"));
    assert!(!problems.contains("created_at"));
}

#[test]
fn rules_must_match_the_backup() {
    let backup = columns(&[("users", "id"), ("users", "email"), ("logins", "email")]);
    let cleaning = rules(r#"tables = { users = { email = "email", fax = "null" }, logins = { email = "email" } }"#);

    let problems = cleaning.problems(&backup).join("\n");

    assert!(problems.contains("`cleaning.tables.users.fax` names a column the backup's users table doesn't have"));
    assert!(problems.contains("`cleaning.tables.logins.email` needs an `id` column"));
}

#[test]
fn backups_with_triggers_are_not_cleaned() {
    let problems = cleaning::trigger_problems(&[("users".into(), "copy_old_emails".into())]);

    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("`copy_old_emails`"));
}

#[test]
fn rows_left_pointing_at_an_emptied_table_stop_the_clean() {
    let cleaning = rules(
        r#"
        [tables]
        users = "empty"
        orders = "keep"
        logins = "empty"
        notes = { user_id = "null" }
        assignments = { user_id = "null", team_id = "keep" }
        teams = "keep"
        "#,
    );
    let keys = [
        foreign_key("orders", &["user_id"], "users"),
        foreign_key("logins", &["user_id"], "users"),
        foreign_key("notes", &["user_id"], "users"),
        foreign_key("assignments", &["user_id", "team_id"], "users"),
        foreign_key("orders", &["team_id"], "teams"),
    ];

    let problems = cleaning.foreign_key_problems(&keys);

    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("the orders table points at rows in users, which is emptied"));
    assert!(problems[0].contains("set user_id to \"null\" under [cleaning.tables.orders]"));
    assert!(problems[1].contains("set user_id and team_id to \"null\" under [cleaning.tables.assignments]"));
}

#[test]
fn mistakes_in_the_rules_are_explained() {
    let mut problems = Vec::new();
    let text = r#"
        surprise = true

        [tables]
        users = { email = "scramble", phone = { value = "1", sql = "NULL" }, notes = 3 }
        "bad name" = "keep"
        "too.many.dots" = "keep"
        "audit.logs" = "keep"
        orders = 12
    "#;

    cleaning::parse(Some(toml::from_str(text).unwrap()), &mut problems);
    let problems = problems.join("\n");

    for expected in [
        "`cleaning.surprise` isn't a setting",
        "`cleaning.tables.users.email` is \"scramble\"",
        "`cleaning.tables.users.phone` must be { value = \"...\" } or { sql = \"...\" }",
        "`cleaning.tables.users.notes` must be text",
        "`cleaning.tables.bad name`: table names use",
        "`cleaning.tables.too.many.dots`: table names use",
        "`cleaning.tables.orders` is 12",
    ] {
        assert!(problems.contains(expected), "expected {expected} in:\n{problems}");
    }

    assert!(!problems.contains("audit.logs"));
}

#[test]
fn the_backup_layout_is_read_from_the_database_output() {
    assert_eq!(
        cleaning::parse_columns_output("users\tid\tbigint\r\nusers\temail\tvarchar(255)\n\nbroken line\n"),
        vec![
            column("users", "id", "bigint"),
            column("users", "email", "varchar(255)")
        ]
    );
    assert_eq!(
        cleaning::parse_triggers_output("users\tcopy_old_emails\n"),
        vec![("users".to_string(), "copy_old_emails".to_string())]
    );
    assert_eq!(
        cleaning::parse_foreign_keys_output("assignments\tuser_id,team_id\tusers\n"),
        vec![foreign_key("assignments", &["user_id", "team_id"], "users")]
    );
}
