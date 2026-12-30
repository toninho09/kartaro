//! MCP for an agent in the sandbox (M-41). `kartaro mcp` in the sandbox only relays the messages
//! between stdio and a socket. A process outside the sandbox serves them, so the agent does not open the
//! database there.
//!
//! The first line on the socket is `board` or `talk`, a tab and the data folder of the relay (empty
//! without `KARTARO_HOME`). The server replies `ok`, or `other` when it has a different data folder. All
//! the other lines are MCP messages. The process
//! outside never opens a path that the agent sends: the relay reads each attachment in the sandbox and
//! sends its bytes.
//! Doc: docs/architecture/sandbox.md

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use kartaro_core::platform::ipc::{self, Stream};
use kartaro_core::sandbox::OUTSIDE_MARK;
use kartaro_core::{Service, ToolProfile, backup, db, journal, platform};
use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Chat, KartaroMcp};

/// The variable with the path of the socket, in the sandbox.
pub const SOCKET_VAR: &str = "KARTARO_MCP_SOCKET";

/// How often the server looks at the sandbox. Each look starts a process (`ps`).
const WATCH: Duration = Duration::from_secs(1);
/// How often the server looks at its connections after the end of the sandbox, and for how long.
const POLL: Duration = Duration::from_millis(200);
const DRAIN: Duration = Duration::from_secs(2);

/// The socket of this sandbox. `None`: this process is not in a sandbox.
pub fn socket_path() -> Option<PathBuf> {
    let var = std::env::var_os(SOCKET_VAR).filter(|path| !path.is_empty()).map(PathBuf::from);
    // Some CLIs remove the variables of their MCP servers.
    var.or_else(platform::sandbox_socket)
}

/// Relays stdio to the socket `path`, until the client closes stdin. `talk` asks for the tools of the
/// conversation only (`kartaro mcp --talk`). `profile` is the value of `--tools`. `false`: `KARTARO_HOME` is not the data folder of the server,
/// so the caller serves its own database.
pub fn relay(path: &Path, talk: bool, profile: Option<ToolProfile>) -> anyhow::Result<bool> {
    let stream = Stream::connect(path)
        .with_context(|| format!("cannot connect to Kartaro outside the sandbox ({})", path.display()))?;
    // Only a folder that the user or a test chose: a CLI can remove all the variables.
    let chosen = std::env::var_os("KARTARO_HOME").is_some_and(|home| !home.is_empty());
    let home = chosen.then(|| real(&db::home_dir()));
    relay_on(stream, talk, profile, home.as_deref(), BufReader::new(io::stdin()), io::stdout(), io::stdout())
}

/// The real path of a data folder, as text.
fn real(home: &Path) -> String {
    home.canonicalize().unwrap_or_else(|_| home.into()).to_string_lossy().into_owned()
}

/// What the relay waits for.
enum Event {
    Line(io::Result<String>),
    InputEnd,
    ServerEnd,
}

fn relay_on(
    mut stream: Stream,
    talk: bool,
    profile: Option<ToolProfile>,
    home: Option<&str>,
    input: impl BufRead + Send + 'static,
    mut output: impl Write + Send + 'static,
    mut errors: impl Write,
) -> anyhow::Result<bool> {
    let lost = || anyhow!("the connection to Kartaro outside the sandbox closed");
    let tools = match profile {
        _ if talk => "talk".to_string(),
        Some(profile) => format!("board:{}", profile.as_str()),
        None => "board".to_string(),
    };
    writeln!(stream, "{tools}\t{}", home.unwrap_or_default())?;
    let mut replies = BufReader::new(stream.try_clone()?);
    let mut answer = String::new();
    replies.read_line(&mut answer)?;
    match answer.as_str() {
        "ok\n" => {}
        "other\n" => return Ok(false),
        _ => return Err(lost()),
    }
    // Each end has its own thread: the relay also ends when the socket closes and the client says nothing.
    let (events, next) = mpsc::channel();
    let server = events.clone();
    std::thread::spawn(move || {
        // One write for each line: the errors of the relay go to the same output.
        for line in replies.split(b'\n') {
            let Ok(mut line) = line else { break };
            line.push(b'\n');
            if output.write_all(&line).and_then(|()| output.flush()).is_err() {
                break;
            }
        }
        let _ = server.send(Event::ServerEnd);
    });
    std::thread::spawn(move || {
        for line in input.lines() {
            if events.send(Event::Line(line)).is_err() {
                return;
            }
        }
        let _ = events.send(Event::InputEnd);
    });
    loop {
        match next.recv()? {
            Event::Line(line) => match outgoing(line?) {
                Ok(line) => writeln!(stream, "{line}").map_err(|_| lost())?,
                Err(reply) => {
                    errors.write_all(format!("{reply}\n").as_bytes())?;
                    errors.flush()?;
                }
            },
            Event::InputEnd => break,
            Event::ServerEnd => return Err(lost()),
        }
    }
    // The server ends when it has no more input. Its last replies come before.
    stream.shutdown(Shutdown::Write)?;
    while !matches!(next.recv(), Ok(Event::ServerEnd) | Err(_)) {}
    Ok(true)
}

/// The message for the server. An `update_task` with `attachments` gets the content of the files in
/// place of their paths. `Err` is the reply to the client, when a file cannot be read.
fn outgoing(line: String) -> Result<String, String> {
    let Ok(mut message) = serde_json::from_str::<Value>(&line) else { return Ok(line) };
    if message["method"] != "tools/call" || message["params"]["name"] != "update_task" {
        return Ok(line);
    }
    let Some(args) = message["params"]["arguments"].as_object_mut() else { return Ok(line) };
    // Only the relay gives `files`.
    args.remove("files");
    let Some(paths) = args.get("attachments").and_then(Value::as_array) else { return Ok(message.to_string()) };
    let Some(paths) = paths.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else { return Ok(line) };
    let files = paths
        .into_iter()
        .map(|path| {
            Service::read_attachment(Path::new(path)).map(|(name, bytes)| json!({"name": name, "data": encode(&bytes)}))
        })
        .collect::<Result<Vec<_>, _>>();
    match files {
        Ok(files) => {
            args.remove("attachments");
            args.insert("files".into(), files.into());
            Ok(message.to_string())
        }
        Err(e) => {
            let result = json!({"content": [{"type": "text", "text": format!("error: {e}")}], "isError": true});
            Err(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}).to_string())
        }
    }
}

/// The bytes of a file in a message: two hexadecimal digits for each byte.
pub(crate) fn encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    bytes.iter().flat_map(|b| [DIGITS[usize::from(b >> 4)] as char, DIGITS[usize::from(b & 15)] as char]).collect()
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
    let pairs = text.as_bytes().chunks(2);
    pairs.map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?)).collect()
}

/// What the server knows from outside the sandbox. Nothing of this comes from the agent.
#[derive(Clone)]
struct Identity {
    profile: ToolProfile,
    db: PathBuf,
    /// The folder of the run: it gives the project.
    cwd: PathBuf,
    /// The ACP conversation of the agent (P-83).
    talk: Option<i64>,
    /// The agent also gets the question tools on its board server (`KARTARO_TALK`).
    also: Option<i64>,
    /// The member of the team of the agent (`KARTARO_MEMBER`, M-44).
    member: Option<i64>,
    project: Option<String>,
    copies: (PathBuf, PathBuf),
}

/// What `kartaro sandbox-exec` says about its sandbox.
pub struct Sandbox {
    /// The process of the sandbox. The server ends with it.
    pub pid: u32,
    /// The ACP conversation of the agent.
    pub talk: Option<i64>,
    /// The only project of the agent (M-42). `None`: the project of the folder.
    pub project: Option<String>,
}

/// The server of one sandbox, outside of it: `kartaro mcp-serve`. It listens in a new folder that only the
/// user can open, writes the path of the socket to `ready`, and serves until the sandbox ends.
/// `first_use` runs before the first connection.
pub fn serve_sandbox(
    db: PathBuf,
    sandbox: Sandbox,
    mut ready: impl Write,
    first_use: impl FnOnce() + Send + 'static,
) -> anyhow::Result<()> {
    let mut random = [0; 8];
    platform::random_bytes(&mut random)?;
    // Not `TMPDIR`: the path of a socket has a limit of about 100 bytes.
    let folder = Path::new("/tmp").join(format!("kartaro-mcp-{}", encode(&random)));
    std::fs::create_dir(&folder).with_context(|| format!("cannot make {}", folder.display()))?;
    // macOS gives `/tmp` as a link, and the profile of its sandbox needs real paths.
    let served =
        folder.canonicalize().map_err(Into::into).and_then(|f| serve_in(&f, db, sandbox, &mut ready, first_use));
    let _ = std::fs::remove_dir_all(&folder);
    served
}

fn serve_in(
    folder: &Path,
    db: PathBuf,
    sandbox: Sandbox,
    ready: &mut impl Write,
    first_use: impl FnOnce() + Send + 'static,
) -> anyhow::Result<()> {
    platform::make_private(folder)?;
    let copies = folder.join("files");
    std::fs::create_dir(&copies)?;
    std::fs::write(folder.join(OUTSIDE_MARK), "")?;
    let shown = platform::SANDBOX_FILES.map_or_else(|| copies.clone(), PathBuf::from);
    let socket = folder.join("mcp.sock");
    let listener = ipc::bind(&socket).with_context(|| format!("cannot listen on {}", socket.display()))?;
    let also = std::env::var("KARTARO_TALK").ok().and_then(|id| id.parse().ok());
    let Sandbox { pid, talk, project } = sandbox;
    let (member, cwd) = (crate::member_from_env(), std::env::current_dir()?);
    let profile = crate::profile_from_env();
    let identity = Identity { db, cwd, profile, talk, also, member, project, copies: (copies, shown) };
    writeln!(ready, "{}", socket.display())?;
    ready.flush()?;

    let open = Arc::new(AtomicUsize::new(0));
    let connections = open.clone();
    std::thread::spawn(move || {
        // The event table stays small and the database gets its daily copy also when only agents use it
        // (rule 7). Not before the first connection: a sandbox with no MCP does not touch the data folder.
        let prune = Arc::new(Once::new());
        let mut first_use = Some(first_use);
        while let Ok((stream, _)) = listener.accept() {
            let (identity, open, prune) = (identity.clone(), connections.clone(), prune.clone());
            if let Some(first_use) = first_use.take() {
                first_use();
            }
            open.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                prune.call_once(|| {
                    let pruned = Service::open(&identity.db).and_then(|mut svc| svc.prune_events());
                    if let Err(e) = pruned {
                        journal::warn("events.prune", "", e.to_string());
                    }
                    if let Err(e) = backup::daily(&identity.db) {
                        journal::error("backup.daily", "", &e);
                    }
                });
                if let Err(e) = serve_connection(stream, &identity) {
                    journal::warn("mcp.socket", "", format!("{e:#}"));
                }
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    while platform::process_running(pid) {
        std::thread::sleep(WATCH);
    }
    // A call that runs can end.
    let end = Instant::now() + DRAIN;
    while open.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(POLL);
    }
    Ok(())
}

fn serve_connection(mut stream: Stream, identity: &Identity) -> anyhow::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let mut hello = String::new();
    input.by_ref().take(8 * 1024).read_line(&mut hello)?;
    let (tools, home) = hello.strip_suffix('\n').and_then(|hello| hello.split_once('\t')).unwrap_or_default();
    // With no `--tools`, the profile of the agent of this server.
    let (tools, profile) = match tools.split_once(':') {
        Some((tools, name)) => (tools, ToolProfile::parse(name).unwrap_or_default()),
        None => (tools, identity.profile),
    };
    let chat = match tools {
        "board" => identity.also.map(Chat::Also),
        "talk" => Some(Chat::Only(identity.talk.context("this agent has no conversation")?)),
        _ => bail!("the client did not say which tools it needs"),
    };
    // Compared as text: the server opens no path of the client.
    if !home.is_empty() && identity.db.parent().is_none_or(|own| real(own) != home) {
        stream.write_all(b"other\n")?;
        return Ok(());
    }
    stream.write_all(b"ok\n")?;
    let server = KartaroMcp::new(identity.db.clone(), identity.cwd.clone())?
        .with_profile(profile)
        .with_chat(chat)?
        .sandboxed(identity.project.as_deref())?
        // After the limit: a member of another project is not valid.
        .with_member(identity.member)
        .sharing(identity.copies.0.clone(), identity.copies.1.clone());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    let (mut from_server, mut to_server) = tokio::io::split(theirs);

    // The threads move the bytes between the socket and the server: there is no async socket for all systems.
    let handle = rt.handle().clone();
    std::thread::spawn(move || {
        let mut buffer = [0; 64 * 1024];
        while let Ok(n @ 1..) = input.read(&mut buffer) {
            if handle.block_on(to_server.write_all(&buffer[..n])).is_err() {
                break;
            }
        }
        let _ = handle.block_on(to_server.shutdown());
    });
    let handle = rt.handle().clone();
    let mut output = stream;
    let writer = std::thread::spawn(move || {
        let mut buffer = [0; 64 * 1024];
        while let Ok(n @ 1..) = handle.block_on(from_server.read(&mut buffer)) {
            if output.write_all(&buffer[..n]).is_err() {
                break;
            }
        }
        let _ = output.shutdown(Shutdown::Both);
    });
    let served = rt.block_on(async move {
        let running = server.serve(ours).await?;
        running.waiting().await?;
        anyhow::Ok(())
    });
    let _ = writer.join();
    // As `serve_stdio`: do not wait for a blocking wait with no limit.
    rt.shutdown_timeout(Duration::from_secs(1));
    served
}
