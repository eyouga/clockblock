//! An identity provider for tests: discovery, keys, codes with PKCE, tokens
//! and userinfo over real HTTP on a loopback port, and [`Quirks`] to have it
//! misbehave. Its key is made up for each test.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD, Engine};
use openidconnect::PrivateSigningKey;
use openidconnect::core::{CoreEdDsaPrivateSigningKey, CoreJwsSigningAlgorithm};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::T0;
use crate::auth::{random_bytes, random_hex};
use crate::config::Oidc;

pub const CLIENT_ID: &str = "clockblock";
const CLIENT_SECRET: &str = "a secret with : and %";

/// What to do differently from a good provider.
#[derive(Clone, Default)]
pub struct Quirks {
    /// Claims to put in the ID token, over the right ones.
    pub id_token: Value,
    /// Claims to put in userinfo, over the right ones.
    pub userinfo: Value,
    pub userinfo_fails: bool,
    /// Signs with a key it didn't publish.
    pub wrong_key: bool,
    /// Doesn't sign at all.
    pub unsigned: bool,
    /// Hands out an ID token for another access token.
    pub other_access_token: bool,
}

struct Started {
    nonce: String,
    challenge: String,
    redirect: String,
}

struct Inner {
    issuer: String,
    key: CoreEdDsaPrivateSigningKey,
    stray_key: CoreEdDsaPrivateSigningKey,
    quirks: Mutex<Quirks>,
    codes: Mutex<HashMap<String, Started>>,
    tokens: Mutex<Vec<String>>,
}

#[derive(Clone)]
pub struct Idp(Arc<Inner>);

fn new_key(name: &str) -> CoreEdDsaPrivateSigningKey {
    // PKCS#8 around 32 random bytes: that is all an Ed25519 key is.
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend(random_bytes::<32>());
    let (label, body) = ("PRIVATE KEY", BASE64_STANDARD.encode(der));
    let pem = format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n");
    let id = openidconnect::JsonWebKeyId::new(name.into());
    CoreEdDsaPrivateSigningKey::from_ed25519_pem(&pem, Some(id)).unwrap()
}

fn with(mut claims: Value, over: &Value) -> Value {
    for (k, v) in over.as_object().into_iter().flatten() {
        claims[k] = v.clone();
    }
    claims
}

impl Idp {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let idp = Self(Arc::new(Inner {
            issuer: format!("http://{}", listener.local_addr().unwrap()),
            key: new_key("main"),
            stray_key: new_key("main"),
            quirks: Mutex::default(),
            codes: Mutex::default(),
            tokens: Mutex::default(),
        }));
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(configuration))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .route("/userinfo", get(userinfo))
            .with_state(idp.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        idp
    }

    /// How to configure the server for it.
    pub fn settings(&self) -> Oidc {
        Oidc {
            issuer: self.0.issuer.clone(),
            client_id: CLIENT_ID.into(),
            client_secret: Some(CLIENT_SECRET.into()),
            scopes: vec!["profile".into(), "groups".into()],
            admin_claim: Some("groups".into()),
            admin_value: Some("admins".into()),
            ..Oidc::default()
        }
    }

    pub fn issuer(&self) -> &str {
        &self.0.issuer
    }

    pub fn quirks(&self, quirks: Quirks) {
        *self.0.quirks.lock().unwrap() = quirks;
    }

    /// The person agrees on the provider's page: where it sends them back.
    pub fn agree(&self, sign_in_url: &str) -> Url {
        let url = Url::parse(sign_in_url).unwrap();
        let asked: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(url.path(), "/authorize");
        assert_eq!(asked["client_id"], CLIENT_ID);
        assert_eq!(asked["response_type"], "code");
        assert_eq!(asked["code_challenge_method"], "S256");
        assert!(asked["scope"].split(' ').any(|s| s == "openid"));
        let code = random_hex();
        let mut back = Url::parse(&asked["redirect_uri"]).unwrap();
        back.query_pairs_mut()
            .append_pair("code", &code)
            .append_pair("state", &asked["state"])
            .append_pair("iss", &self.0.issuer);
        self.0.codes.lock().unwrap().insert(
            code,
            Started {
                nonce: asked["nonce"].clone(),
                challenge: asked["code_challenge"].clone(),
                redirect: asked["redirect_uri"].clone(),
            },
        );
        back
    }

    fn sign(&self, claims: &Value) -> String {
        let quirks = self.0.quirks.lock().unwrap().clone();
        let part = |v: &Value| BASE64_URL_SAFE_NO_PAD.encode(v.to_string());
        if quirks.unsigned {
            return format!("{}.{}.", part(&json!({ "alg": "none" })), part(claims));
        }
        let head = json!({ "alg": "EdDSA", "kid": "main", "typ": "JWT" });
        let text = format!("{}.{}", part(&head), part(claims));
        let key = if quirks.wrong_key {
            &self.0.stray_key
        } else {
            &self.0.key
        };
        let signature = key
            .sign(&CoreJwsSigningAlgorithm::EdDsa, text.as_bytes())
            .unwrap();
        format!("{text}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature))
    }
}

async fn configuration(State(idp): State<Idp>) -> Json<Value> {
    let at = |path: &str| format!("{}{path}", idp.0.issuer);
    Json(json!({
        "issuer": idp.0.issuer,
        "authorization_endpoint": at("/authorize"),
        "token_endpoint": at("/token"),
        "userinfo_endpoint": at("/userinfo"),
        "jwks_uri": at("/jwks"),
        "scopes_supported": ["openid", "profile", "groups"],
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
    }))
}

async fn jwks(State(idp): State<Idp>) -> Json<Value> {
    Json(json!({ "keys": [idp.0.key.as_verification_key()] }))
}

async fn token(
    State(idp): State<Idp>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let refuse =
        |error: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response();
    // Basic, with both halves form-encoded first (RFC 6749 §2.3.1).
    let encoded: String = url::form_urlencoded::byte_serialize(CLIENT_SECRET.as_bytes()).collect();
    let basic = format!(
        "Basic {}",
        BASE64_STANDARD.encode(format!("{CLIENT_ID}:{encoded}"))
    );
    if headers.get(header::AUTHORIZATION).map(|v| v.as_bytes()) != Some(basic.as_bytes()) {
        return refuse("invalid_client");
    }
    // A code works once, and only for whoever knows the PKCE verifier.
    let started = idp.0.codes.lock().unwrap().remove(&form["code"]);
    let Some(started) = started else {
        return refuse("invalid_grant");
    };
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&form["code_verifier"]));
    if challenge != started.challenge || form["redirect_uri"] != started.redirect {
        return refuse("invalid_grant");
    }
    let quirks = idp.0.quirks.lock().unwrap().clone();
    let access = random_hex();
    idp.0.tokens.lock().unwrap().push(access.clone());
    let mut claims = json!({
        "iss": idp.0.issuer,
        "sub": "ana-1",
        "aud": [CLIENT_ID],
        "iat": T0.0 / 1000,
        "exp": T0.0 / 1000 + 3600,
        "nonce": started.nonce,
    });
    if quirks.other_access_token {
        claims["at_hash"] = json!("bm90IHRoaXMgb25l");
    }
    let id_token = idp.sign(&with(claims, &quirks.id_token));
    Json(json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": id_token,
    }))
    .into_response()
}

/// Name and groups are here and not in the ID token (Core §5.4).
async fn userinfo(State(idp): State<Idp>, headers: HeaderMap) -> Response {
    let quirks = idp.0.quirks.lock().unwrap().clone();
    let known = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "))
        .is_some_and(|t| idp.0.tokens.lock().unwrap().iter().any(|k| k == t));
    if !known || quirks.userinfo_fails {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let claims = json!({
        "sub": "ana-1",
        "name": "Ana",
        "preferred_username": "ana",
        "groups": ["family", "admins"],
    });
    Json(with(claims, &quirks.userinfo)).into_response()
}
