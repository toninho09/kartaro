//! The login with the token of `secrets.toml` (P-152). The token is always necessary: an agent in the sandbox
//! can open the ports of this computer, but it cannot read the data folder.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::Form;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use kartaro_app::undo::UndoStack;
use kartaro_core::secrets::{self, Secret};
use kartaro_core::{Error, platform};
use subtle::ConstantTimeEq;

use crate::pool::lock;
use crate::{App, shell};

const COOKIE: &str = "kartaro_session";
const DAY: u64 = 24 * 60 * 60;
/// The time of a login.
const MAX_AGE: Duration = Duration::from_secs(30 * DAY);

/// The token of the data folder `home`. `true`: the function made it now.
pub fn token(home: &Path) -> Result<(String, bool), Error> {
    if let Some(token) = secrets::read(home)?.get(Secret::WebToken) {
        return Ok((token.to_string(), false));
    }
    let token = random()?;
    secrets::set(home, Secret::WebToken, &token)?;
    Ok((token, true))
}

/// 32 random bytes as text.
fn random() -> Result<String, Error> {
    let mut bytes = [0; 32];
    platform::random_bytes(&mut bytes).map_err(|e| Error::Invalid(format!("cannot make a random token: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The token and the browsers that gave it. A cookie goes to all the ports of a host name, thus also to a
/// server of an agent. So the cookie has a random text and not the token, and it ends with this process.
pub(crate) struct Login {
    token: String,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// The number of the next login.
    next: AtomicU64,
}

/// A browser with a login.
pub(crate) struct Session {
    /// The number of the login in this process.
    pub id: u64,
    start: Instant,
    /// The changes that Undo reverts. Each login has its own.
    undo: Mutex<UndoStack>,
    batches: AtomicU64,
}

impl Session {
    fn is_valid(&self) -> bool {
        self.start.elapsed() < MAX_AGE
    }

    pub(crate) fn undo(&self) -> MutexGuard<'_, UndoStack> {
        lock(&self.undo)
    }

    /// The number of a new batch operation (`UndoStack`).
    pub(crate) fn batch(&self) -> u64 {
        self.batches.fetch_add(1, Ordering::Relaxed)
    }
}

/// The value of the cookie `name`.
pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let cookies = headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok());
    let mut pairs = cookies.flat_map(|value| value.split(';')).filter_map(|pair| pair.trim().split_once('='));
    pairs.find(|(own, _)| *own == name).map(|(_, value)| value)
}

impl Login {
    pub(crate) fn new(token: String) -> Self {
        Self { token, sessions: Mutex::default(), next: AtomicU64::new(0) }
    }

    /// The login of the request.
    pub(crate) fn session(&self, headers: &HeaderMap) -> Option<Arc<Session>> {
        let session = lock(&self.sessions).get(cookie(headers, COOKIE)?).cloned();
        session.filter(|session| session.is_valid())
    }

    /// Makes a session when `token` is correct.
    fn open(&self, token: &str) -> Result<Option<String>, Error> {
        if !bool::from(self.token.as_bytes().ct_eq(token.trim().as_bytes())) {
            return Ok(None);
        }
        let id = random()?;
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let session = Session { id: number, start: Instant::now(), undo: Mutex::default(), batches: AtomicU64::new(0) };
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, session| session.is_valid());
        sessions.insert(id.clone(), Arc::new(session));
        Ok(Some(id))
    }
}

/// The page of the login. htmx loads the full page again when its request gets this reply.
pub(crate) fn ask(error: Option<&str>) -> Response {
    let page = Html(shell::login(error).into_string());
    (StatusCode::UNAUTHORIZED, [("hx-refresh", "true")], page).into_response()
}

#[derive(serde::Deserialize)]
pub(crate) struct Fields {
    token: String,
}

pub(crate) async fn login(State(app): State<Arc<App>>, headers: HeaderMap, Form(fields): Form<Fields>) -> Response {
    match app.login.open(&fields.token) {
        Ok(Some(id)) => {
            // The tunnel has the TLS and tells it in this header.
            let tls = headers.get("x-forwarded-proto").is_some_and(|proto| proto == "https");
            let secure = if tls { "; Secure" } else { "" };
            let age = MAX_AGE.as_secs();
            let cookie = format!("{COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}");
            ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
        }
        Ok(None) => ask(Some("This token is not correct.")),
        Err(e) => crate::problem(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}
