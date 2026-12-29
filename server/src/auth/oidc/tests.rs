use serde_json::json;

use super::*;
use crate::testing::T0;
use crate::testing::idp::{Idp, Quirks};

const PUBLIC_URL: &str = "http://localhost:8080";

fn provider(settings: &Oidc) -> Arc<Provider> {
    Arc::new(Provider::new(settings, PUBLIC_URL).unwrap())
}

/// A whole sign-in at `idp`, which then answers with `quirks`.
async fn sign_in(idp: &Idp, settings: &Oidc, quirks: Quirks) -> Result<Identity, OidcError> {
    let provider = provider(settings);
    let attempt = Attempt::new();
    let back = idp.agree(&provider.sign_in_url(T0, &attempt).await?);
    idp.quirks(quirks);
    let asked: HashMap<String, String> = back.query_pairs().into_owned().collect();
    assert!(attempt.started_with(&asked["state"]));
    let iss = asked.get("iss").map(String::as_str);
    provider
        .identity(T0, &attempt, asked["code"].clone(), iss)
        .await
}

#[tokio::test]
async fn someone_signs_in() {
    let idp = Idp::start().await;
    let who = sign_in(&idp, &idp.settings(), Quirks::default())
        .await
        .unwrap();
    assert_eq!(
        who,
        Identity {
            issuer: idp.issuer().into(),
            subject: "ana-1".into(),
            name: Some("Ana".into()),
            admin: true,
        }
    );
}

#[tokio::test]
async fn claims_may_be_in_either_place() {
    let idp = Idp::start().await;
    let in_the_token = Quirks {
        id_token: json!({ "name": "Ana B", "groups": "admins" }),
        userinfo: json!({ "name": "", "groups": [] }),
        ..Quirks::default()
    };
    let who = sign_in(&idp, &idp.settings(), in_the_token).await.unwrap();
    assert_eq!((who.name.as_deref(), who.admin), (Some("Ana B"), true));

    let nobody = Quirks {
        userinfo: json!({ "name": null, "groups": ["not-admins"] }),
        ..Quirks::default()
    };
    let who = sign_in(&idp, &idp.settings(), nobody).await.unwrap();
    assert_eq!((who.name.as_deref(), who.admin), (Some("ana"), false));

    // No claim configured: nobody is an admin, whatever the claims say.
    let mut settings = idp.settings();
    (settings.admin_claim, settings.admin_value) = (None, None);
    let who = sign_in(&idp, &settings, Quirks::default()).await.unwrap();
    assert!(!who.admin);
}

#[tokio::test]
async fn bad_answers_are_refused() {
    let idp = Idp::start().await;
    let token = |claims: Value| Quirks {
        id_token: claims,
        ..Quirks::default()
    };
    for (what, quirks) in [
        ("another nonce", token(json!({ "nonce": "other" }))),
        ("another client", token(json!({ "aud": ["grafana"] }))),
        (
            "another issuer",
            token(json!({ "iss": "https://evil.test" })),
        ),
        ("expired", token(json!({ "exp": T0.0 / 1000 - 1 }))),
        (
            "wrong key",
            Quirks {
                wrong_key: true,
                ..Quirks::default()
            },
        ),
        (
            "unsigned",
            Quirks {
                unsigned: true,
                ..Quirks::default()
            },
        ),
        (
            "another access token",
            Quirks {
                other_access_token: true,
                ..Quirks::default()
            },
        ),
        (
            "userinfo about somebody else",
            Quirks {
                userinfo: json!({ "sub": "bob-2" }),
                ..Quirks::default()
            },
        ),
        // Not signed in without the admin claim: refused.
        (
            "no userinfo",
            Quirks {
                userinfo_fails: true,
                ..Quirks::default()
            },
        ),
    ] {
        let result = sign_in(&idp, &idp.settings(), quirks).await;
        assert!(
            matches!(result, Err(OidcError::Refused(_))),
            "{what}: {result:?}"
        );
    }
    // Same provider, no quirks: it works again.
    assert!(
        sign_in(&idp, &idp.settings(), Quirks::default())
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_code_belongs_to_the_browser_that_asked() {
    let idp = Idp::start().await;
    let provider = provider(&idp.settings());
    let (ana, eve) = (Attempt::new(), Attempt::new());
    let back = idp.agree(&provider.sign_in_url(T0, &ana).await.unwrap());
    let asked: HashMap<String, String> = back.query_pairs().into_owned().collect();
    assert!(!eve.started_with(&asked["state"]));
    // Even past the state check, PKCE stops it.
    let stolen = provider
        .identity(T0, &eve, asked["code"].clone(), Some(idp.issuer()))
        .await;
    assert!(matches!(stolen, Err(OidcError::Refused(_))), "{stolen:?}");
}

#[tokio::test]
async fn the_answer_must_be_this_providers() {
    let idp = Idp::start().await;
    let provider = provider(&idp.settings());
    for (iss, fine) in [
        (Some("https://evil.test"), false),
        // It promises to say who it is, so silence is wrong too.
        (None, false),
        (Some(idp.issuer()), true),
    ] {
        let attempt = Attempt::new();
        let back = idp.agree(&provider.sign_in_url(T0, &attempt).await.unwrap());
        let (_, code) = back.query_pairs().find(|(k, _)| k == "code").unwrap();
        let result = provider.identity(T0, &attempt, code.into(), iss).await;
        assert_eq!(result.is_ok(), fine, "{iss:?}: {result:?}");
    }
}

#[tokio::test]
async fn what_the_browser_sees_gives_nothing_away() {
    let idp = Idp::start().await;
    let provider = provider(&idp.settings());
    let attempt = Attempt::new();
    let url = provider.sign_in_url(T0, &attempt).await.unwrap();
    assert!(!url.contains(attempt.cookie()));
    assert!(!url.contains(attempt.verifier().secret()));
    assert!(!url.contains("a+secret") && !url.contains("a%20secret"));
}

#[tokio::test]
async fn a_provider_that_is_down_or_wrong_is_reported() {
    // Nothing listens on port 9 of this machine.
    let settings = Oidc {
        issuer: "http://127.0.0.1:9".into(),
        client_id: "clockblock".into(),
        ..Oidc::default()
    };
    let result = provider(&settings).sign_in_url(T0, &Attempt::new()).await;
    assert!(matches!(result, Err(OidcError::Unavailable(_))));

    // Another address for the same provider: its issuer doesn't match.
    let idp = Idp::start().await;
    let mut settings = idp.settings();
    settings.issuer = settings.issuer.replace("127.0.0.1", "localhost");
    let result = provider(&settings).problems(T0).await;
    let Err(OidcError::Unavailable(why)) = result else {
        panic!("{result:?}");
    };
    assert!(why.contains("issuer"), "{why}");

    let mut settings = idp.settings();
    settings.scopes.push("offline_access".into());
    let problems = provider(&settings).problems(T0).await.unwrap();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("offline_access"));
}

#[test]
fn a_ca_file_must_hold_certificates() {
    let path = std::env::temp_dir().join(format!("cb-ca-{}", uuid::Uuid::new_v4()));
    std::fs::write(&path, "not a certificate\n").unwrap();
    let settings = Oidc {
        issuer: "https://auth.example.org".into(),
        client_id: "clockblock".into(),
        ca_file: Some(path.clone()),
        ..Oidc::default()
    };
    let Err(e) = Provider::new(&settings, PUBLIC_URL) else {
        panic!("accepted");
    };
    assert!(e.to_string().contains("no certificate"), "{e}");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn claims_are_found_by_name_or_path() {
    let claims = json!({
        "groups": ["family", "admins"],
        "role": "admin",
        "is_admin": true,
        "realm_access": { "roles": ["admins"] },
        "https://cb.example.org/role": "admins",
        "nested": { "groups": { "admins": true } },
    });
    for (path, wanted, has) in [
        ("groups", "admins", true),
        ("groups", "admin", false),
        ("role", "admin", true),
        ("is_admin", "true", true),
        ("realm_access.roles", "admins", true),
        ("https://cb.example.org/role", "admins", true),
        ("nested.groups", "admins", false),
        ("nested.groups.admins", "true", true),
        ("missing", "admins", false),
        ("missing.deeper", "admins", false),
    ] {
        assert_eq!(claim_has(&claims, path, wanted), has, "{path} = {wanted}");
    }
}
