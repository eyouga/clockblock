use super::*;
use crate::testing::{self, T0, idp::Idp};

fn config(vars: &[(&str, &str)]) -> Config {
    let all: Vec<(String, String)> = [("CLOCKBLOCK_DATABASE_URL", "host=/tmp")]
        .iter()
        .chain(vars)
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    Config::from_parts(None, &move |name| {
        all.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    })
    .unwrap()
}

fn about(found: &[Finding], level: Level) -> Vec<&'static str> {
    found
        .iter()
        .filter(|f| f.level == level)
        .map(|f| f.about)
        .collect()
}

#[test]
fn a_full_setup_has_nothing_to_say() {
    let mut vars = vec![
        ("CLOCKBLOCK_LISTEN", "0.0.0.0:8080"),
        ("CLOCKBLOCK_PUBLIC_URL", "https://cb.example.org"),
        ("CLOCKBLOCK_TRUSTED_PROXIES", "10.42.0.0/16"),
        ("CLOCKBLOCK_OIDC_ISSUER", "https://auth.example.org"),
        ("CLOCKBLOCK_OIDC_CLIENT_ID", "clockblock"),
        ("CLOCKBLOCK_OIDC_ADMIN_CLAIM", "roles"),
        ("CLOCKBLOCK_OIDC_ADMIN_VALUE", "admins"),
    ];
    assert_eq!(
        about(&settings(&config(&vars)), Level::Warning),
        Vec::<&str>::new()
    );
    vars.push(("CLOCKBLOCK_DEV_MODE", "true"));
    assert_eq!(
        about(&settings(&config(&vars)), Level::Warning),
        ["dev_mode"]
    );
}

#[test]
fn gaps_in_the_settings_are_named() {
    let found = settings(&config(&[("CLOCKBLOCK_LISTEN", "0.0.0.0:8080")]));
    assert_eq!(
        about(&found, Level::Warning),
        ["public_url", "trusted_proxies", "oidc"]
    );
    let found = settings(&config(&[(
        "CLOCKBLOCK_PUBLIC_URL",
        "http://192.168.1.20:8080",
    )]));
    assert!(found[0].message.contains("in the clear"));
}

#[tokio::test]
async fn the_database_is_looked_at_not_touched() {
    let empty = testing::empty_database().await;
    let found = database(&empty).await;
    assert_eq!(found.level, Level::Warning, "{found:?}");
    assert!(found.message.contains("to apply"));
    let tables: i64 = empty
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM pg_tables WHERE schemaname = 'public'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(tables, 0);

    let found = database(&testing::database().await).await;
    assert_eq!(found.level, Level::Ok);
    assert!(found.message.starts_with("PostgreSQL 1"), "{found:?}");

    let nowhere = "host=/nonexistent user=x".parse().unwrap();
    let found = database(&crate::db::pool(&nowhere, 1).unwrap()).await;
    assert_eq!(found.level, Level::Broken);
}

#[tokio::test]
async fn the_provider_is_reached_for_real() {
    let idp = Idp::start().await;
    let url = "http://localhost:8080";
    let good = Arc::new(Provider::new(&idp.settings(), url).unwrap());
    let found = provider(&good, T0).await;
    assert_eq!(about(&found, Level::Ok), ["oidc"]);
    assert!(
        found[0]
            .message
            .contains("http://localhost:8080/api/v1/auth/callback")
    );

    let mut settings = idp.settings();
    settings.issuer = "http://127.0.0.1:9".into();
    let down = Arc::new(Provider::new(&settings, url).unwrap());
    assert_eq!(about(&provider(&down, T0).await, Level::Broken), ["oidc"]);
}
