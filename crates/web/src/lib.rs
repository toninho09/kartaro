//! The web interface (P-146). It only reads the board: it writes nothing in the database, marks no card as
//! seen and starts no agent. The HTML comes from the server, and htmx puts the new parts in the page.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Context;
use axum::Router;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use kartaro_core::config::{self, Config};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Error, Service};
use tokio::sync::watch;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::WatchStream;

mod login;
mod pages;

pub use login::token;

/// The browser runs only the files of this server. A text of a card cannot start a script, also when a page
/// does not escape it.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

struct App {
    /// One connection. A page reads it on a thread that can block.
    svc: Mutex<Service>,
    /// The data folder. It has `config.toml`.
    home: PathBuf,
    login: login::Login,
    /// The number of the last event of the board.
    changes: watch::Receiver<i64>,
}

type Shared = State<Arc<App>>;

/// Serves the board of the database `db` on this computer until the process ends. `ready` gets the address.
pub fn serve(db: &Path, home: &Path, port: u16, ready: impl FnOnce(SocketAddr)) -> anyhow::Result<()> {
    let (token, _) = token(home)?;
    let router = router(db, home, token)?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    runtime.block_on(async move {
        // Never another address (P-147): a tunnel with TLS gives the access from outside.
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
        let listener = listener.with_context(|| format!("cannot listen on port {port}"))?;
        ready(listener.local_addr()?);
        Ok(axum::serve(listener, router).await?)
    })
}

/// The pages of the server. `token` is the secret of the login.
pub fn router(db: &Path, home: &Path, token: String) -> Result<Router, Error> {
    let svc = Service::open(db)?;
    let app = App {
        svc: Mutex::new(svc),
        home: home.to_path_buf(),
        login: login::Login::new(token),
        changes: watch_events(db)?,
    };
    let app = Arc::new(app);
    Ok(Router::new()
        .route("/", get(projects))
        .route("/p/{key}", get(board))
        .route("/p/{key}/{number}", get(card))
        .route("/events", get(events))
        .route("/login", post(login::login))
        .route("/assets/{file}", get(asset))
        .fallback(async || problem(StatusCode::NOT_FOUND, "This page does not exist."))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app))
}

/// Sends the number of the last event after each change of the database.
fn watch_events(db: &Path) -> Result<watch::Receiver<i64>, Error> {
    let svc = Service::open(db)?;
    let (sender, receiver) = watch::channel(svc.last_seq()?);
    kartaro_app::worker::watch_database(db.to_path_buf(), move || {
        if let Some(seq) = svc.last_seq().or_log("read.last_seq") {
            sender.send_if_modified(|old| std::mem::replace(old, seq) != seq);
        }
        // The server ended.
        !sender.is_closed()
    });
    Ok(receiver)
}

/// Asks for the login, and puts the headers of the security in each reply.
async fn guard(State(app): Shared, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let open = path == "/login" || path.starts_with("/assets/");
    let mut response =
        if open || app.login.allows(request.headers()) { next.run(request).await } else { login::ask(None) };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // The browser must not keep the cards after the login ends.
    headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}

/// Runs `read` on a thread that can block, and makes the reply from its page.
async fn page(
    app: Arc<App>,
    read: impl FnOnce(&Service, &Config) -> Result<maud::Html, Error> + Send + 'static,
) -> Response {
    let work = tokio::task::spawn_blocking(move || {
        // An error in the file is a message of the board. Here the defaults are sufficient.
        let config = config::read(&app.home).or_log("config.load").unwrap_or_default();
        read(&app.svc.lock().unwrap_or_else(PoisonError::into_inner), &config)
    });
    match work.await {
        Ok(Ok(page)) => Html(page.into_string()).into_response(),
        Ok(Err(Error::NotFound(e))) => problem(StatusCode::NOT_FOUND, &e),
        Ok(Err(e)) => {
            journal::error("web.page", "", &e);
            problem(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
        Err(e) => {
            journal::error("web.page", "", &e);
            problem(StatusCode::INTERNAL_SERVER_ERROR, "The page has an error. The service log has more data.")
        }
    }
}

fn problem(status: StatusCode, text: &str) -> Response {
    (status, Html(pages::problem(text).into_string())).into_response()
}

async fn projects(State(app): Shared) -> Response {
    page(app, pages::projects).await
}

#[derive(serde::Deserialize)]
struct Filter {
    #[serde(default)]
    q: String,
}

async fn board(State(app): Shared, UrlPath(key): UrlPath<String>, Query(filter): Query<Filter>) -> Response {
    page(app, move |svc, config| pages::board(svc, config, &key, &filter.q)).await
}

async fn card(State(app): Shared, UrlPath((key, number)): UrlPath<(String, i64)>) -> Response {
    page(app, move |svc, _| pages::card(svc, &format!("{key}#{number}"))).await
}

/// One `change` for each change of the board. The first one comes at once: the board can change between the
/// read of the page and this connection, also when the browser connects again.
async fn events(State(app): Shared) -> impl IntoResponse {
    let changes = WatchStream::new(app.changes.clone());
    let events =
        changes.map(|seq| Ok::<_, std::convert::Infallible>(Event::default().event("change").data(seq.to_string())));
    Sse::new(events).keep_alive(KeepAlive::default())
}

async fn asset(UrlPath(file): UrlPath<String>) -> Response {
    let (kind, content): (_, &'static [u8]) = match file.as_str() {
        "htmx.js" => ("text/javascript", include_bytes!("../assets/htmx.min.js")),
        "sse.js" => ("text/javascript", include_bytes!("../assets/sse.min.js")),
        "style.css" => ("text/css", include_bytes!("../assets/style.css")),
        "icon.png" => ("image/png", include_bytes!("../../gui/assets/icon.png")),
        _ => return problem(StatusCode::NOT_FOUND, "This file does not exist."),
    };
    // The address of an asset has the version of Kartaro.
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "public, max-age=86400")], content).into_response()
}
