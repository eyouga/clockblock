//! The web side until there is a real web UI
//! ([ADR 0041](../../docs/adr/0041-web-sign-in-and-hardening.md)): signing
//! in, and one page where a person sees their devices, gets a code for a new
//! one, and removes one. Plain HTML and forms, no JavaScript.

use axum::Router;
use axum::body::Body;
use axum::extract::rejection::FormRejection;
use axum::extract::{Form, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use clockblock_model::ids::DeviceId;
use clockblock_model::time::UnixMillis;
use maud::{DOCTYPE, Markup, html};
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::audit::Actor;
use crate::auth::oidc::{Attempt, CALLBACK_PATH, OidcError};
use crate::auth::same_secret;
use crate::auth::session::{self, SignInError, WebSession};
use crate::db::{self, DbError};
use crate::directory::{self, DEFAULT_CODE_TTL, Device, DirectoryError, IssuedCode, User};
use crate::net::{self, TooMany};

const LOGIN_PATH: &str = "/api/v1/auth/login";
const LOGOUT_PATH: &str = "/api/v1/auth/logout";
const STYLE: &str = include_str!("web/style.css");

const SESSION_COOKIE: &str = "clockblock-session";
const ATTEMPT_COOKIE: &str = "clockblock-sign-in";
/// How long someone may take at the provider.
const ATTEMPT_SECS: u64 = 10 * 60;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(home))
        .route("/style.css", get(style))
        .route(LOGIN_PATH, get(login))
        .route(CALLBACK_PATH, get(callback))
        .route(LOGOUT_PATH, post(logout))
        // Its address stays in the address bar: opening it again goes home.
        .route("/devices/code", post(new_code).get(go_home))
        .route("/devices/{id}/revoke", post(revoke))
}

// --- Cookies ---

/// Behind HTTPS, `__Host-` has the browser refuse the cookie from anyone but
/// this exact host. On a loopback address there is no HTTPS to insist on.
fn cookie_name(state: &AppState, name: &str) -> String {
    if state.is_https() {
        format!("__Host-{name}")
    } else {
        name.to_owned()
    }
}

fn set_cookie(
    state: &AppState,
    name: &str,
    value: &str,
    max_age: u64,
) -> (header::HeaderName, String) {
    let secure = if state.is_https() { "; Secure" } else { "" };
    let name = cookie_name(state, name);
    (
        header::SET_COOKIE,
        format!("{name}={value}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}"),
    )
}

fn cookie<'a>(state: &AppState, headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let name = cookie_name(state, name);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

// --- What a request brings ---

/// Counts the request against the page's limit; first in a handler's
/// arguments, so nothing else is done for someone over it.
struct Limited;

impl FromRequestParts<AppState> for Limited {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        net::check(state, parts, &state.limits.web)?;
        Ok(Limited)
    }
}

/// The signed-in person, if there is one.
struct Visitor(Option<WebSession>);

impl FromRequestParts<AppState> for Visitor {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Problem> {
        let Some(token) = cookie(state, &parts.headers, SESSION_COOKIE) else {
            return Ok(Visitor(None));
        };
        let db = state.pool.get().await?;
        Ok(Visitor(
            session::authenticate(&**db, state.clock.now().wall, token).await?,
        ))
    }
}

#[derive(Deserialize)]
struct FormToken {
    token: String,
}

/// Whoever sent this form, from a page this server gave them.
fn sender(
    visitor: Visitor,
    form: Result<Form<FormToken>, FormRejection>,
) -> Result<WebSession, Problem> {
    let session = visitor.0.ok_or(Problem::SignedOut)?;
    match form {
        Ok(Form(f)) if same_secret(&f.token, &session.form_token) => Ok(session),
        _ => Err(Problem::StaleForm),
    }
}

// --- Handlers ---

async fn style() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        STYLE,
    )
}

async fn home(State(state): State<AppState>, visitor: Visitor) -> Result<Markup, Problem> {
    let Some(session) = visitor.0 else {
        return Ok(welcome(&state));
    };
    signed_in_page(&state, &session, None).await
}

async fn go_home(State(state): State<AppState>) -> Redirect {
    Redirect::to(&state.link("/"))
}

async fn login(State(state): State<AppState>, _: Limited) -> Result<Response, Problem> {
    let provider = state.oidc.as_ref().ok_or(Problem::NoSignIn)?;
    let attempt = Attempt::new();
    let url = provider
        .sign_in_url(state.clock.now().wall, &attempt)
        .await?;
    let cookie = set_cookie(&state, ATTEMPT_COOKIE, attempt.cookie(), ATTEMPT_SECS);
    Ok((AppendHeaders([cookie]), Redirect::to(&url)).into_response())
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

async fn callback(
    State(state): State<AppState>,
    _: Limited,
    headers: HeaderMap,
    query: Query<Callback>,
) -> Result<Response, Problem> {
    let provider = state.oidc.as_ref().ok_or(Problem::NoSignIn)?;
    // First of all: did this browser start it? Otherwise someone could sign
    // a person in to an account that isn't theirs.
    let attempt = cookie(&state, &headers, ATTEMPT_COOKIE)
        .map(Attempt::from_cookie)
        .filter(|a| query.state.as_deref().is_some_and(|s| a.started_with(s)))
        .ok_or(Problem::NotStartedHere)?;
    if let Some(error) = &query.error {
        // Anyone can write this address: logged, never shown.
        tracing::warn!(?error, "the identity provider turned a sign-in down");
        return Err(Problem::TurnedDown);
    }
    let code = query.code.clone().ok_or(Problem::NotStartedHere)?;
    let now = state.clock.now().wall;
    let identity = provider
        .identity(now, &attempt, code, query.iss.as_deref())
        .await?;
    let mut db = state.pool.get().await?;
    if let Some(old) = cookie(&state, &headers, SESSION_COOKIE)
        && let Some(old) = session::authenticate(&**db, now, old).await?
    {
        session::end(&mut db, now, &old).await?;
    }
    let (token, user) = session::sign_in(&mut db, now, &identity).await?;
    tracing::info!(user = %user.id.0, admin = user.is_admin, "signed in");
    Ok((
        AppendHeaders([
            set_cookie(&state, SESSION_COOKIE, &token, session::MAX_AGE.as_secs()),
            set_cookie(&state, ATTEMPT_COOKIE, "", 0),
        ]),
        Redirect::to(&state.link("/")),
    )
        .into_response())
}

async fn logout(
    State(state): State<AppState>,
    _: Limited,
    visitor: Visitor,
    form: Result<Form<FormToken>, FormRejection>,
) -> Result<Response, Problem> {
    let session = sender(visitor, form)?;
    session::end(
        &mut *state.pool.get().await?,
        state.clock.now().wall,
        &session,
    )
    .await?;
    Ok((
        AppendHeaders([set_cookie(&state, SESSION_COOKIE, "", 0)]),
        Redirect::to(&state.link("/")),
    )
        .into_response())
}

/// Answers with the page itself: the code is shown this once.
async fn new_code(
    State(state): State<AppState>,
    _: Limited,
    visitor: Visitor,
    form: Result<Form<FormToken>, FormRejection>,
) -> Result<Markup, Problem> {
    let session = sender(visitor, form)?;
    let code = directory::issue_code(
        &mut *state.pool.get().await?,
        state.clock.now().wall,
        Actor::User(session.user),
        session.user,
        DEFAULT_CODE_TTL,
    )
    .await?;
    signed_in_page(&state, &session, Some(code)).await
}

async fn revoke(
    State(state): State<AppState>,
    _: Limited,
    visitor: Visitor,
    Path(id): Path<Uuid>,
    form: Result<Form<FormToken>, FormRejection>,
) -> Result<Redirect, Problem> {
    let session = sender(visitor, form)?;
    let mut db = state.pool.get().await?;
    // Someone else's device answers like one that doesn't exist.
    match directory::device(&**db, DeviceId(id)).await {
        Ok(device) if device.user == session.user => {
            let actor = Actor::User(session.user);
            directory::revoke_device(&mut db, state.clock.now().wall, actor, device.id).await?;
            Ok(Redirect::to(&state.link("/")))
        }
        Ok(_) | Err(DirectoryError::NotFound(_)) => Err(Problem::NoSuchDevice),
        Err(e) => Err(e.into()),
    }
}

// --- Pages ---

fn page(state: &AppState, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { "clockblock" }
                link rel="stylesheet" href=(state.link("/style.css"));
            }
            body { main { (body) } }
        }
    }
}

fn welcome(state: &AppState) -> Markup {
    let body = html! {
        h1 { "clockblock" }
        p { "Screen time rules, shared by your devices." }
        @match &state.oidc {
            Some(provider) => {
                p { a.button href=(state.link(LOGIN_PATH)) { "Sign in with " (provider.name()) } }
            }
            None => {
                p.quiet {
                    "Signing in is not set up on this server. Whoever runs it can still add your \
                     devices."
                }
            }
        }
    };
    page(state, body)
}

async fn signed_in_page(
    state: &AppState,
    session: &WebSession,
    code: Option<IssuedCode>,
) -> Result<Markup, Problem> {
    let db = state.pool.get().await?;
    let user = directory::find_user(&**db, &session.user.0.to_string()).await?;
    let mut devices = directory::devices(&**db, Some(session.user)).await?;
    devices.retain(|d| d.status == "active");
    let now = state.clock.now().wall;
    let body = html! {
        (heading(state, session, &user))
        @if let Some(code) = &code { (code_card(state, code)) }
        section {
            h2 { "Your devices" }
            @if devices.is_empty() {
                p.quiet { "None yet. Get a code here, then enter it in clockblock on the device." }
            } @else {
                ul.devices {
                    @for d in &devices { (device_row(state, session, d, now)) }
                }
            }
            form method="post" action=(state.link("/devices/code")) {
                (form_token(session))
                button { @if code.is_some() { "Get another code" } @else { "Add a device" } }
            }
        }
    };
    Ok(page(state, body))
}

fn heading(state: &AppState, session: &WebSession, user: &User) -> Markup {
    html! {
        header {
            div {
                h1 { "clockblock" }
                p.quiet {
                    (user.display_name)
                    @if user.is_admin { " · admin" }
                }
            }
            form method="post" action=(state.link(LOGOUT_PATH)) {
                (form_token(session))
                button.plain { "Sign out" }
            }
        }
    }
}

fn code_card(state: &AppState, code: &IssuedCode) -> Markup {
    let server = state
        .public_url
        .as_deref()
        .unwrap_or("<this server's address>");
    html! {
        section.code {
            h2 { "Add a device" }
            dl {
                @if let Some(url) = &state.public_url {
                    dt { "Server" } dd { (url) }
                }
                dt { "Code" } dd.big { (code.code) }
            }
            p { "On Android: More → Server. On a computer:" }
            pre { "clockblockctl enroll " (server) " " span { (code.code) } }
            p.quiet {
                "Works once, for " (DEFAULT_CODE_TTL.as_secs() / 60) " minutes. It is not shown \
                 again."
            }
        }
    }
}

fn device_row(state: &AppState, session: &WebSession, d: &Device, now: UnixMillis) -> Markup {
    let action = state.link(&format!("/devices/{}/revoke", d.id.0));
    html! {
        li {
            div {
                strong { (d.name) }
                p.quiet {
                    (platform_name(&d.platform)) " · "
                    @match d.last_seen_at {
                        Some(t) => { "last seen " (ago(t, now)) }
                        None => { "never seen" }
                    }
                }
            }
            details {
                summary { "Remove" }
                form method="post" action=(action) {
                    (form_token(session))
                    p { "It stops syncing. To add it back, it needs a new code." }
                    button.danger { "Remove " (d.name) }
                }
            }
        }
    }
}

fn form_token(session: &WebSession) -> Markup {
    html! { input type="hidden" name="token" value=(session.form_token); }
}

fn platform_name(platform: &str) -> &str {
    match platform {
        "macos" => "Mac",
        "linux" => "Linux",
        "windows" => "Windows",
        "android" => "Android",
        "ios" => "iPhone or iPad",
        other => other,
    }
}

/// `just now`, `5 minutes ago`, `yesterday`…
fn ago(t: UnixMillis, now: UnixMillis) -> String {
    let minutes = (now.0 - t.0).max(0) / 60_000;
    let some = |n: i64, unit: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{n} {unit}{s} ago")
    };
    match minutes {
        0..=1 => "just now".into(),
        2..=59 => some(minutes, "minute"),
        60..=1439 => some(minutes / 60, "hour"),
        _ => some(minutes / 1440, "day"),
    }
}

// --- What can go wrong ---

/// A page that says so. Details are in the log.
#[derive(Debug)]
enum Problem {
    TooMany(TooMany),
    NoSignIn,
    /// The callback without its cookie: another browser, or too late.
    NotStartedHere,
    TurnedDown,
    Provider(OidcError),
    Inactive,
    SignedOut,
    StaleForm,
    NoSuchDevice,
    Internal,
}

impl From<TooMany> for Problem {
    fn from(e: TooMany) -> Self {
        Problem::TooMany(e)
    }
}

impl From<OidcError> for Problem {
    fn from(e: OidcError) -> Self {
        tracing::warn!("{e}");
        Problem::Provider(e)
    }
}

impl From<DbError> for Problem {
    fn from(e: DbError) -> Self {
        tracing::error!("{}", db::whole(&e));
        Problem::Internal
    }
}

impl From<deadpool_postgres::PoolError> for Problem {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        DbError::from(e).into()
    }
}

impl From<DirectoryError> for Problem {
    fn from(e: DirectoryError) -> Self {
        tracing::error!("{}", db::whole(&e));
        Problem::Internal
    }
}

impl From<SignInError> for Problem {
    fn from(e: SignInError) -> Self {
        match e {
            SignInError::UserInactive => Problem::Inactive,
            SignInError::Directory(e) => e.into(),
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            Problem::TooMany(_) => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many tries. Wait a minute, then try again.",
            ),
            Problem::NoSignIn => (
                StatusCode::NOT_FOUND,
                "Signing in is not set up on this server.",
            ),
            Problem::NotStartedHere => (
                StatusCode::BAD_REQUEST,
                "This sign-in took too long, or was started in another browser. Try again.",
            ),
            Problem::TurnedDown => (
                StatusCode::FORBIDDEN,
                "The identity provider didn't let you in. You may not have access to clockblock.",
            ),
            Problem::Provider(OidcError::Unavailable(_)) => (
                StatusCode::BAD_GATEWAY,
                "The identity provider can't be reached. Your devices keep working; try again \
                 later.",
            ),
            Problem::Provider(OidcError::Refused(_)) => (
                StatusCode::BAD_GATEWAY,
                "Signing in didn't work. Try again; if it keeps failing, the server's log says \
                 why.",
            ),
            Problem::Inactive => (StatusCode::FORBIDDEN, "This account is not active."),
            Problem::SignedOut => (
                StatusCode::UNAUTHORIZED,
                "You were signed out. Sign in and try again.",
            ),
            Problem::StaleForm => (
                StatusCode::FORBIDDEN,
                "This page was out of date. Go back to the start and try again.",
            ),
            Problem::NoSuchDevice => (StatusCode::NOT_FOUND, "There is no such device."),
            Problem::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Something went wrong on the server.",
            ),
        };
        let mut res = (status, message).into_response();
        res.extensions_mut().insert(Undrawn(message));
        if let Problem::TooMany(wait) = &self {
            res.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(wait.seconds()));
        }
        res
    }
}

/// The message of a problem that [`draw_problems`] still has to make a page.
#[derive(Clone, Copy)]
struct Undrawn(&'static str);

/// Makes problems a page with a way back: that link needs the server's
/// address, which an error doesn't know.
pub async fn draw_problems(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let Some(Undrawn(message)) = res.extensions().get().copied() else {
        return res;
    };
    let body = html! {
        h1 { "clockblock" }
        p { (message) }
        p { a.button href=(state.link("/")) { "Back" } }
    };
    let (mut parts, _) = res.into_parts();
    parts.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    Response::from_parts(parts, Body::from(page(&state, body).into_string()))
}

#[cfg(test)]
mod tests;
