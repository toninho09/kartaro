//! `kartaro`: the board GUI, the MCP server and a small CLI in one binary.
//! Doc: docs/cli/commands.md

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use kartaro_core::config::ThemeChoice;
use kartaro_core::forge::{Delivery, ForgeKind, ForgeSettings, OnOpen, OnProblem};
use kartaro_core::gui_client::{Reply, request};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::sandbox::{Policy, SECRETS};
use kartaro_core::{
    Actor, AgentChoice, Answer, Autonomy, AutonomySetup, CheckItem, CheckMode, CheckOnFailure, CodeChange, CodeSpec,
    CommentKind, Event, MemberDraft, NewTask, Project, ProjectCosts, Question, SandboxChange, Service, Spent, Status,
    TaskUpdate, backup, civil_time, config, connect, db, dispatch, doctor, parse_priority, repo, schedule, usage,
};

/// Prints one line to stdout. A closed pipe (for example `kartaro watch | head -1`) ends the
/// process with exit code 0. `println!` panics in that case.
macro_rules! out {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        if let Err(e) = writeln!(std::io::stdout(), $($arg)*) {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                std::process::exit(0);
            }
            return Err(e.into());
        }
    }};
}

mod args;
mod forge;
mod watch;

use args::{Cli, Cmd, DevCmd, IssuesCmd, OnOff, ProjectCmd};
use watch::watch;

// One binary: no command here opens the GUI (A-01).
fn main() -> Result<()> {
    let started = Instant::now();
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // Before the config and the log: this process only becomes the command of the agent.
    if let Some(Cmd::SandboxExec { policy, command }) = &cli.command {
        return sandbox_exec(policy, command);
    }
    // Before the log too: the server writes nothing until the agent uses it.
    if let Some(Cmd::McpServe { sandbox, talk, project }) = cli.command {
        let (home, db) = (db::home_dir(), db::default_db_path());
        let first_use = move || {
            let level = config::read(&home).unwrap_or_default().log_level;
            journal::init(&home, "mcp", level);
            journal::log_panics();
        };
        let identity = kartaro_mcp::Sandbox { pid: sandbox, talk, project };
        return kartaro_mcp::serve_sandbox(db, identity, std::io::stdout(), first_use);
    }
    // In a sandbox, the database is outside: `mcp` only relays its messages.
    if let Some(Cmd::Mcp { talk, tools }) = &cli.command
        && let Some(socket) = kartaro_mcp::socket_path()
        && kartaro_mcp::relay(&socket, talk.is_some(), *tools)?
    {
        return Ok(());
    }
    let home = db::home_dir();
    // No command opens the database there, and no command makes an empty one.
    if kartaro_core::sandbox::hidden_data(&home) {
        bail!(
            "the sandbox hides the data folder of Kartaro ({}): use the tools of the MCP server `kartaro`",
            home.display()
        );
    }
    // The board shows an error of the config.
    let config = config::read(&home).unwrap_or_default();
    kartaro_core::platform::use_shell(config.windows.shell);
    // The doctor changes nothing, so it writes no log.
    if !matches!(cli.command, Some(Cmd::Doctor)) {
        let source = match cli.command {
            None => "gui",
            Some(Cmd::Mcp { .. }) => "mcp",
            Some(_) => "cli",
        };
        journal::init(&home, source, config.log_level);
        journal::log_panics();
        journal::info("start", "", matches.subcommand_name().unwrap_or("board"));
    }
    start(cli, started).inspect_err(|e| journal::error("exit", "", format!("{e:#}")))
}

/// Becomes `command` in the sandbox. It returns only when the sandbox cannot start.
fn sandbox_exec(policy: &Path, command: &[OsString]) -> Result<()> {
    // The script, the policy and the log of a run have the same name.
    let log = policy.with_extension("log").canonicalize().ok();
    let mut policy = Policy::read(policy)?;
    policy.log = log;
    policy.socket = Some(start_mcp_server(&policy)?);
    // The agent starts `kartaro mcp`, also when the binary is in a folder that the sandbox hides.
    let exe = std::env::current_exe()?.canonicalize()?;
    if exe.starts_with("/tmp") || policy.private.as_ref().is_some_and(|data| exe.starts_with(data)) {
        policy.read_only.push(exe);
    }
    Err(kartaro_core::platform::sandbox_exec(&policy, command).into())
}

/// Starts `kartaro mcp-serve` for this sandbox and returns its socket. The server has its own process
/// tree, so a stop of the agent does not end it: it ends when the sandbox ends, and removes its folder.
fn start_mcp_server(policy: &Policy) -> Result<PathBuf> {
    let mut server = Command::new(std::env::current_exe()?);
    // This process becomes the sandbox, so its ID stays.
    server.args(["mcp-serve", "--sandbox", &std::process::id().to_string()]);
    if let Some(talk) = policy.talk {
        server.args(["--talk", &talk.to_string()]);
    }
    if !policy.project.is_empty() {
        server.args(["--project", &policy.project]);
    }
    // The server uses the data folder that the sandbox hides, also when the start lost the variable.
    if let Some(data) = &policy.private {
        server.env("KARTARO_HOME", data);
    }
    server.current_dir(&policy.dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = kartaro_core::platform::spawn_tree(&mut server).context("cannot start the MCP server")?;
    let mut socket = String::new();
    if let Some(out) = child.stdout.take() {
        BufReader::new(out).read_line(&mut socket)?;
    }
    if socket.trim().is_empty() {
        let mut why = String::new();
        if let Some(mut errors) = child.stderr.take() {
            errors.read_to_string(&mut why)?;
        }
        bail!("cannot start the MCP server of the sandbox: {}", why.trim());
    }
    Ok(socket.trim().into())
}

/// Runs the command. No command opens the board.
fn start(cli: Cli, started: Instant) -> Result<()> {
    let path = db::default_db_path();
    match cli.command {
        None => {
            if kartaro_core::platform::leave_console() {
                return Ok(());
            }
            #[allow(unused_mut)]
            let mut opts = kartaro_gui::RunOptions {
                started: cli.timing.then_some(started),
                project: cli.project,
                theme: cli.theme,
                bench_scroll: cli.bench_scroll,
                bench_poll: cli.bench_poll,
                ..Default::default()
            };
            #[cfg(feature = "screenshot")]
            {
                opts.screenshot = cli.screenshot;
                opts.open = cli.open;
                opts.select = cli.select;
                opts.group = cli.group;
                opts.filter = cli.filter;
                opts.activity = cli.activity;
            }
            let svc = match Service::open(&path).context(OPEN_HELP) {
                Ok(svc) => svc,
                Err(e) => {
                    kartaro_gui::run_error(format!("{e:#}"));
                    return Err(e);
                }
            };
            kartaro_gui::mark("db open");
            if opts.screenshot.is_none() {
                start_backups(path);
            }
            kartaro_gui::run(svc, opts)
        }
        Some(Cmd::Mcp { talk, tools }) => {
            // The event table stays small also when only agents use the database (rule 7).
            let mut svc = Service::open(&path).context(OPEN_HELP)?;
            svc.prune_events().or_log("events.prune");
            start_backups(path.clone());
            // Pi gets no server from ACP. Its own server knows the conversation from the variable.
            let env = || std::env::var("KARTARO_TALK").ok()?.parse().ok().map(kartaro_mcp::Chat::Also);
            let chat = talk.map(kartaro_mcp::Chat::Only).or_else(env);
            let profile = tools.unwrap_or_else(kartaro_mcp::profile_from_env);
            kartaro_mcp::serve_stdio(path, profile, chat, kartaro_mcp::member_from_env())?
        }
        // The restore does not open the database first: the database can be damaged.
        Some(Cmd::Restore { name }) => restore(&path, name.as_deref())?,
        // The doctor changes nothing. An open of the service can change the schema.
        Some(Cmd::Doctor) => doctor()?,
        Some(cmd) => run(cmd, &mut Service::open(&path)?)?,
    }
    Ok(())
}

/// The next step when the database does not open.
const OPEN_HELP: &str = "cannot open the database; run `kartaro doctor`, then `kartaro restore` to use a backup";

/// Prints what can stop Kartaro from working. The exit code is 1 when there is an error.
fn doctor() -> Result<()> {
    let list = doctor::run(&db::home_dir(), kartaro_core::platform::login_shell_path());
    for f in &list {
        out!("{:<5} {}: {}", f.level.as_str(), f.name, f.detail);
        if !f.fix.is_empty() {
            out!("      fix: {}", f.fix);
        }
    }
    let count = |level| list.iter().filter(|f| f.level == level).count();
    let errors = count(doctor::Level::Error);
    out!("{errors} errors, {} warnings", count(doctor::Level::Warn));
    if errors > 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// Makes the daily copy of the database now and then checks each hour (A-22).
fn start_backups(path: PathBuf) {
    std::thread::spawn(move || {
        loop {
            if let Err(e) = backup::daily(&path) {
                journal::error("backup.daily", "", &e);
                eprintln!("kartaro: the daily backup failed: {e}");
            }
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

/// Lists the backups, or puts the backup `name` in the database.
fn restore(path: &Path, name: Option<&str>) -> Result<()> {
    let Some(name) = name else {
        let names = backup::list(path)?;
        if names.is_empty() {
            out!("no backups in {}", backup::dir(path).display());
        }
        for name in names {
            out!("{name}");
        }
        return Ok(());
    };
    let restored = backup::restore(path, name)?;
    out!("restored {name}");
    if let Some(before) = &restored.before {
        out!("the old database is in {}", before.display());
    }
    if restored.damaged {
        out!("the old database was damaged; start the board and the agents again");
    }
    Ok(())
}

/// Starts the headless agents of the workflows until the process stops.
fn work(project: Option<String>, svc: &mut Service) -> Result<()> {
    let project = project.map(|key| svc.project(&key).map(|p| p.key)).transpose()?;
    let home = db::home_dir();
    let mut dispatcher = dispatch::Dispatcher::new(home.clone(), connect::kartaro_exe()?, false, project.clone());
    out!("waiting for cards; the rules that use a terminal start only in the board");
    let mut enabled = false;
    for p in svc.list_projects()? {
        if project.as_ref().is_none_or(|key| *key == p.key) {
            // An error of one project does not stop the others (A-30). The step shows it.
            enabled |= svc.workflow(&p.key).or_log("read.workflow").is_some_and(|wf| wf.enabled())
                || svc.schedules(&p.key).or_log("read.schedules").is_some_and(|list| list.iter().any(|s| s.enabled));
        }
    }
    if !enabled {
        out!("no workflow and no schedule is on; turn one on in the board");
    }
    let mut watch = svc.watch();
    loop {
        let version = svc.data_version()?;
        // An error of one step (for example a busy database) does not stop the command.
        // The user can be in the middle of an edit, so this moves no file.
        match config::read(&home) {
            Ok(mut config) => {
                // The default agent must be an installed one.
                config.find_agents(kartaro_core::platform::login_shell_path());
                let step = dispatcher.tick(svc, &config);
                for e in step.errors {
                    eprintln!("kartaro: {e}");
                }
                for (run, _) in step.started {
                    out!("{} {} started ({})", run.reference, run.choice.agent, run.rule.as_str());
                }
            }
            Err(e) => {
                let e = format!("{}: {e}", config::path(&home).display());
                journal::error("config.load", "", &e);
                eprintln!("kartaro: {e}");
            }
        }
        // One second collects the writes that come together.
        std::thread::sleep(Duration::from_secs(1));
        let pause = dispatcher.pause(svc).or_log("dispatcher.pause").unwrap_or(Duration::from_secs(5));
        if let Err(e) = svc.wait_change(&mut watch, version, Some(pause)) {
            journal::error("watch.wait", "", &e);
            eprintln!("kartaro: {e}");
        }
    }
}

fn current_project(svc: &Service, key: Option<&str>) -> Result<Project> {
    let cwd = std::env::current_dir()?;
    Ok(match key {
        Some(k) => svc.project(k)?,
        None => svc.resolve_project(&cwd)?.with_context(|| {
            format!("no project is linked to {}. Use -p <key>, or run `kartaro project add <key>`", cwd.display())
        })?,
    })
}

/// The first identity of the current directory: the main git remote, or the path.
fn current_identity() -> Result<String> {
    let cwd = std::env::current_dir()?;
    repo::identities(&cwd).into_iter().next().context("cannot read the current directory")
}

// The commands are full words and call `Service` directly (A-10).
fn run(cmd: Cmd, svc: &mut Service) -> Result<()> {
    match cmd {
        Cmd::Mcp { .. } | Cmd::McpServe { .. } | Cmd::Doctor | Cmd::Restore { .. } | Cmd::SandboxExec { .. } => {
            unreachable!()
        }
        // `add` prints the same task line as `list` (A-20).
        Cmd::Add { title, project, tags, priority, status, waits_on, human, parent, description } => {
            let p = current_project(svc, project.as_deref())?;
            let new = NewTask {
                title,
                description,
                tags,
                priority: priority.as_deref().map(parse_priority).transpose()?,
                status: status.as_deref().map(Status::parse).transpose()?,
                waits_on,
                human,
                steps: Vec::new(),
                parent,
                reviewers: None,
            };
            let t = svc.create_task(&Actor::Human, &p.key, new)?;
            out!("{}", kartaro_mcp::task_line(&t));
        }
        Cmd::Work { project } => work(project, svc)?,
        Cmd::RunExec { id } => dispatch::exec(svc, &db::home_dir(), id)?,
        Cmd::AlertExec => dispatch::exec_alerts(svc, &db::home_dir())?,
        Cmd::CheckExec { key } => dispatch::exec_checks(svc, &db::home_dir(), &key)?,
        Cmd::MergeExec { key } => dispatch::exec_merges(svc, &db::home_dir(), &key)?,
        Cmd::RequestExec { key } => dispatch::exec_requests(svc, &db::home_dir(), &key)?,
        Cmd::AcpExec { id } => dispatch::exec_talk(svc, &db::home_dir(), id)?,
        Cmd::ScheduleExec { id } => dispatch::exec_schedule(svc, &db::home_dir(), id)?,
        Cmd::SessionEnd { id } => kartaro_core::session::end(svc, id)?,
        Cmd::SessionSetup { id } => kartaro_core::dispatch::exec_session_setup(svc, &kartaro_core::db::home_dir(), id)?,
        Cmd::Project { command } => project(command, svc)?,
        // `-p all` lists the project with the key `all` when it exists; else all active projects.
        Cmd::List { query, project, all } => {
            let pid = match project.as_deref() {
                None if all => None,
                Some("all") => match svc.project("all") {
                    Ok(project) => Some(project.id),
                    Err(kartaro_core::Error::NotFound(_)) => None,
                    Err(error) => return Err(error.into()),
                },
                key => Some(current_project(svc, key)?.id),
            };
            let query = query.as_deref().filter(|q| !q.trim().is_empty()).unwrap_or("is:open");
            for t in svc.list_tasks(pid, query, None)? {
                out!("{}", kartaro_mcp::task_line(&t));
            }
        }
        Cmd::Costs { project, days } => {
            let tz = schedule::local_zone();
            let since = days.map(|days| usage::since_days(days, kartaro_core::now(), &tz));
            let key = current_project(svc, project.as_deref())?.key;
            print_costs(&svc.project_costs(&key, since, &tz)?)?;
            let quality = svc.project_quality(&key, since, None)?;
            if !quality.is_empty() {
                out!("\nquality");
            }
            for q in quality {
                let cost: String =
                    [q.card_cost(), q.hour_cost()].into_iter().flatten().map(|c| format!(" · {c}")).collect();
                out!("  {}  {}{cost}", q.label(), q.text());
            }
        }
        Cmd::Issues { command } => forge::issues(command, svc)?,
        Cmd::Move { id, status, comment } => {
            let up = TaskUpdate { status: Some(Status::parse(&status)?), comment, ..Default::default() };
            let t = svc.update_task(&Actor::Human, &id, up)?;
            out!("{}", kartaro_mcp::task_line(&t));
        }
        Cmd::Code { id, commits, branch, base } => {
            let (spec, notice) = match branch {
                Some(branch) => svc.branch_code(&id, branch, base)?,
                None => (CodeSpec::Commits(commits), None),
            };
            let dir = std::env::current_dir()?;
            let mut snap = repo::snapshot(&dir, &spec)?;
            snap.since = svc.last_round_range(&id)?.and_then(|last| repo::since(&dir, &last, &snap));
            let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..Default::default() };
            let t = svc.update_task(&Actor::Human, &id, up)?;
            out!("{}", kartaro_mcp::task_line(&t));
            if let Some(notice) = notice {
                out!("{notice}");
            }
        }
        Cmd::Comment { id, text } => {
            let body = if text == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).context("cannot read the comment from stdin")?;
                s
            } else {
                text
            };
            let up = TaskUpdate { comment: Some(body), ..Default::default() };
            let t = svc.update_task(&Actor::Human, &id, up)?;
            out!("{}", kartaro_mcp::task_line(&t));
        }
        Cmd::Log { id, text } => {
            let body = if text == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s).context("cannot read the log text from stdin")?;
                s
            } else {
                text
            };
            svc.add_log(&Actor::Human, &id, &body)?;
            out!("logged {id}");
        }
        Cmd::Show { id } => show(svc, &id)?,
        Cmd::Answer { id, answers } if id.starts_with("plan:") => {
            let plan: i64 = id["plan:".len()..].parse().context("give the plan as plan:<number>")?;
            let open = svc.open_plan_question(plan)?;
            let questions = open.map(|q| q.questions).unwrap_or_default();
            svc.answer_plan(plan, &parse_answers(&questions, &answers))?;
            out!("answered {id}");
        }
        Cmd::Answer { id, answers } => {
            let answers = parse_answers(&pending_questions(svc, &id)?, &answers);
            let task = svc.answer(&id, &answers)?;
            out!("{}", kartaro_mcp::task_line(&task));
        }
        Cmd::Done { id } => run(Cmd::Move { id, status: "done".into(), comment: None }, svc)?,
        Cmd::Watch { project, json, task, kind } => watch(svc, project.as_deref(), json, task, kind.as_deref())?,
        Cmd::Open { id } => open_task(&id)?,
        Cmd::Connect => connect()?,
        Cmd::Export { md, json } => export(svc, md && !json)?,
        Cmd::Dev { command: DevCmd::Seed { count } } => seed(svc, count)?,
    }
    Ok(())
}

/// The questions that wait for the answer of the human. Empty when the card does not wait.
fn pending_questions(svc: &Service, id: &str) -> Result<Vec<Question>> {
    let detail = svc.task_detail(id)?;
    if detail.task.status != Status::AwaitingHuman {
        return Ok(Vec::new());
    }
    let question = detail.comment_list.iter().rev().find(|c| c.kind == CommentKind::Question);
    Ok(question.map(|c| c.questions.clone()).unwrap_or_default())
}

fn show(svc: &Service, id: &str) -> Result<()> {
    let task = svc.task(id)?;
    out!("{}", kartaro_mcp::task_line(&task));
    if !task.description.is_empty() {
        out!("\n{}", task.description);
    }
    let questions = pending_questions(svc, id)?;
    for (n, q) in questions.iter().enumerate() {
        let many = if q.multi_select { " (you can select more than one)" } else { "" };
        out!("\nQuestion {}{many}: {}", n + 1, q.question);
        for option in &q.options {
            out!("  - {}  {}", option.label, option.description);
        }
    }
    if !questions.is_empty() {
        out!("\nAnswer with: kartaro answer {} <answer>...", task.reference);
    }
    Ok(())
}

/// One argument for each question. An argument that is not an option label is the own text of the human.
/// `Service::answer` checks the number of answers.
fn parse_answers(questions: &[Question], args: &[String]) -> Vec<Answer> {
    let parse = |(n, text): (usize, &String)| {
        let question = questions.get(n);
        let known = |part: &str| question.is_some_and(|q| q.options.iter().any(|o| o.label == part));
        let parts: Vec<&str> = match question {
            Some(q) if q.multi_select => text.split(',').map(str::trim).collect(),
            _ => vec![text.trim()],
        };
        let (selected, other): (Vec<&str>, Vec<&str>) = parts.into_iter().partition(|part| known(part));
        Answer {
            selected: selected.into_iter().map(String::from).collect(),
            other: (!other.is_empty()).then(|| other.join(", ")),
        }
    };
    args.iter().enumerate().map(parse).collect()
}

/// Sends `open <id>` to the GUI socket. Starts the GUI and waits up to 5 s when it is closed.
fn open_task(id: &str) -> Result<()> {
    let path = db::gui_socket_path();
    let line = format!("open {id}");
    let mut reply = request(&path, &line);
    if reply == Reply::NoGui {
        // The GUI lives longer than this command, so it must not hold the output of a script.
        Command::new(kartaro_core::connect::kartaro_exe()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot start the kartaro gui")?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) && reply == Reply::NoGui {
            reply = request(&path, &line);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    match reply {
        // The reply of the GUI is `ok` or an error text.
        Reply::Line(reply) if reply == "ok" => Ok(()),
        Reply::Line(reply) if reply.is_empty() => bail!("the gui did not reply"),
        Reply::Line(error) => bail!("{error}"),
        Reply::NoGui => bail!("cannot reach the kartaro gui"),
        Reply::NoReply => bail!("the gui did not reply"),
    }
}

/// A preset with the agent CLIs of this computer.
fn autonomy_setup(mode: Autonomy, author: &AgentChoice) -> Result<AutonomySetup> {
    if mode == Autonomy::Off {
        return Ok(AutonomySetup::default());
    }
    let mut config = config::load(&db::home_dir())?;
    config.find_agents(kartaro_core::platform::login_shell_path());
    Ok(config.autonomy_setup(mode, author))
}

fn project(cmd: ProjectCmd, svc: &mut Service) -> Result<()> {
    match cmd {
        ProjectCmd::Add { key, name, no_link, autonomy } => {
            let setup = autonomy_setup(autonomy, &AgentChoice::default())?;
            let link = if no_link { None } else { Some((current_identity()?, std::env::current_dir()?)) };
            let link = link.as_ref().map(|(id, dir)| (id.as_str(), Some(dir.as_path())));
            let (p, id) = svc.create_project_with(&key, &name, link, &setup)?;
            out!("created project {}", p.key);
            if !no_link {
                out!("linked {id}");
            }
        }
        ProjectCmd::Autonomy { key, mode } => {
            let setup = autonomy_setup(mode, &svc.expand_choice(svc.workflow(&key)?.work.choice)?)?;
            svc.set_autonomy(&Actor::Human, &key, &setup)?;
            out!("ok");
        }
        ProjectCmd::Forge { key, kind, host, path, delivery, on_open, on_problem, branch, test } => {
            let change = |s: &mut ForgeSettings| {
                s.host = host.clone().unwrap_or(std::mem::take(&mut s.host));
                s.path = path.clone().unwrap_or(std::mem::take(&mut s.path));
                // A new host can be of another kind.
                let known = host.as_deref().and_then(ForgeKind::of_host);
                s.kind = kind.or(known).or(s.kind).or_else(|| ForgeKind::of_host(&s.host));
                s.branch_template = branch.clone().unwrap_or(std::mem::take(&mut s.branch_template));
                match delivery.as_deref() {
                    Some("request") => s.delivery = Delivery::Request,
                    Some(_) => s.delivery = Delivery::Local,
                    None => {}
                }
                match on_open.as_deref() {
                    Some("done") => s.on_open = OnOpen::Done,
                    Some(_) => s.on_open = OnOpen::Review,
                    None => {}
                }
                match on_problem.as_deref() {
                    Some("agent") => s.on_problem = OnProblem::Agent,
                    Some(_) => s.on_problem = OnProblem::Ask,
                    None => {}
                }
            };
            forge::settings(svc, &key, change, test)?
        }
        ProjectCmd::Link { key, remote } => {
            // The current folder is the repo folder only when the link uses its identity (A-21).
            let (remote, path) = match remote {
                Some(r) => (r, None),
                None => (current_identity()?, Some(std::env::current_dir()?)),
            };
            out!("linked {}", svc.link_repo(&key, &remote, path.as_deref())?);
        }
        ProjectCmd::List => {
            for p in svc.list_projects()? {
                let finish = if p.agents_can_finish { "  agents-can-finish" } else { "" };
                let mode = match svc.autonomy(&p.key)? {
                    Some(Autonomy::Off) => String::new(),
                    mode => format!("  autonomy:{}", mode.map_or("custom", Autonomy::as_str)),
                };
                let check = if p.checks.is_empty() {
                    String::new()
                } else {
                    let list: Vec<String> =
                        p.checks.iter().map(|c| format!("\"{}\" ({} s)", c.command, c.timeout_s)).collect();
                    format!("  check:{}", list.join(" "))
                };
                let check_mode = if p.check_mode == CheckMode::Parallel { "  check-mode:parallel" } else { "" };
                let on_failure = if p.check_on_failure == CheckOnFailure::RunAll { "  on-failure:run-all" } else { "" };
                let setup = if p.setup_command.is_empty() {
                    String::new()
                } else {
                    format!("  setup:\"{}\" ({} s)", p.setup_command, p.setup_timeout_s)
                };
                out!(
                    "{}  \"{}\"  open:{}{mode}{finish}{check}{check_mode}{on_failure}{setup}  {}",
                    p.key,
                    p.name,
                    p.open_tasks,
                    p.repos.join(" ")
                );
            }
        }
        ProjectCmd::AgentsCanFinish { key, value } => {
            svc.set_agents_can_finish(&key, matches!(value, OnOff::On))?;
            out!("ok");
        }
        ProjectCmd::Check { key, command, timeout, mode, on_failure } => {
            let commands: Vec<CheckItem> =
                command.into_iter().map(|command| CheckItem { command, timeout_s: timeout }).collect();
            let p = svc.project(&key)?;
            let mode = mode.unwrap_or(p.check_mode);
            let on_failure = on_failure.unwrap_or(p.check_on_failure);
            svc.set_check(&Actor::Human, &key, &commands, mode, on_failure)?;
            out!("ok");
        }
        ProjectCmd::Setup { key, command, timeout } => {
            svc.set_setup(&Actor::Human, &key, &command, timeout)?;
            out!("ok");
        }
        ProjectCmd::Sandbox { key, value, write, no_write, hide, unhide, block, unblock } => {
            let on = value.map(|v| matches!(v, OnOff::On));
            let change = SandboxChange { on, write, no_write, hide, unhide, block, unblock };
            let changed = on.is_some()
                || [&change.write, &change.no_write, &change.hide, &change.unhide, &change.block, &change.unblock]
                    .iter()
                    .any(|l| !l.is_empty());
            let sandbox =
                if changed { svc.set_sandbox(&Actor::Human, &key, &change)? } else { svc.project(&key)?.sandbox };
            let list = |paths: &[String]| if paths.is_empty() { "-".into() } else { paths.join("  ") };
            out!("sandbox: {}", if sandbox.on { "on" } else { "off" });
            out!("write: {}", list(&sandbox.writable));
            out!("hide: {}", list(&sandbox.hidden));
            out!("block: {}", list(&sandbox.blocked));
            let secrets = SECRETS.iter().map(|s| format!("~/{s}"));
            let (allowed, hidden): (Vec<_>, Vec<_>) = secrets.partition(|s| sandbox.allowed.contains(s));
            out!("hidden secrets: {}", list(&hidden));
            out!("allowed secrets: {}", list(&allowed));
            out!("A change applies to the next start of an agent. An agent that runs does not change.");
            let default = config::load(&db::home_dir())?.default_agent();
            let open_bus = if sandbox.on { svc.keyring_agents(&key, &default)? } else { Vec::new() };
            if !open_bus.is_empty() {
                out!(
                    "Warning: this project uses {}. To log in, it gets the session D-Bus, so in the sandbox it can \
                     still run commands outside, for example with systemd.",
                    open_bus.join(", ")
                );
            }
        }
        ProjectCmd::Rename { key, name } => {
            svc.rename_project(&key, &name)?;
            out!("ok");
        }
        ProjectCmd::Unlink { key, remote } => {
            let remote = match remote {
                Some(r) => r,
                None => current_identity()?,
            };
            out!("unlinked {}", svc.unlink_repo(&key, &remote)?);
        }
        ProjectCmd::Archive { key, value, force } => {
            let on = matches!(value, OnOff::On);
            let pending = if on && !force { svc.archive_pending(&key)? } else { Vec::new() };
            if !pending.is_empty() {
                anyhow::bail!("{key} has open work:\n{}\nUse --force to archive it.", pending.join("\n"));
            }
            svc.archive_project(&key, on)?;
            out!("ok");
        }
        ProjectCmd::Delete { key, force } => {
            svc.delete_project(&Actor::Human, &key, force)?;
            out!("ok");
        }
    }
    Ok(())
}

fn export(svc: &Service, md: bool) -> Result<()> {
    let mut projects = svc.list_projects()?;
    projects.extend(svc.list_archived_projects()?);
    if !md {
        let mut out = Vec::new();
        for p in &projects {
            out.push(serde_json::json!({ "project": p, "tasks": svc.list_tasks(Some(p.id), "", None)? }));
        }
        out!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    for p in &projects {
        out!("# {} ({})\n", p.name, p.key);
        let tasks = svc.list_tasks(Some(p.id), "", None)?;
        for s in Status::ALL {
            let col: Vec<_> = tasks.iter().filter(|t| t.status == s).collect();
            if col.is_empty() {
                continue;
            }
            out!("## {}\n", s.label());
            for t in col {
                let done = if s.is_finished() { "x" } else { " " };
                let tags = if t.tags.is_empty() { String::new() } else { format!(" `{}`", t.tags.join("` `")) };
                out!("- [{done}] **{}** {}{tags}", t.reference, t.title.replace(['\r', '\n'], " "));
            }
            out!();
        }
    }
    Ok(())
}

/// Registers the MCP server in each agent CLI on the PATH of the login shell.
fn connect() -> Result<()> {
    let exe = kartaro_core::connect::kartaro_exe()?;
    let exe = exe.to_str().context("the binary path is not UTF-8")?;
    // A CLI that a GUI started does not have the PATH of the login shell.
    let (lines, failed) = connect_on(exe, kartaro_core::platform::login_shell_path())?;
    for line in lines {
        out!("{line}");
    }
    if failed > 0 {
        bail!("{failed} agent CLI registration(s) failed");
    }
    Ok(())
}

/// Registers the server `exe` in each agent CLI on `path`. Returns one line for each CLI and
/// the number of failures. No CLI on `path` is an error.
fn connect_on(exe: &str, path: &str) -> Result<(Vec<String>, usize)> {
    let mut lines = Vec::new();
    let mut failed = 0;
    for target in kartaro_core::connect::targets(exe) {
        let Some(bin) = kartaro_core::connect::find_on_path(target.bin, path) else { continue };
        match kartaro_core::connect::register(&target, &bin, exe, path) {
            Ok(()) => lines.push(format!("{}: registered", target.bin)),
            Err(e) => {
                failed += 1;
                lines.push(format!("{}: failed ({e}). Command: {}", target.bin, target.command));
            }
        }
    }
    if lines.is_empty() {
        bail!(
            "no agent CLI found (claude, codex, agy, gemini, pi, opencode, cursor-agent, commandcode, copilot, junie, grok). Register `{exe} mcp` as a stdio MCP server by hand"
        );
    }
    Ok((lines, failed))
}

fn print_costs(costs: &ProjectCosts) -> Result<()> {
    let text = |spent: &Spent| spent.text().unwrap_or_default();
    if costs.total.sessions == 0 {
        out!("no agent ran");
        return Ok(());
    }
    out!("total  {}", text(&costs.total));
    let kinds = costs.kinds.iter().map(|(kind, spent)| (kind.label().to_string(), spent)).collect();
    let agents = costs.agents.iter().map(|a| (a.agent.clone(), &a.spent)).collect();
    let plans = costs.plans.iter().map(|p| (p.goal.lines().next().unwrap_or_default().to_string(), &p.spent)).collect();
    let cards = costs.cards.iter().map(|c| (format!("{}  {}", c.reference, c.title), &c.spent)).collect();
    let sections: [(&str, Vec<(String, &Spent)>); 4] =
        [("source", kinds), ("agents", agents), ("plans", plans), ("top cards", cards)];
    for (name, rows) in sections.into_iter().filter(|(_, rows)| !rows.is_empty()) {
        out!("\n{name}");
        for (label, spent) in rows {
            out!("  {label}  {}", text(spent));
        }
    }
    Ok(())
}

fn seed(svc: &mut Service, count: usize) -> Result<()> {
    if svc.project("seed").is_err() {
        svc.create_project("seed", "Seed (performance test)")?;
    }
    let statuses = [Status::Backlog, Status::Todo, Status::Review, Status::Done, Status::Archived];
    let started = Instant::now();
    for i in 0..count {
        let new = NewTask {
            title: format!("Seed task {i}: improve the thing number {}", i * 7 % 1000),
            tags: vec![["api", "ui", "db", "docs"][i % 4].to_string()],
            priority: Some((i % 4) as u8),
            status: Some(statuses[i % statuses.len()]),
            ..Default::default()
        };
        svc.create_task(&Actor::Human, "seed", new)?;
    }
    seed_team(svc)?;
    out!("created {count} tasks in {:?}", started.elapsed());
    Ok(())
}

/// The team of the test data. Only the project `seed` has one.
fn seed_team(svc: &mut Service) -> Result<()> {
    if !svc.team("seed")?.is_empty() {
        return Ok(());
    }
    let members = [
        ("Ana", "Changes in the database", "claude", "opus", "high"),
        ("Bruno", "Screens and small fixes of the UI", "claude", "sonnet", ""),
        ("Carla", "Reviews and tests", "codex", "", ""),
    ];
    let mut ids = Vec::new();
    for (name, use_for, agent, model, effort) in members {
        let choice = AgentChoice { model: model.into(), effort: effort.into(), ..AgentChoice::of(agent) };
        let draft = MemberDraft { name: name.into(), use_for: use_for.into(), choice, ..Default::default() };
        ids.push(svc.create_member(&Actor::Human, "seed", draft)?);
    }
    // Notes of the member and of the human, with a change and a deletion for the history.
    let ana = Actor::agent("Ana")?;
    let note = svc.add_member_note(&ana, ids[0], "Run the migration on a copy of the database first.")?;
    svc.add_member_note(&Actor::Human, ids[0], "Ask before you delete a column.")?;
    let old = svc.add_member_note(&ana, ids[0], "The tests of the database are slow.")?;
    svc.update_member_note(&ana, ids[0], note, "Run each migration on a copy of the database first.")?;
    svc.delete_member_note(&Actor::Human, ids[0], old)?;
    // One card with the first member, so the dialog "Archive" shows a use.
    let card = svc.list_tasks(Some(svc.project("seed")?.id), "status:todo", Some(1))?.into_iter().next();
    if let Some(card) = card {
        let choice = AgentChoice { member: Some(ids[0]), ..Default::default() };
        let update = TaskUpdate { agent: Some(Some(choice)), ..Default::default() };
        svc.update_task(&Actor::Human, &card.reference, update)?;
    }
    Ok(())
}

fn parse_theme(s: &str) -> Result<ThemeChoice, String> {
    ThemeChoice::parse(s).ok_or_else(|| format!("unknown theme {s:?}; use light, dark or system"))
}

#[cfg(test)]
mod tests {
    use super::watch::{WatchSpec, event_line, event_lines};
    use super::*;
    use std::io::BufRead;
    use std::sync::Mutex;

    /// The tests change `KARTARO_HOME`, so only one test runs at a time.
    static HOME: Mutex<()> = Mutex::new(());

    /// A GUI that listens on the socket of a new `KARTARO_HOME`. It reads one line and sends
    /// `reply`, or closes the connection without a line when `reply` is `None`.
    fn fake_gui(name: &str, reply: Option<&str>) -> (std::path::PathBuf, std::thread::JoinHandle<String>) {
        let dir = std::env::temp_dir().join(format!("kartaro-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let listener = kartaro_core::platform::ipc::bind(&dir.join("gui.sock")).unwrap();
        // SAFETY: the caller holds `HOME`, so no other test runs. The variable is set before the
        // thread starts.
        unsafe { std::env::set_var("KARTARO_HOME", &dir) };
        let reply = reply.map(str::to_string);
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            std::io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            if let Some(reply) = reply {
                use std::io::Write;
                let mut stream = stream;
                writeln!(stream, "{reply}").unwrap();
            }
            line
        });
        (dir, handle)
    }

    #[test]
    fn open_sends_one_line_to_the_socket() {
        let _lock = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, handle) = fake_gui("open", Some("ok"));
        open_task("api#1").unwrap();
        assert_eq!(handle.join().unwrap(), "open api#1\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_without_a_reply_is_an_error() {
        let _lock = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, handle) = fake_gui("no-reply", None);
        let error = open_task("api#1").unwrap_err().to_string();
        handle.join().unwrap();
        assert_eq!(error, "the gui did not reply");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_gives_the_error_text_of_the_gui() {
        let _lock = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, handle) = fake_gui("error", Some("task api#9 not found"));
        assert_eq!(open_task("api#9").unwrap_err().to_string(), "task api#9 not found");
        handle.join().unwrap();
        let (_, handle) = fake_gui("error", Some(""));
        assert_eq!(open_task("api#9").unwrap_err().to_string(), "the gui did not reply");
        handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new database in a temporary folder.
    fn temp_service(name: &str) -> (std::path::PathBuf, Service) {
        let dir = std::env::temp_dir().join(format!("kartaro-cli-unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let svc = Service::open(&dir.join("kartaro.db")).unwrap();
        (dir, svc)
    }

    #[test]
    fn event_lines_filter_and_format_the_events() {
        let (dir, mut svc) = temp_service("events");
        let api = svc.create_project("api", "API").unwrap();
        svc.create_project("web", "Web").unwrap();
        let mut cursor = svc.last_seq().unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();
        svc.create_task(&Actor::Human, "web", NewTask { title: "Fix page".into(), ..Default::default() }).unwrap();

        let all = WatchSpec { project_id: None, kind: None, json: false, with_task: true };
        let lines = event_lines(&svc, &mut cursor, &all).unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].ends_with("task.created api#1 api#1 [todo] Fix login"), "{}", lines[0]);
        assert_eq!(cursor, svc.last_seq().unwrap());
        // No new event: no line, the cursor stays.
        assert!(event_lines(&svc, &mut cursor, &all).unwrap().is_empty());

        // The project and kind filters, and the JSON format.
        let mut start = 0;
        let spec = WatchSpec { project_id: Some(api.id), kind: Some("task.created"), json: true, with_task: false };
        let lines = event_lines(&svc, &mut start, &spec).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        let value: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(value["task"], "api#1");
        assert_eq!(value["project"], "api");
        assert_eq!(value["kind"], "task.created");

        // A deleted task gives its number. An event of a project gives the project key.
        svc.delete_task(&Actor::Human, "web#1").unwrap();
        let deleted = svc
            .events_since(0)
            .unwrap()
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "task.created" && e.project_id != Some(api.id))
            .unwrap();
        let id = deleted.task_id.unwrap();
        assert!(event_line(&svc, &deleted, false, true).unwrap().ends_with(&format!("task.created {id}")));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&event_line(&svc, &deleted, true, false).unwrap()).unwrap()["task"],
            id
        );
        let mut by_id = Event {
            seq: 1,
            kind: "project.changed".into(),
            project_id: Some(api.id),
            task_id: None,
            created_at: 0,
            human_move: false,
            project_key: None,
        };
        assert_eq!(event_line(&svc, &by_id, false, false).unwrap(), "1970-01-01T00:00:00Z project.changed api");
        by_id.project_id = None;
        assert_eq!(event_line(&svc, &by_id, false, false).unwrap(), "1970-01-01T00:00:00Z project.changed");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&event_line(&svc, &by_id, true, false).unwrap()).unwrap()["task"],
            serde_json::Value::Null
        );
        by_id.project_key = Some("old".into());
        assert_eq!(event_line(&svc, &by_id, false, false).unwrap(), "1970-01-01T00:00:00Z project.changed old");

        // A cursor older than the oldest event gives no line and moves to the end.
        let mut old = -10;
        assert!(event_lines(&svc, &mut old, &all).unwrap().is_empty());
        assert_eq!(old, svc.last_seq().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seed_adds_tasks_to_the_seed_project() {
        let (dir, mut svc) = temp_service("seed");
        seed(&mut svc, 6).unwrap();
        seed(&mut svc, 1).unwrap();
        let p = svc.project("seed").unwrap();
        assert_eq!(svc.count_tasks(Some(p.id), "").unwrap(), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn connect_registers_the_clis_on_the_path() {
        let dir = std::env::temp_dir().join(format!("kartaro-cli-connect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            connect_on("/bin/kartaro", &dir.display().to_string())
                .unwrap_err()
                .to_string()
                .contains("no agent CLI found")
        );
        for (bin, body) in [("claude", "exit 0"), ("codex", "echo 'already there' >&2; exit 1")] {
            if cfg!(windows) {
                let body = body.replace("echo 'already there' >&2; exit", "echo already there>&2\r\n@exit /b");
                std::fs::write(dir.join(format!("{bin}.cmd")), format!("@{body}\r\n")).unwrap();
                continue;
            }
            let file = dir.join(bin);
            // A shell writes the script, so no process of another test keeps it open (`Text file busy`).
            let write = "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"";
            let status = std::process::Command::new("/bin/sh").args(["-c", write, "sh"]).arg(&file).arg(body).status();
            assert!(status.unwrap().success());
        }
        let (lines, failed) = connect_on("/bin/kartaro", &dir.display().to_string()).unwrap();
        assert_eq!(failed, 1);
        assert_eq!(lines[0], "claude: registered");
        assert!(lines[1].starts_with("codex: failed (already there). Command: codex mcp add"), "{}", lines[1]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_theme_is_an_error() {
        assert!(parse_theme("dark").is_ok());
        assert!(parse_theme("pink").unwrap_err().contains("light, dark or system"));
    }
}
