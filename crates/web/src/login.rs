//! The login with the token of `secrets.toml` (P-147). The token is always necessary: an agent in the sandbox
//! can open the ports of this computer, but it cannot read the data folder.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Form;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use kartaro_core::secrets::{self, Secret};
use kartaro_core::{Error, platform};
use subtle::ConstantTimeEq;

use crate::{App, pages};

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
    sessions: Mutex<HashMap<String, Instant>>,
}

impl Login {
    pub(crate) fn new(token: String) -> Self {
        Self { token, sessions: Mutex::default() }
    }

    /// `true` when the request has the cookie of a login.
    pub(crate) fn allows(&self, headers: &HeaderMap) -> bool {
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let cookies = headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok());
        let mut pairs = cookies.flat_map(|value| value.split(';')).filter_map(|pair| pair.trim().split_once('='));
        pairs.any(|(name, id)| name == COOKIE && sessions.get(id).is_some_and(|start| start.elapsed() < MAX_AGE))
    }

    /// Makes a session when `token` is correct.
    fn open(&self, token: &str) -> Result<Option<String>, Error> {
        if !bool::from(self.token.as_bytes().ct_eq(token.trim().as_bytes())) {
            return Ok(None);
        }
        let id = random()?;
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|_, start| start.elapsed() < MAX_AGE);
        sessions.insert(id.clone(), Instant::now());
        Ok(Some(id))
    }
}

/// The page of the login. htmx loads the full page again when its request gets this reply.
pub(crate) fn ask(error: Option<&str>) -> Response {
    let page = Html(pages::login(error).into_string());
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
