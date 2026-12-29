use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::Request;
use clockblock_model::time::{Clock, FakeClock};
use tokio_postgres::Client;
use tower::ServiceExt;

use serde_json::json;

use super::*;
use crate::auth::oidc::Provider;
use crate::directory::{EnrollRequest, enroll};
use crate::testing::{self, idp::Idp, idp::Quirks};

/// A browser: keeps cookies, doesn't follow redirects.
struct Browser {
    state: AppState,
    cookies: Vec<(String, String)>,
}

struct Page {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Page {
    fn location(&self) -> &str {
        self.headers[header::LOCATION].to_str().unwrap()
    }

    /// The hidden field every form carries.
    fn form_token(&self) -> String {
        let (_, rest) = self.body.split_once("name=\"token\" value=\"").unwrap();
        rest.split_once('"').unwrap().0.to_owned()
    }
}

impl Browser {
    fn new(state: &AppState) -> Self {
        Self {
            state: state.clone(),
            cookies: Vec::new(),
        }
    }

    async fn send(&mut self, req: axum::http::request::Builder, body: String) -> Page {
        let jar: Vec<String> = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let req = req
            .header(header::COOKIE, jar.join("; "))
            .body(Body::from(body))
            .unwrap();
        let res = crate::router(self.state.clone())
            .oneshot(req)
            .await
            .unwrap();
        for set in res.headers().get_all(header::SET_COOKIE) {
            let set = set.to_str().unwrap();
            let (name, rest) = set.split_once('=').unwrap();
            self.cookies.retain(|(k, _)| k != name);
            if !set.contains("Max-Age=0;") {
                let value = rest.split(';').next().unwrap();
                self.cookies.push((name.into(), value.into()));
            }
        }
        Page {
            status: res.status(),
            headers: res.headers().clone(),
            body: String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec())
                .unwrap(),
        }
    }

    async fn get(&mut self, path: &str) -> Page {
        self.send(Request::get(path), String::new()).await
    }

    async fn post(&mut self, path: &str, form: &str) -> Page {
        let req =
            Request::post(path).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.send(req, form.to_owned()).await
    }

    /// All the way through the provider; the callback's answer.
    async fn sign_in(&mut self, idp: &Idp) -> Page {
        let away = self.get(LOGIN_PATH).await;
        assert_eq!(away.status, StatusCode::SEE_OTHER, "{}", away.body);
        let back = idp.agree(away.location());
        let path = format!("{}?{}", back.path(), back.query().unwrap());
        // The proxy strips the path of public_url.
        self.get(path.strip_prefix("/cb").unwrap_or(&path)).await
    }
}

async fn setup() -> (AppState, Arc<FakeClock>, Idp) {
    setup_at("http://localhost:8080").await
}

async fn setup_at(public_url: &str) -> (AppState, Arc<FakeClock>, Idp) {
    let (mut state, clock) = testing::state().await;
    let idp = Idp::start().await;
    state.public_url = Some(public_url.into());
    state.oidc = Some(Arc::new(
        Provider::new(&idp.settings(), public_url).unwrap(),
    ));
    (state, clock, idp)
}

#[tokio::test]
async fn from_signing_in_to_an_enrolled_device() {
    let (state, _clock, idp) = setup().await;
    let mut ana = Browser::new(&state);
    let welcome = ana.get("/").await;
    assert_eq!(welcome.status, StatusCode::OK);
    assert!(welcome.body.contains("Sign in with 127.0.0.1"));

    let back = ana.sign_in(&idp).await;
    assert_eq!(
        (back.status, back.location()),
        (StatusCode::SEE_OTHER, "/"),
        "{}",
        back.body
    );
    let home = ana.get("/").await;
    assert!(home.body.contains("Ana · admin"), "{}", home.body);
    assert!(home.body.contains("None yet"));

    let form = format!("token={}", home.form_token());
    let page = ana.post("/devices/code", &form).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let (_, rest) = page.body.split_once("<dd class=\"big\">").unwrap();
    let code = rest.split_once('<').unwrap().0.to_owned();
    assert!(page.body.contains(&format!(
        "clockblockctl enroll http://localhost:8080 <span>{code}</span>"
    )));
    let again = ana.get("/devices/code").await;
    assert_eq!(
        (again.status, again.location()),
        (StatusCode::SEE_OTHER, "/")
    );

    let req = EnrollRequest {
        code,
        // Names come from devices: they must stay text.
        name: "<script>alert(1)</script>".into(),
        platform: "android".into(),
        ..EnrollRequest::default()
    };
    let now = state.clock.now().wall;
    let enrolled = enroll(&mut state.pool.get().await.unwrap(), now, &req)
        .await
        .unwrap();
    let home = ana.get("/").await;
    assert!(home.body.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!home.body.contains("<script"));
    assert!(home.body.contains("Android · last seen just now"));

    let path = format!("/devices/{}/revoke", enrolled.device.0);
    let gone = ana.post(&path, &form).await;
    assert_eq!(gone.status, StatusCode::SEE_OTHER, "{}", gone.body);
    assert!(ana.get("/").await.body.contains("None yet"));

    let out = ana.post(LOGOUT_PATH, &form).await;
    assert_eq!(out.status, StatusCode::SEE_OTHER);
    assert!(ana.get("/").await.body.contains("Sign in with"));
}

#[tokio::test]
async fn cookies_are_locked_down_behind_https() {
    let (state, _clock, idp) = setup_at("https://example.org/cb").await;
    let mut ana = Browser::new(&state);
    let away = ana.get(LOGIN_PATH).await;
    let attempt = away.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(attempt.starts_with("__Host-clockblock-sign-in="));
    let back = ana.sign_in(&idp).await;
    assert_eq!(back.location(), "/cb/", "{}", back.body);
    let session = back.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(session.starts_with("__Host-clockblock-session="));
    for part in ["; Secure", "; HttpOnly", "; SameSite=Lax", "; Path=/;"] {
        assert!(session.contains(part), "{session}");
    }
    // Links stay below the public path.
    let home = ana.get("/").await;
    assert!(home.body.contains("action=\"/cb/devices/code\""));
    assert!(home.body.contains("href=\"/cb/style.css\""));
}

#[tokio::test]
async fn a_callback_from_elsewhere_signs_nobody_in() {
    let (state, _clock, idp) = setup().await;
    let (mut ana, mut eve) = (Browser::new(&state), Browser::new(&state));
    // Eve starts, then has Ana open her callback: Ana would be in Eve's
    // account without noticing.
    let away = eve.get(LOGIN_PATH).await;
    let back = idp.agree(away.location());
    let path = format!("{}?{}", back.path(), back.query().unwrap());
    for _ in 0..2 {
        let page = ana.get(&path).await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST);
        assert!(page.body.contains("href=\"/\""), "a way back");
        // The second time, Ana has a sign-in of her own under way.
        ana.get(LOGIN_PATH).await;
    }
    assert_eq!(ana.get(CALLBACK_PATH).await.status, StatusCode::BAD_REQUEST);
    // Eve can finish hers, once.
    assert_eq!(eve.get(&path).await.status, StatusCode::SEE_OTHER);
    assert_eq!(eve.get(&path).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn refusals_are_explained_without_details() {
    let (state, _clock, idp) = setup().await;
    let mut ana = Browser::new(&state);
    let away = ana.get(LOGIN_PATH).await;
    let back = idp.agree(away.location());
    let (_, its_state) = back.query_pairs().find(|(k, _)| k == "state").unwrap();
    let refused = format!("{CALLBACK_PATH}?error=access_denied%3Cb%3E&state={its_state}");
    let page = ana.get(&refused).await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);
    assert!(!page.body.contains("access_denied"));

    idp.quirks(Quirks {
        wrong_key: true,
        ..Quirks::default()
    });
    let page = ana.sign_in(&idp).await;
    assert_eq!(page.status, StatusCode::BAD_GATEWAY);
    assert!(!page.body.to_lowercase().contains("signature"));
    assert!(ana.get("/").await.body.contains("Sign in with"));
}

#[tokio::test]
async fn forms_need_a_session_and_its_token() {
    let (state, clock, idp) = setup().await;
    let (mut ana, mut bob) = (Browser::new(&state), Browser::new(&state));
    ana.sign_in(&idp).await;
    let token = ana.get("/").await.form_token();
    let form = format!("token={token}");

    // Another site can make Ana's browser send this, but has no token.
    for forged in ["", "token=", "token=00", "other=1"] {
        for path in ["/devices/code", LOGOUT_PATH] {
            let page = ana.post(path, forged).await;
            assert_eq!(page.status, StatusCode::FORBIDDEN, "{path} {forged}");
        }
    }
    // The token alone is nothing either.
    let page = bob.post("/devices/code", &form).await;
    assert_eq!(page.status, StatusCode::UNAUTHORIZED);

    // Bob can't touch Ana's device, nor learn that it exists.
    let db: &mut Client = &mut state.pool.get().await.unwrap();
    let now = clock.now().wall;
    let user = directory::users(db).await.unwrap()[0].id;
    let code = directory::issue_code(db, now, Actor::Operator, user, DEFAULT_CODE_TTL)
        .await
        .unwrap();
    let req = EnrollRequest {
        code: code.code,
        name: "phone".into(),
        platform: "android".into(),
        ..EnrollRequest::default()
    };
    let device = enroll(db, now, &req).await.unwrap().device;
    idp.quirks(Quirks {
        id_token: json!({ "sub": "bob-2" }),
        userinfo: json!({ "sub": "bob-2", "name": "Bob", "groups": [] }),
        ..Quirks::default()
    });
    bob.sign_in(&idp).await;
    let home = bob.get("/").await;
    assert!(home.body.contains("Bob") && !home.body.contains("admin"));
    assert!(!home.body.contains("phone"));
    let form = format!("token={}", home.form_token());
    let path = format!("/devices/{}/revoke", device.0);
    let theirs = bob.post(&path, &form).await;
    let nobodys = bob
        .post(&format!("/devices/{}/revoke", Uuid::new_v4()), &form)
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.body, nobodys.body);
    assert!(ana.get("/").await.body.contains("phone"));

    // Half an hour later the session is over, form token and all.
    clock.advance(Duration::from_secs(31 * 60));
    let page = bob.post("/devices/code", &form).await;
    assert_eq!(page.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signing_in_again_ends_the_old_session() {
    let (state, _clock, idp) = setup().await;
    let mut ana = Browser::new(&state);
    ana.sign_in(&idp).await;
    let old = ana.cookies.clone();
    ana.sign_in(&idp).await;
    assert_ne!(ana.cookies, old);
    let mut thief = Browser::new(&state);
    thief.cookies = old;
    assert!(thief.get("/").await.body.contains("Sign in with"));
    assert!(ana.get("/").await.body.contains("Ana"));
}

#[tokio::test]
async fn a_disabled_account_gets_a_page_that_says_so() {
    let (state, clock, idp) = setup().await;
    let mut ana = Browser::new(&state);
    ana.sign_in(&idp).await;
    let db: &mut Client = &mut state.pool.get().await.unwrap();
    let user = directory::users(db).await.unwrap()[0].id;
    directory::set_user_enabled(db, clock.now().wall, Actor::Operator, user, false)
        .await
        .unwrap();
    assert!(ana.get("/").await.body.contains("Sign in with"));
    let page = ana.sign_in(&idp).await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);
    assert!(page.body.contains("not active"));
}

#[tokio::test]
async fn without_a_provider_the_page_says_what_to_do() {
    let (state, _clock) = testing::state().await;
    let mut ana = Browser::new(&state);
    let page = ana.get("/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("not set up"));
    assert!(!page.body.contains(LOGIN_PATH));
    assert_eq!(ana.get(LOGIN_PATH).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_provider_outage_leaves_the_rest_working() {
    let (mut state, _clock) = testing::state().await;
    let settings = crate::config::Oidc {
        issuer: "http://127.0.0.1:9".into(),
        client_id: "clockblock".into(),
        ..Default::default()
    };
    state.public_url = Some("http://localhost:8080".into());
    state.oidc = Some(Arc::new(
        Provider::new(&settings, "http://localhost:8080").unwrap(),
    ));
    let mut ana = Browser::new(&state);
    assert_eq!(ana.get(LOGIN_PATH).await.status, StatusCode::BAD_GATEWAY);
    assert_eq!(ana.get("/").await.status, StatusCode::OK);
    assert_eq!(ana.get("/readyz").await.status, StatusCode::OK);
}

#[tokio::test]
async fn too_many_tries_have_to_wait() {
    let (state, clock) = testing::state().await;
    let mut ana = Browser::new(&state);
    for _ in 0..30 {
        assert_eq!(ana.get(LOGIN_PATH).await.status, StatusCode::NOT_FOUND);
    }
    let page = ana.get(LOGIN_PATH).await;
    assert_eq!(page.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(page.headers[header::RETRY_AFTER], "2");
    assert!(page.body.contains("Too many tries"));
    // Looking at the page and the probes is not counted.
    assert_eq!(ana.get("/").await.status, StatusCode::OK);
    assert_eq!(ana.get("/healthz").await.status, StatusCode::OK);
    clock.advance(Duration::from_secs(60));
    assert_eq!(ana.get(LOGIN_PATH).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn every_answer_is_locked_down() {
    let (state, _clock) = testing::state().await;
    let mut ana = Browser::new(&state);
    for path in ["/", "/healthz", "/api/v1/device", "/nowhere", LOGIN_PATH] {
        let page = ana.get(path).await;
        let csp = page.headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(csp.starts_with("default-src 'none'"), "{path}");
        assert_eq!(page.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(page.headers[header::CACHE_CONTROL], "no-store", "{path}");
    }
    let style = ana.get("/style.css").await;
    assert_eq!(
        style.headers[header::CONTENT_TYPE],
        "text/css; charset=utf-8"
    );
    assert_eq!(style.headers[header::CACHE_CONTROL], "public, max-age=3600");
}

#[test]
fn times_read_like_people_say_them() {
    let now = UnixMillis(1_000_000_000_000);
    let at = |secs: i64| ago(UnixMillis(now.0 - secs * 1000), now);
    assert_eq!(at(-5), "just now");
    assert_eq!(at(119), "just now");
    assert_eq!(at(120), "2 minutes ago");
    assert_eq!(at(3600), "1 hour ago");
    assert_eq!(at(3 * 86_400), "3 days ago");
}
