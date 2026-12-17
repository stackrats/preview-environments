use std::collections::BTreeMap;

use toml::{Table, Value};

use crate::support::database::Engine;

pub const PASSWORD_HASH: &str = "$2y$10$92IXUNpkjO0rOQ5byMi.Ye4oKoEa3Ro9llC/.og/at2.uheWG/igi";

const MYSQL_COLUMNS_QUERY: &str = "SELECT c.TABLE_NAME, c.COLUMN_NAME, c.COLUMN_TYPE FROM information_schema.COLUMNS c \
    JOIN information_schema.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
    WHERE c.TABLE_SCHEMA = DATABASE() AND t.TABLE_TYPE = 'BASE TABLE' \
    ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION";

const MYSQL_TRIGGERS_QUERY: &str = "SELECT EVENT_OBJECT_TABLE, TRIGGER_NAME FROM information_schema.TRIGGERS \
    WHERE TRIGGER_SCHEMA = DATABASE() ORDER BY EVENT_OBJECT_TABLE, TRIGGER_NAME";

const POSTGRESQL_COLUMNS_QUERY: &str = "SELECT CASE WHEN n.nspname = 'public' THEN c.relname \
    ELSE n.nspname || '.' || c.relname END, a.attname, format_type(a.atttypid, a.atttypmod) \
    FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE c.relkind IN ('r', 'p') AND NOT c.relispartition AND a.attnum > 0 AND NOT a.attisdropped \
    AND n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg\\_%' \
    AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid \
    AND d.deptype = 'e') ORDER BY 1, a.attnum";

const POSTGRESQL_TRIGGERS_QUERY: &str = "SELECT CASE WHEN n.nspname = 'public' THEN c.relname \
    ELSE n.nspname || '.' || c.relname END, t.tgname FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid \
    JOIN pg_namespace n ON n.oid = c.relnamespace WHERE NOT t.tgisinternal AND t.tgenabled IN ('A', 'R') \
    UNION ALL SELECT CASE WHEN schemaname = 'public' THEN tablename ELSE schemaname || '.' || tablename END, \
    rulename FROM pg_rules WHERE schemaname NOT IN ('pg_catalog', 'information_schema') ORDER BY 1, 2";

const POSTGRESQL_FOREIGN_KEYS_QUERY: &str = "SELECT CASE WHEN cn.nspname = 'public' THEN c.relname \
    ELSE cn.nspname || '.' || c.relname END, (SELECT string_agg(a.attname, ',' ORDER BY k.position) \
    FROM unnest(con.conkey) WITH ORDINALITY AS k(number, position) \
    JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.number), \
    CASE WHEN pn.nspname = 'public' THEN p.relname ELSE pn.nspname || '.' || p.relname END \
    FROM pg_constraint con JOIN pg_class c ON c.oid = con.conrelid JOIN pg_namespace cn ON cn.oid = c.relnamespace \
    JOIN pg_class p ON p.oid = con.confrelid JOIN pg_namespace pn ON pn.oid = p.relnamespace \
    WHERE con.contype = 'f' AND con.conparentid = 0 AND cn.nspname NOT IN ('pg_catalog', 'information_schema') \
    AND cn.nspname NOT LIKE 'pg\\_%' ORDER BY 1, 2";

const SQLITE_COLUMNS_QUERY: &str = "SELECT m.name, p.name, p.type FROM sqlite_master m \
    JOIN pragma_table_info(m.name) p WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
    ORDER BY m.name, p.cid";

const SQLITE_TRIGGERS_QUERY: &str =
    "SELECT tbl_name, name FROM sqlite_master WHERE type = 'trigger' ORDER BY tbl_name, name";

const LARAVEL_TABLES_TO_KEEP: &[&str] = &["migrations"];

const LARAVEL_TABLES_TO_EMPTY: &[&str] = &[
    "cache",
    "cache_locks",
    "failed_jobs",
    "job_batches",
    "jobs",
    "password_reset_tokens",
    "password_resets",
    "personal_access_tokens",
    "pulse_aggregates",
    "pulse_entries",
    "pulse_values",
    "sessions",
    "telescope_entries",
    "telescope_entries_tags",
    "telescope_monitoring",
];

const PERSONAL_WORDS: &[&str] = &[
    "address",
    "bank",
    "birth",
    "birthday",
    "card",
    "dob",
    "email",
    "iban",
    "ip",
    "lat",
    "latitude",
    "licence",
    "license",
    "lng",
    "longitude",
    "mobile",
    "name",
    "note",
    "notes",
    "passport",
    "password",
    "phone",
    "postcode",
    "secret",
    "street",
    "suburb",
    "surname",
    "token",
    "username",
    "zip",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub table: String,
    pub name: String,
    pub sql_type: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForeignKey {
    pub table: String,
    pub columns: Vec<String>,
    pub references: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cleaning {
    pub tables: BTreeMap<String, TableRule>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TableRule {
    Keep,
    Empty,
    Columns(BTreeMap<String, ColumnRule>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColumnRule {
    Keep,
    Null,
    Blank,
    Name,
    Email,
    Phone,
    Address,
    Password,
    Value(String),
    Sql(String),
}

impl ColumnRule {
    fn uses_id(&self) -> bool {
        matches!(self, Self::Name | Self::Email | Self::Phone | Self::Address)
    }

    fn expression(&self, column: &str, sql_type: &str, engine: Engine) -> Option<String> {
        let id = quote("id", engine);
        let replacement = match self {
            Self::Keep => return None,
            Self::Null => return Some("NULL".into()),
            Self::Sql(sql) => return Some(sql.clone()),
            Self::Blank => "''".into(),
            Self::Name => concat(&["'Person '", &id], engine),
            Self::Email => concat(&["'person-'", &id, "'@example.test'"], engine),
            Self::Phone => concat(&["'000 '", &padded(&id, engine)], engine),
            Self::Address => concat(&[&id, "' Example Street'"], engine),
            Self::Password => literal(PASSWORD_HASH, engine),
            Self::Value(value) => literal(value, engine),
        };
        let replacement = match engine {
            Engine::PostgreSql => format!("CAST({replacement} AS {sql_type})"),
            Engine::MariaDb | Engine::MySql | Engine::Sqlite => replacement,
        };
        let column = quote(column, engine);

        Some(format!("CASE WHEN {column} IS NULL THEN NULL ELSE {replacement} END"))
    }
}

impl Cleaning {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    pub fn rule(&self, table: &str) -> Option<&TableRule> {
        self.tables.get(table).or_else(|| {
            if LARAVEL_TABLES_TO_KEEP.contains(&table) {
                Some(&TableRule::Keep)
            } else if LARAVEL_TABLES_TO_EMPTY.contains(&table) {
                Some(&TableRule::Empty)
            } else {
                None
            }
        })
    }

    pub fn problems(&self, columns: &[Column]) -> Vec<String> {
        let tables = by_table(columns);
        let mut problems = Vec::new();

        let unlisted: Vec<&str> = tables
            .keys()
            .copied()
            .filter(|table| self.rule(table).is_none())
            .collect();

        if !unlisted.is_empty() {
            problems.push(format!(
                "these tables aren't in [cleaning.tables], so nobody has said how to clean them: {}. \
                 Add each one with \"keep\", \"empty\" or rules for its columns.",
                unlisted.join(", ")
            ));
        }

        for (table, present) in &tables {
            let rules = match self.rule(table) {
                Some(TableRule::Columns(rules)) => Some(rules),
                Some(TableRule::Keep) => None,
                Some(TableRule::Empty) | None => continue,
            };

            for (column, rule) in rules.into_iter().flatten() {
                if !present.contains_key(column.as_str()) {
                    problems.push(format!(
                        "`cleaning.tables.{table}.{column}` names a column the backup's {table} table doesn't have"
                    ));
                } else if rule.uses_id() && !present.contains_key("id") {
                    problems.push(format!(
                        "`cleaning.tables.{table}.{column}` needs an `id` column to make fake values; \
                         use {{ value = \"...\" }} or {{ sql = \"...\" }} instead"
                    ));
                }
            }

            for column in present.keys() {
                let covered = rules.is_some_and(|rules| rules.contains_key(*column));

                if !covered && looks_personal(column) {
                    problems.push(format!(
                        "`{table}.{column}` looks like it could hold personal data. Say how to clean it under \
                         [cleaning.tables.{table}], or add {column} = \"keep\" there if it's safe"
                    ));
                }
            }
        }

        problems
    }

    pub fn foreign_key_problems(&self, keys: &[ForeignKey]) -> Vec<String> {
        keys.iter()
            .filter(|key| self.rule(&key.references) == Some(&TableRule::Empty))
            .filter(|key| match self.rule(&key.table) {
                Some(TableRule::Empty) => false,
                Some(TableRule::Columns(rules)) => !key
                    .columns
                    .iter()
                    .all(|column| rules.get(column) == Some(&ColumnRule::Null)),
                Some(TableRule::Keep) | None => true,
            })
            .map(|key| {
                format!(
                    "the {} table points at rows in {}, which is emptied, and PostgreSQL won't copy rows that \
                     point at nothing. Empty {} as well, keep {}, or set {} to \"null\" under [cleaning.tables.{}]",
                    key.table,
                    key.references,
                    key.table,
                    key.references,
                    key.columns.join(" and "),
                    key.table
                )
            })
            .collect()
    }

    pub fn statements(&self, columns: &[Column], engine: Engine) -> String {
        let tables = by_table(columns);
        let (before, after) = match engine {
            Engine::PostgreSql => (
                "SET session_replication_role = replica;",
                "SET session_replication_role = origin;",
            ),
            Engine::MariaDb | Engine::MySql => ("SET FOREIGN_KEY_CHECKS = 0;", "SET FOREIGN_KEY_CHECKS = 1;"),
            Engine::Sqlite => ("PRAGMA foreign_keys = OFF;", "PRAGMA foreign_keys = ON;"),
        };
        let mut statements = vec![before.to_owned()];

        for (table, present) in &tables {
            let name = quote_table(table, engine);

            match self.rule(table) {
                Some(TableRule::Empty) => statements.push(match engine {
                    Engine::PostgreSql | Engine::Sqlite => format!("DELETE FROM {name};"),
                    Engine::MariaDb | Engine::MySql => format!("TRUNCATE TABLE {name};"),
                }),
                Some(TableRule::Columns(rules)) => {
                    let assignments: Vec<String> = rules
                        .iter()
                        .filter_map(|(column, rule)| {
                            let sql_type = present.get(column.as_str())?;

                            rule.expression(column, sql_type, engine)
                                .map(|expression| format!("{} = {expression}", quote(column, engine)))
                        })
                        .collect();

                    if !assignments.is_empty() {
                        statements.push(format!("UPDATE {name} SET {};", assignments.join(", ")));
                    }
                }
                Some(TableRule::Keep) | None => {}
            }
        }

        statements.push(after.to_owned());
        statements.join("\n") + "\n"
    }
}

pub fn columns_query(engine: Engine) -> &'static str {
    match engine {
        Engine::MariaDb | Engine::MySql => MYSQL_COLUMNS_QUERY,
        Engine::PostgreSql => POSTGRESQL_COLUMNS_QUERY,
        Engine::Sqlite => SQLITE_COLUMNS_QUERY,
    }
}

pub fn triggers_query(engine: Engine) -> &'static str {
    match engine {
        Engine::MariaDb | Engine::MySql => MYSQL_TRIGGERS_QUERY,
        Engine::PostgreSql => POSTGRESQL_TRIGGERS_QUERY,
        Engine::Sqlite => SQLITE_TRIGGERS_QUERY,
    }
}

pub fn foreign_keys_query(engine: Engine) -> Option<&'static str> {
    match engine {
        Engine::MariaDb | Engine::MySql | Engine::Sqlite => None,
        Engine::PostgreSql => Some(POSTGRESQL_FOREIGN_KEYS_QUERY),
    }
}

pub fn parse(section: Option<Value>, problems: &mut Vec<String>) -> Cleaning {
    let Some(section) = section else {
        return Cleaning::default();
    };

    let Value::Table(mut section) = section else {
        problems.push("`cleaning` must be a table, such as [cleaning.tables.users]".into());

        return Cleaning::default();
    };

    let tables = match section.remove("tables") {
        Some(Value::Table(tables)) => tables,
        Some(_) => {
            problems.push("`cleaning.tables` must be a table".into());
            Table::new()
        }
        None => Table::new(),
    };

    for unknown in section.keys() {
        problems.push(format!(
            "`cleaning.{unknown}` isn't a setting; table rules go under [cleaning.tables]"
        ));
    }

    let tables = tables
        .into_iter()
        .filter_map(|(table, value)| {
            let path = format!("cleaning.tables.{table}");

            if !is_table_name(&table) {
                problems.push(format!(
                    "`{path}`: table names use letters, numbers, `_` and `$`, with a `.` after the schema if it \
                     isn't public"
                ));

                return None;
            }

            let rule = match value {
                Value::String(rule) if rule == "keep" => TableRule::Keep,
                Value::String(rule) if rule == "empty" => TableRule::Empty,
                Value::Table(columns) => TableRule::Columns(parse_columns(&path, columns, problems)),
                other => {
                    problems.push(format!(
                        "`{path}` is {other}; use \"keep\", \"empty\" or a table of column rules"
                    ));

                    return None;
                }
            };

            Some((table, rule))
        })
        .collect();

    Cleaning { tables }
}

fn parse_columns(path: &str, columns: Table, problems: &mut Vec<String>) -> BTreeMap<String, ColumnRule> {
    columns
        .into_iter()
        .filter_map(|(column, value)| {
            let path = format!("{path}.{column}");

            if !is_identifier(&column) {
                problems.push(format!("`{path}`: column names use letters, numbers, `_` and `$`"));

                return None;
            }

            let rule = match &value {
                Value::String(rule) => match rule.as_str() {
                    "keep" => ColumnRule::Keep,
                    "null" => ColumnRule::Null,
                    "empty" => ColumnRule::Blank,
                    "name" => ColumnRule::Name,
                    "email" => ColumnRule::Email,
                    "phone" => ColumnRule::Phone,
                    "address" => ColumnRule::Address,
                    "password" => ColumnRule::Password,
                    other => {
                        problems.push(format!(
                            "`{path}` is \"{other}\", which isn't a way to clean a column. Use keep, null, empty, \
                             name, email, phone, address, password, {{ value = \"...\" }} or {{ sql = \"...\" }}"
                        ));

                        return None;
                    }
                },
                Value::Table(table) => match (table.get("value"), table.get("sql"), table.len()) {
                    (Some(Value::String(value)), None, 1) => ColumnRule::Value(value.clone()),
                    (None, Some(Value::String(sql)), 1) if !sql.trim().is_empty() => ColumnRule::Sql(sql.clone()),
                    _ => {
                        problems.push(format!("`{path}` must be {{ value = \"...\" }} or {{ sql = \"...\" }}"));

                        return None;
                    }
                },
                _ => {
                    problems.push(format!("`{path}` must be text, such as \"null\" or \"email\""));

                    return None;
                }
            };

            Some((column, rule))
        })
        .collect()
}

pub fn trigger_problems(triggers: &[(String, String)]) -> Vec<String> {
    triggers
        .iter()
        .map(|(table, trigger)| {
            format!(
                "the {table} table has a trigger, `{trigger}`, that could copy personal data somewhere else while \
                 it's cleaned. Clean this backup another way and set already_clean = true"
            )
        })
        .collect()
}

pub fn parse_rows(output: &str) -> Vec<Vec<String>> {
    output
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

pub fn parse_columns_output(output: &str) -> Vec<Column> {
    parse_rows(output)
        .into_iter()
        .filter_map(|row| match <[String; 3]>::try_from(row) {
            Ok([table, name, sql_type]) => Some(Column { table, name, sql_type }),
            Err(_) => None,
        })
        .collect()
}

pub fn parse_triggers_output(output: &str) -> Vec<(String, String)> {
    parse_rows(output)
        .into_iter()
        .filter_map(|row| match <[String; 2]>::try_from(row) {
            Ok([table, trigger]) => Some((table, trigger)),
            Err(_) => None,
        })
        .collect()
}

pub fn parse_foreign_keys_output(output: &str) -> Vec<ForeignKey> {
    parse_rows(output)
        .into_iter()
        .filter_map(|row| match <[String; 3]>::try_from(row) {
            Ok([table, columns, references]) => Some(ForeignKey {
                table,
                columns: columns.split(',').map(str::to_owned).collect(),
                references,
            }),
            Err(_) => None,
        })
        .collect()
}

fn by_table(columns: &[Column]) -> BTreeMap<&str, BTreeMap<&str, &str>> {
    let mut tables: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();

    for column in columns {
        tables
            .entry(&column.table)
            .or_default()
            .insert(&column.name, &column.sql_type);
    }

    tables
}

fn looks_personal(column: &str) -> bool {
    let column = column.to_ascii_lowercase();

    ["email", "phone", "password", "address", "birth"]
        .iter()
        .any(|word| column.contains(word))
        || column.split('_').any(|part| PERSONAL_WORDS.contains(&part))
}

fn is_identifier(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '$'))
}

fn is_table_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((schema, table)) => is_identifier(schema) && is_identifier(table),
        None => is_identifier(name),
    }
}

fn quote(name: &str, engine: Engine) -> String {
    match engine {
        Engine::PostgreSql | Engine::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
        Engine::MariaDb | Engine::MySql => format!("`{}`", name.replace('`', "``")),
    }
}

fn quote_table(table: &str, engine: Engine) -> String {
    match (engine, table.split_once('.')) {
        (Engine::PostgreSql, Some((schema, table))) => format!("{}.{}", quote(schema, engine), quote(table, engine)),
        _ => quote(table, engine),
    }
}

fn concat(parts: &[&str], engine: Engine) -> String {
    match engine {
        Engine::Sqlite => parts.join(" || "),
        Engine::MariaDb | Engine::MySql | Engine::PostgreSql => format!("CONCAT({})", parts.join(", ")),
    }
}

fn padded(id: &str, engine: Engine) -> String {
    match engine {
        Engine::MariaDb | Engine::MySql => format!("LPAD(CAST({id} AS CHAR), 7, '0')"),
        Engine::PostgreSql => format!("LPAD(CAST({id} AS TEXT), 7, '0')"),
        Engine::Sqlite => format!("substr('0000000' || {id}, -7)"),
    }
}

fn literal(value: &str, engine: Engine) -> String {
    match engine {
        Engine::PostgreSql | Engine::Sqlite => format!("'{}'", value.replace('\'', "''")),
        Engine::MariaDb | Engine::MySql => format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''")),
    }
}
