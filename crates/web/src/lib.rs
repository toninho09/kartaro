//! The web interface (P-146). The HTML comes from the server, and htmx puts the new parts in the page.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use kartaro_core::config::{self, Config, ThemeChoice};
use kartaro_core::forge::{Client, ForgeSettings};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Error, Service, connect};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{BroadcastStream, WatchStream};

mod actions;
mod activity;
mod address;
mod agents;
mod away;
mod board;
mod card;
mod card_actions;
mod chart;
mod chats;
mod code;
mod command;
mod costs;
mod draft;
mod feed;
mod git;
mod highlight;
mod issues;
mod jobs;
mod layer;
mod live;
mod login;
mod markdown;
mod plans;
mod pool;
mod projects;
mod question;
mod schedules;
mod shell;
mod talk;
mod theme;
mod ui;

use address::Params;
use live::News;
pub use login::token;

/// The browser runs only the files of this server. A text of a card cannot start a script, also when a page
/// does not escape it.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

struct App {
    pool: pool::Pool,
    /// The data folder. It has `config.toml`.
    home: PathBuf,
    login: login::Login,
    live: Arc<live::Live>,
    /// The `kartaro` binary, which starts the agents.
    exe: PathBuf,
    jobs: jobs::Jobs,
    /// Makes the client of a git server.
    client: ClientOf,
    /// The profiles and the models that a CLI knows, by the kind of the list, the CLI and the project.
    lists: Mutex<HashMap<(String, String, String), Vec<String>>>,
}

type Shared = State<Arc<App>>;

/// `Client::new`. A test gives a false server.
pub type ClientOf = Arc<dyn Fn(&ForgeSettings) -> Result<Client, Error> + Send + Sync>;

/// The cookie of the theme. Each browser has its own.
const THEME: &str = "kartaro_theme";

/// The browser that sends a request.
#[derive(Clone)]
struct Browser {
    session: Arc<login::Session>,
    /// `None` = the theme of `config.toml`.
    theme: Option<ThemeChoice>,
}

/// Serves the board of the database `db` on this computer until `Ctrl+C`. `ready` gets the address.
pub fn serve(db: &Path, home: &Path, port: u16, ready: impl FnOnce(SocketAddr)) -> anyhow::Result<()> {
    let (token, _) = token(home)?;
    let app = app(db, home, token, connect::kartaro_exe()?, Arc::new(Client::new))?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    runtime.block_on(async move {
        // Never another address (P-147): a tunnel with TLS gives the access from outside.
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
        let listener = listener.with_context(|| format!("cannot listen on port {port}"))?;
        ready(listener.local_addr()?);
        // After the port: a second server on the same port ends and starts no agent.
        let agents = app.live.start_agents(db, app.exe.clone())?;
        let served = axum::serve(listener, routes(app.clone())).into_future();
        tokio::select! {
            end = served => end?,
            stop = tokio::signal::ctrl_c() => stop?,
        }
        tokio::join!(app.jobs.end(), app.live.end(agents));
        Ok(())
    })
}

/// The pages of the server. `token` is the secret of the login.
pub fn router(db: &Path, home: &Path, token: String) -> Result<Router, Error> {
    router_with(db, home, token, connect::kartaro_exe()?, Arc::new(Client::new))
}

/// `router` with another program for the agents and another client for the git servers.
pub fn router_with(db: &Path, home: &Path, token: String, exe: PathBuf, client: ClientOf) -> Result<Router, Error> {
    Ok(routes(app(db, home, token, exe, client)?))
}

fn app(db: &Path, home: &Path, token: String, exe: PathBuf, client: ClientOf) -> Result<Arc<App>, Error> {
    Ok(Arc::new(App {
        pool: pool::Pool::new(db.to_path_buf())?,
        home: home.to_path_buf(),
        login: login::Login::new(token),
        live: live::Live::new(db, home)?,
        exe,
        jobs: jobs::Jobs::new(),
        client,
        lists: Mutex::default(),
    }))
}

fn routes(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(all_projects))
        .route("/p/{key}", get(project))
        .route("/p/{key}/{number}", get(card))
        .route("/events", get(events))
        .route("/login", post(login::login))
        .route("/assets/{file}", get(asset))
        .merge(actions::routes())
        .merge(agents::routes())
        .merge(chats::routes())
        .merge(plans::routes())
        .merge(schedules::routes())
        .merge(activity::routes())
        .merge(away::routes())
        .merge(issues::routes())
        .merge(draft::routes())
        .merge(talk::routes())
        .merge(card_actions::routes())
        .merge(code::routes())
        .merge(git::routes())
        .merge(layer::routes())
        .fallback(async || problem(StatusCode::NOT_FOUND, "This page does not exist."))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// `true` when the page that sends the request comes from this server. Another port of the same host is the same
/// site for a cookie with `SameSite=Strict`, and an agent can open a server there. So a write also needs this.
fn own_origin(headers: &HeaderMap) -> bool {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let origin = text(header::ORIGIN).and_then(|origin| origin.split_once("://")).map(|(_, host)| host);
    origin.is_some_and(|origin| text(header::HOST).is_some_and(|host| host.eq_ignore_ascii_case(origin)))
}

/// Asks for the login, refuses a write from another page, and puts the headers of the security in each reply.
async fn guard(State(app): Shared, mut request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let open = path == "/login" || path.starts_with("/assets/");
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    let mut response = if !reads && !own_origin(request.headers()) {
        problem(StatusCode::FORBIDDEN, "The request does not come from a page of this server.")
    } else if open {
        next.run(request).await
    } else if let Some(session) = app.login.session(request.headers()) {
        let theme = login::cookie(request.headers(), THEME).and_then(actions::theme_of);
        request.extensions_mut().insert(Browser { session, theme });
        next.run(request).await
    } else {
        login::ask(None)
    };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // Not `no-referrer`: with it, a browser sends `Origin: null` with a form, and `own_origin` refuses the form.
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    // The browser must not keep the cards after the login ends.
    headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}

/// Runs `read` on a thread that can block, and makes the reply from its page.
async fn page(
    app: Arc<App>,
    browser: Browser,
    read: impl FnOnce(&Service, &Config) -> Result<maud::Html, Error> + Send + 'static,
) -> Response {
    let work = tokio::task::spawn_blocking(move || {
        // An error in the file is a message of the board. Here the defaults are sufficient.
        let mut config = config::read(&app.home).or_log("config.load").unwrap_or_default();
        config.gui.theme = browser.theme.unwrap_or(config.gui.theme);
        app.pool.read(|svc| read(svc, &config))
    });
    match work.await {
        Ok(Ok(page)) => Html(page.into_string()).into_response(),
        Ok(Err(Error::NotFound(e))) => problem(StatusCode::NOT_FOUND, &e),
        Ok(Err(e @ Error::Db(_))) => {
            journal::error("web.page", "", &e);
            problem(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
        Ok(Err(e)) => problem(StatusCode::UNPROCESSABLE_ENTITY, &e.to_string()),
        Err(e) => {
            journal::error("web.page", "", &e);
            problem(StatusCode::INTERNAL_SERVER_ERROR, "The page has an error. The service log has more data.")
        }
    }
}

fn problem(status: StatusCode, text: &str) -> Response {
    (status, Html(shell::problem(text).into_string())).into_response()
}

type Who = Extension<Browser>;

/// "All projects", or a view of the cards of all the projects.
async fn all_projects(State(app): Shared, Extension(who): Who, Query(params): Query<Params>) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, config| board::page(svc, config, &live, params, None, |_, _| Ok(None))).await
}

async fn project(
    State(app): Shared,
    Extension(who): Who,
    UrlPath(key): UrlPath<String>,
    Query(params): Query<Params>,
) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, config| board::page(svc, config, &live, params, Some(&key), |_, _| Ok(None))).await
}

/// The dialog of a card, over its board.
async fn card(
    State(app): Shared,
    Extension(who): Who,
    UrlPath((key, number)): UrlPath<(String, i64)>,
    Query(params): Query<Params>,
) -> Response {
    let live = app.live.clone();
    page(app, who, move |svc, config| {
        let reference = format!("{key}#{number}");
        let under = (!params.all).then_some(key.as_str());
        board::page(svc, config, &live, params, under, |page, agents| {
            card::dialog(page, agents, &live.home, &reference).map(Some)
        })
    })
    .await
}

/// One `change` for each change of the board. The first one comes at once: the board can change between the
/// read of the page and this connection, also when the browser connects again.
async fn events(State(app): Shared, Extension(who): Extension<Browser>) -> impl IntoResponse {
    let changes = WatchStream::new(app.live.changes());
    let changes = changes.map(|(seq, flow)| Event::default().event("change").data(format!("{seq}.{flow}")));
    let news = BroadcastStream::new(app.jobs.news()).filter_map(Result::ok);
    let news = news.map(move |news| Event::default().event("reply").data(news.text(who.session.id)));
    let live = BroadcastStream::new(app.live.news()).filter_map(Result::ok).filter_map(|news| match news {
        News::Notice(notice) => Some(Event::default().event("notice").data(notice.text())),
        News::Talk(id) => Some(Event::default().event("talk").data(id.to_string())),
    });
    let all = changes.merge(news).merge(live);
    Sse::new(all.map(Ok::<_, std::convert::Infallible>)).keep_alive(KeepAlive::default())
}

async fn asset(UrlPath(file): UrlPath<String>) -> Response {
    let (kind, content): (_, &'static [u8]) = match file.as_str() {
        "htmx.js" => ("text/javascript", include_bytes!("../assets/htmx.min.js")),
        "sse.js" => ("text/javascript", include_bytes!("../assets/sse.min.js")),
        "morph.js" => ("text/javascript", include_bytes!("../assets/morph.min.js")),
        "app.js" => ("text/javascript", include_bytes!("../assets/app.js")),
        "talk.js" => ("text/javascript", include_bytes!("../assets/talk.js")),
        "style.css" => ("text/css", include_bytes!("../assets/style.css")),
        "theme.css" => ("text/css", theme::CSS.as_bytes()),
        "icons.svg" => ("image/svg+xml", ui::ICONS.as_bytes()),
        "icon.png" => ("image/png", include_bytes!("../../gui/assets/icon.png")),
        _ => return problem(StatusCode::NOT_FOUND, "This file does not exist."),
    };
    // The address of an asset has the version of Kartaro.
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "public, max-age=86400")], content).into_response()
}
