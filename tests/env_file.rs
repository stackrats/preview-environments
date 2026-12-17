use app::support::env_file;

#[test]
fn hosts_are_replaced_only_where_they_stand_alone() {
    let text = "APP_URL=https://api.example.dev
SANCTUM_STATEFUL_DOMAINS=suite.example.dev,api.example.dev
MAIL_HOST=mail.api.example.dev
OTHER=api.example.dev.au
LEGACY=old-api.example.dev
";

    assert_eq!(
        env_file::replace_host(text, "api.example.dev", "api-demo.example.dev"),
        "APP_URL=https://api-demo.example.dev
SANCTUM_STATEFUL_DOMAINS=suite.example.dev,api-demo.example.dev
MAIL_HOST=mail.api.example.dev
OTHER=api.example.dev.au
LEGACY=old-api.example.dev
"
    );
}

#[test]
fn setting_a_value_replaces_it_or_adds_it_at_the_end() {
    let text = "APP_NAME=Acme\nAPP_ENV=production\n";

    let updated = env_file::set(text, "APP_ENV", "staging");
    let updated = env_file::set(&updated, "PREVIEW_ENVIRONMENT", "demo");

    assert_eq!(updated, "APP_NAME=Acme\nAPP_ENV=staging\nPREVIEW_ENVIRONMENT=demo\n");
    assert_eq!(env_file::get(&updated, "APP_ENV").as_deref(), Some("staging"));
    assert!(env_file::has(&updated, "PREVIEW_ENVIRONMENT"));
    assert!(!env_file::has(&updated, "MISSING"));
}

#[test]
fn values_that_need_quoting_are_quoted() {
    let text = env_file::set("", "APP_NAME", "Acme Lab");
    let text = env_file::set(&text, "GREETING", "it's \"here\"");
    let text = env_file::set(&text, "APP_URL", "https://api-demo.example.dev");

    assert_eq!(
        text,
        "APP_NAME='Acme Lab'\nGREETING=\"it's \\\"here\\\"\"\nAPP_URL=https://api-demo.example.dev\n"
    );
    assert_eq!(env_file::get(&text, "APP_NAME").as_deref(), Some("Acme Lab"));
}
