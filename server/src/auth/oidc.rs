//! Signing in with an OpenID Connect provider
//! ([auth.md §1](../../../docs/auth.md#1-oidc),
//! [ADR 0041](../../../docs/adr/0041-web-sign-in-and-hardening.md)):
//! the standards and no provider's habits. OpenID Connect Core and
//! Discovery, the code flow with PKCE (RFC 7636), and what the current
//! security practice for OAuth asks of clients (RFC 9700, RFC 9207). The
//! provider says who someone is and whether they are an admin, nothing else
//! ([ADR 0005](../../../docs/adr/0005-generic-oidc-admin-claim-only.md)).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use clockblock_model::time::UnixMillis;
use openidconnect::core::{
    CoreAuthDisplay, CoreAuthPrompt, CoreAuthenticationFlow, CoreClaimName, CoreClaimType,
    CoreClientAuthMethod, CoreErrorResponseType, CoreGenderClaim, CoreGrantType, CoreJsonWebKey,
    CoreJweContentEncryptionAlgorithm, CoreJweKeyManagementAlgorithm, CoreJwsSigningAlgorithm,
    CoreResponseMode, CoreResponseType, CoreRevocableToken, CoreRevocationErrorResponse,
    CoreSubjectIdentifierType, CoreTokenIntrospectionResponse, CoreTokenType,
};
use openidconnect::{
    AccessTokenHash, AdditionalClaims, AdditionalProviderMetadata, AuthType, AuthorizationCode,
    ClientId, ClientSecret, CsrfToken, EmptyExtraTokenFields, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, HttpRequest, HttpResponse, IdTokenFields, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, PkceCodeVerifier, ProviderMetadata, RedirectUrl, Scope,
    StandardErrorResponse, StandardTokenResponse, TokenResponse, UserInfoClaims,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;
use ureq::tls::{PemItem, RootCerts, TlsConfig, TlsProvider, parse_pem};

use super::{derive_secret, random_hex, same_secret};
use crate::config::Oidc;

/// Where the provider sends people back, below `public_url`.
pub const CALLBACK_PATH: &str = "/api/v1/auth/callback";

/// How long one request to the provider may take.
const TIMEOUT: Duration = Duration::from_secs(8);
/// Its answers are small: a few keys, a few claims.
const MAX_ANSWER: u64 = 1024 * 1024;
/// How long the provider's endpoints and keys are kept.
const KEEP_METADATA: Duration = Duration::from_secs(10 * 60);

/// Someone the provider vouches for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// With `subject`, who they are for good. Nothing else identifies
    /// anybody: names and addresses change hands.
    pub issuer: String,
    pub subject: String,
    /// For display.
    pub name: Option<String>,
    pub admin: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum OidcError {
    /// Its address, certificate or answers are wrong, or it is down.
    #[error("the identity provider: {0}")]
    Unavailable(String),
    /// It answered, and what it said can't be accepted.
    #[error("sign-in refused: {0}")]
    Refused(String),
}

/// One browser's sign-in, from leaving for the provider to coming back. The
/// browser keeps the secret in a cookie; what the provider and the address
/// bar see is derived from it. So a callback only works in the browser that
/// started it, and the server remembers nothing about visitors.
pub struct Attempt(String);

impl Attempt {
    pub fn new() -> Self {
        Self(random_hex())
    }

    pub fn from_cookie(value: &str) -> Self {
        Self(value.to_owned())
    }

    pub fn cookie(&self) -> &str {
        &self.0
    }

    fn state(&self) -> String {
        derive_secret("state", &self.0)
    }

    pub fn started_with(&self, state: &str) -> bool {
        same_secret(&self.state(), state)
    }

    /// The ID token must repeat it: not a token meant for another sign-in.
    fn nonce(&self) -> Nonce {
        Nonce::new(derive_secret("nonce", &self.0))
    }

    /// PKCE: a stolen code is worth nothing without it.
    fn verifier(&self) -> PkceCodeVerifier {
        PkceCodeVerifier::new(derive_secret("pkce", &self.0))
    }
}

impl Default for Attempt {
    fn default() -> Self {
        Self::new()
    }
}

/// Every claim, whatever its name.
#[derive(Debug, Serialize, Deserialize)]
struct AllClaims {
    #[serde(flatten)]
    rest: HashMap<String, Value>,
}

impl AdditionalClaims for AllClaims {}

/// What other standards add to the provider's metadata.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct MoreMetadata {
    /// RFC 8414: without it, the provider doesn't say it does PKCE.
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    /// RFC 9207: it says who it is when it sends someone back.
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

impl AdditionalProviderMetadata for MoreMetadata {}

/// `CoreProviderMetadata`, with [`MoreMetadata`].
type Metadata = ProviderMetadata<
    MoreMetadata,
    CoreAuthDisplay,
    CoreClientAuthMethod,
    CoreClaimName,
    CoreClaimType,
    CoreGrantType,
    CoreJweContentEncryptionAlgorithm,
    CoreJweKeyManagementAlgorithm,
    CoreJsonWebKey,
    CoreResponseMode,
    CoreResponseType,
    CoreSubjectIdentifierType,
>;

type Fields = IdTokenFields<
    AllClaims,
    EmptyExtraTokenFields,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;

/// `CoreClient`, keeping claims it doesn't know. The last six say which
/// endpoints are there: a provider may have no userinfo.
type Client = openidconnect::Client<
    AllClaims,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    StandardTokenResponse<Fields, CoreTokenType>,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// The configured provider.
pub struct Provider {
    settings: Oidc,
    issuer: IssuerUrl,
    redirect: RedirectUrl,
    agent: ureq::Agent,
    /// Read when somebody signs in, not at startup: devices don't need the
    /// provider, so its outage must not be the server's.
    metadata: Mutex<Option<(UnixMillis, Arc<Metadata>)>>,
}

impl Provider {
    /// `settings` were checked with the configuration.
    pub fn new(settings: &Oidc, public_url: &str) -> Result<Self, OidcError> {
        let setup =
            |what: &str, e: &dyn std::fmt::Display| OidcError::Unavailable(format!("{what}: {e}"));
        Ok(Self {
            issuer: IssuerUrl::new(settings.issuer.clone()).map_err(|e| setup("the issuer", &e))?,
            redirect: RedirectUrl::new(format!("{public_url}{CALLBACK_PATH}"))
                .map_err(|e| setup("public_url", &e))?,
            agent: agent(settings).map_err(|e| setup("ca_file", &e))?,
            settings: settings.clone(),
            metadata: Mutex::default(),
        })
    }

    /// To register at the provider.
    pub fn redirect_uri(&self) -> &str {
        self.redirect.as_str()
    }

    /// What to call the provider on the sign-in button.
    pub fn name(&self) -> &str {
        self.settings
            .name
            .as_deref()
            .or_else(|| self.issuer.url().host_str())
            .unwrap_or("your identity provider")
    }

    /// Where to send a browser that wants to sign in.
    pub async fn sign_in_url(
        self: &Arc<Self>,
        now: UnixMillis,
        attempt: &Attempt,
    ) -> Result<String, OidcError> {
        let client = self.client(&*self.metadata(now).await?);
        let challenge = PkceCodeChallenge::from_code_verifier_sha256(&attempt.verifier());
        let (state, nonce) = (attempt.state(), attempt.nonce());
        let (url, _, _) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                || CsrfToken::new(state),
                || nonce,
            )
            .add_scopes(self.settings.scopes.iter().cloned().map(Scope::new))
            .set_pkce_challenge(challenge)
            .url();
        Ok(url.into())
    }

    /// Who came back with `code`. `iss` is who the address says sent them.
    pub async fn identity(
        self: &Arc<Self>,
        now: UnixMillis,
        attempt: &Attempt,
        code: String,
        iss: Option<&str>,
    ) -> Result<Identity, OidcError> {
        let metadata = self.metadata(now).await?;
        // RFC 9207 §2.4: a wrong issuer is never fine, a missing one only
        // from a provider that doesn't promise it.
        let promised = metadata
            .additional_metadata()
            .authorization_response_iss_parameter_supported;
        match iss {
            Some(iss) if iss != self.issuer.as_str() => {
                return Err(OidcError::Refused("the answer is another issuer's".into()));
            }
            None if promised => {
                return Err(OidcError::Refused("the answer names no issuer".into()));
            }
            _ => {}
        }
        let (this, nonce, verifier) = (self.clone(), attempt.nonce(), attempt.verifier());
        let result = blocking(move || this.exchange(&metadata, now, code, &nonce, verifier)).await;
        if result.is_err() {
            // Perhaps its keys changed since: the next attempt reads them.
            *self.metadata.lock().await = None;
        }
        result
    }

    /// The provider's endpoints and keys, read now unless they are recent.
    /// Whoever comes meanwhile waits for the same answer.
    async fn metadata(self: &Arc<Self>, now: UnixMillis) -> Result<Arc<Metadata>, OidcError> {
        let mut kept = self.metadata.lock().await;
        if let Some((read, metadata)) = &*kept
            && (0..KEEP_METADATA.as_millis() as i64).contains(&(now.0 - read.0))
        {
            return Ok(metadata.clone());
        }
        let this = self.clone();
        let metadata = Arc::new(
            blocking(move || {
                Metadata::discover(&this.issuer, &|r| send(&this.agent, r))
                    .map_err(|e| OidcError::Unavailable(whole_story(&e)))
            })
            .await?,
        );
        *kept = Some((now, metadata.clone()));
        Ok(metadata)
    }

    /// What `check` reports: fails if the provider can't be read, and lists
    /// what looks wrong if it can.
    pub async fn problems(self: &Arc<Self>, now: UnixMillis) -> Result<Vec<String>, OidcError> {
        let metadata = self.metadata(now).await?;
        let mut problems = Vec::new();
        if metadata.token_endpoint().is_none() {
            problems.push("it has no token endpoint, so it can't do the code flow".into());
        }
        if !metadata
            .additional_metadata()
            .code_challenge_methods_supported
            .iter()
            .any(|m| m == "S256")
        {
            problems.push(
                "it doesn't say it supports PKCE (S256): a stolen code is then only stopped by \
                 the nonce"
                    .into(),
            );
        }
        if let Some(known) = metadata.scopes_supported() {
            let unknown: Vec<&str> = self
                .settings
                .scopes
                .iter()
                .filter(|s| !known.iter().any(|k| k.as_str() == s.as_str()))
                .map(String::as_str)
                .collect();
            if !unknown.is_empty() {
                problems.push(format!(
                    "it doesn't list the scope {}: it may refuse to sign anyone in \
                     (oidc.scopes)",
                    unknown.join(", ")
                ));
            }
        }
        Ok(problems)
    }

    fn client(&self, metadata: &Metadata) -> Client {
        // Discovery §3: a provider that lists no method does Basic. `post`
        // is for one that lists it and not Basic.
        let post_only = metadata
            .token_endpoint_auth_methods_supported()
            .is_some_and(|m| {
                !m.contains(&CoreClientAuthMethod::ClientSecretBasic)
                    && m.contains(&CoreClientAuthMethod::ClientSecretPost)
            });
        Client::from_provider_metadata(
            metadata.clone(),
            ClientId::new(self.settings.client_id.clone()),
            self.settings.client_secret.clone().map(ClientSecret::new),
        )
        .set_redirect_uri(self.redirect.clone())
        .set_auth_type(if post_only {
            AuthType::RequestBody
        } else {
            AuthType::BasicAuth
        })
    }

    /// Trades the code for tokens, checks them, and reads who it is.
    fn exchange(
        &self,
        metadata: &Metadata,
        now: UnixMillis,
        code: String,
        nonce: &Nonce,
        verifier: PkceCodeVerifier,
    ) -> Result<Identity, OidcError> {
        let refused = |e: &dyn std::error::Error| OidcError::Refused(whole_story(e));
        let http = |r| send(&self.agent, r);
        let client = self.client(metadata);
        let tokens = client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|e| refused(&e))?
            .set_pkce_verifier(verifier)
            .request(&http)
            .map_err(|e| refused(&e))?;
        let id_token = tokens
            .id_token()
            .ok_or_else(|| OidcError::Refused("no ID token in the answer".into()))?;
        let checker = client.id_token_verifier().set_time_fn(move || {
            chrono::DateTime::from_timestamp_millis(now.0).unwrap_or_default()
        });
        // Signature, issuer, audience, expiry, nonce.
        let claims = id_token.claims(&checker, nonce).map_err(|e| refused(&e))?;
        if let Some(expected) = claims.access_token_hash() {
            let actual = AccessTokenHash::from_token(
                tokens.access_token(),
                id_token.signing_alg().map_err(|e| refused(&e))?,
                id_token.signing_key(&checker).map_err(|e| refused(&e))?,
            )
            .map_err(|e| refused(&e))?;
            if actual != *expected {
                return Err(OidcError::Refused(
                    "the access token is not this ID token's".into(),
                ));
            }
        }
        let mut sources = vec![all_claims(claims)?];
        // Core §5.4: in this flow, what the scopes ask for is here; the ID
        // token need not repeat it. Core §5.3.2: only for the same subject.
        if let Ok(request) = client.user_info(
            tokens.access_token().to_owned(),
            Some(claims.subject().clone()),
        ) {
            let info: UserInfoClaims<AllClaims, CoreGenderClaim> =
                request.request(&http).map_err(|e| refused(&e))?;
            sources.push(all_claims(&info)?);
        }
        let text = |claim: &str| {
            sources
                .iter()
                .rev()
                .filter_map(|s| s.get(claim)?.as_str())
                .find(|v| !v.trim().is_empty())
                .map(str::to_owned)
        };
        Ok(Identity {
            issuer: self.issuer.as_str().to_owned(),
            subject: claims.subject().as_str().to_owned(),
            name: text("name").or_else(|| text("preferred_username")),
            admin: match (&self.settings.admin_claim, &self.settings.admin_value) {
                (Some(claim), Some(value)) => sources.iter().any(|s| claim_has(s, claim, value)),
                _ => false,
            },
        })
    }
}

fn all_claims(claims: &impl Serialize) -> Result<Value, OidcError> {
    serde_json::to_value(claims).map_err(|e| OidcError::Refused(e.to_string()))
}

/// Whether the claim at `path` is `wanted`, or a list with it. A claim whose
/// name has dots in it comes before a path of that spelling.
fn claim_has(claims: &Value, path: &str, wanted: &str) -> bool {
    let found = claims
        .get(path)
        .or_else(|| path.split('.').try_fold(claims, |at, key| at.get(key)));
    let is = |v: &Value| match v {
        Value::String(s) => s == wanted,
        Value::Bool(b) => b.to_string() == wanted,
        Value::Number(n) => n.to_string() == wanted,
        _ => false,
    };
    match found {
        Some(Value::Array(list)) => list.iter().any(is),
        Some(v) => is(v),
        None => false,
    }
}

/// Runs a request to the provider off the async threads.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, OidcError> + Send + 'static,
) -> Result<T, OidcError> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(OidcError::Unavailable(e.to_string())))
}

/// An error and what caused it: "request failed: connection refused".
fn whole_story(e: &dyn std::error::Error) -> String {
    let mut story = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let c_text = c.to_string();
        if !story.contains(&c_text) {
            story.push_str(": ");
            story.push_str(&c_text);
        }
        cause = c.source();
    }
    story
}

fn agent(settings: &Oidc) -> Result<ureq::Agent, String> {
    // ring, not aws-lc-rs, as in the core (core/src/sync.rs): here because
    // the image is cross-compiled with clang alone.
    #[allow(deprecated)]
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(crypto);
    if let Some(path) = &settings.ca_file {
        let pem = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut roots = Vec::new();
        for item in parse_pem(&pem) {
            if let PemItem::Certificate(c) = item.map_err(|e| e.to_string())? {
                roots.push(c);
            }
        }
        if roots.is_empty() {
            return Err(format!("{}: no certificate in it", path.display()));
        }
        tls = tls.root_certs(RootCerts::from(roots));
    }
    Ok(ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        // The provider's metadata says where to go; nothing it answers may
        // send the client secret or a token anywhere else.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .https_only(settings.issuer.starts_with("https://"))
        .user_agent(concat!("clockblock-server/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls.build())
        .build()
        .new_agent())
}

/// One request, for the `openidconnect` crate.
fn send(agent: &ureq::Agent, request: HttpRequest) -> Result<HttpResponse, ureq::Error> {
    let answer = if request.method() == "GET" {
        agent.run(request.map(|_| ()))?
    } else {
        agent.run(request)?
    };
    let (parts, mut body) = answer.into_parts();
    let body = body.with_config().limit(MAX_ANSWER).read_to_vec()?;
    Ok(HttpResponse::from_parts(parts, body))
}

#[cfg(test)]
mod tests;
