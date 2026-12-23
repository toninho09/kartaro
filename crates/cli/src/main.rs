//! `kartaro`: the board GUI, the MCP server and a small CLI in one binary.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use kartaro_core::config::ThemeChoice;
use kartaro_core::gui_client::{Reply, request};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{
    Actor, CodeChange, CodeSpec, Event, NewTask, Project, ProjectCosts, Service, Spent, Status, TaskUpdate, backup,
    civil_time, config, connect, db, dispatch, doctor, parse_priority, repo, schedule, usage,
};

#[derive(Parser)]
#[command(name = "kartaro", version, about = "Kanban board for humans and AI agents. No command opens the board.")]
struct Cli {
    /// Print the time to the first frame of the board.
    #[arg(long)]
    timing: bool,
    /// Save a PNG of the board window to this path, then quit.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "PATH")]
    screenshot: Option<std::path::PathBuf>,
    /// With --screenshot: open a dialog or a view first: a task (for example api#3), `new-card`, `settings`, `new-project`, `help`, `quick-add`, `my-tasks`, `waiting`, `costs`, `palette`, `terminal` (a new terminal), or `<task>@<path>` to show the image `path` of the code round large.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "ID")]
    open: Option<String>,
    /// With --screenshot: select these tasks first, for example api#1,api#2.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_delimiter = ',', value_name = "IDS")]
    select: Vec<String>,
    /// With --screenshot: group the board by `priority`, `owner` or `tag` (G-29).
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "GROUP")]
    group: Option<String>,
    /// With --screenshot: put this text in the filter box first.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "TEXT")]
    filter: Option<String>,
    /// With --screenshot: open the activity panel first.
    #[cfg(feature = "screenshot")]
    #[arg(long)]
    activity: bool,
    /// Show the board of this project key.
    #[arg(long, value_name = "KEY")]
    project: Option<String>,
    /// Use this theme for this run only: light, dark or system. The saved choice does not change.
    #[arg(long, value_name = "THEME", value_parser = parse_theme)]
    theme: Option<ThemeChoice>,
    /// Scroll the first column for 3 s after the first frame, then print the frame intervals (performance tests).
    #[arg(long, hide = true)]
    bench_scroll: bool,
    /// Print the time of each change of the database and of the reload that follows (performance tests).
    #[arg(long, hide = true)]
    bench_poll: bool,
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check the data, git, the agent CLIs and the projects. It changes nothing.
    Doctor,
    /// Run the MCP server on stdio (agents start this).
    Mcp,
    /// Add a task.
    Add {
        title: String,
        /// Project key. Default: the project of the current repo.
        #[arg(short, long)]
        project: Option<String>,
        /// Comma-separated tags.
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// P0 (highest) to P3.
        #[arg(long)]
        priority: Option<String>,
        /// backlog, todo (default), review, done, archived.
        #[arg(long)]
        status: Option<String>,
        /// Comma-separated task IDs this task waits on.
        #[arg(long, value_delimiter = ',')]
        waits_on: Vec<String>,
        /// Only a human can take this task.
        #[arg(long)]
        human: bool,
        /// The parent task, for example api#3. The new task is a subtask of it.
        #[arg(long)]
        parent: Option<String>,
        /// Description (markdown).
        #[arg(short, long, default_value = "")]
        description: String,
    },
    /// Manage projects.
    Project {
        #[command(subcommand)]
        command: ProjectCmd,
    },
    /// List tasks, one line each.
    List {
        /// Search query. Default: is:open.
        query: Option<String>,
        /// Project key. Default: the project of the current repo.
        #[arg(short, long, conflicts_with = "all")]
        project: Option<String>,
        /// List tasks from all active projects.
        #[arg(long)]
        all: bool,
    },
    /// Print the time, the tokens and the cost of the agents of a project.
    Costs {
        /// Project key. Default: the project of the current repo.
        #[arg(short, long)]
        project: Option<String>,
        /// Only the last N days, with today. Default: all the time.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..=36500))]
        days: Option<i64>,
    },
    /// Move a task to another status.
    Move {
        /// Task ID, for example api#12.
        id: String,
        /// backlog, todo, doing, awaiting_human, review, done, archived.
        status: String,
        /// Comment added in the same change.
        #[arg(short, long)]
        comment: Option<String>,
    },
    /// Send the code of a task for the review, from the repository in the current folder.
    Code {
        /// Task ID, for example api#12.
        id: String,
        /// Only these commits (SHAs), also on a branch with other work.
        #[arg(long, num_args = 1.., conflicts_with = "branch", required_unless_present = "branch")]
        commits: Vec<String>,
        /// A branch whose commits after --base are the work of the task.
        #[arg(long, requires = "base")]
        branch: Option<String>,
        /// The base of --branch, for example main.
        #[arg(long, requires = "branch")]
        base: Option<String>,
    },
    /// Add a comment to a task.
    Comment {
        /// Task ID, for example api#12.
        id: String,
        /// Comment text. Use `-` to read the text from stdin.
        text: String,
    },
    /// Add a line to the work log of a task.
    Log {
        /// Task ID, for example api#12.
        id: String,
        /// Log text. Use `-` to read the text from stdin.
        text: String,
    },
    /// Move a task to done.
    Done {
        /// Task ID, for example api#12.
        id: String,
    },
    /// Print one event per line as the board changes.
    Watch {
        /// Project key. Default: all projects.
        #[arg(short, long)]
        project: Option<String>,
        /// Print one JSON object per line.
        #[arg(long)]
        json: bool,
        /// Add the task line after each task event.
        #[arg(long)]
        task: bool,
        /// Only print events of this kind, for example task.moved.
        #[arg(long)]
        kind: Option<String>,
    },
    /// Open the dialog of a task in the board GUI. Starts the GUI when it is not running.
    Open {
        /// Task ID, for example api#12.
        id: String,
    },
    /// Register the kartaro MCP server in the agent CLIs found on this machine.
    Connect,
    /// Print all tasks as JSON (default) or markdown.
    Export {
        #[arg(long, conflicts_with = "json")]
        md: bool,
        #[arg(long)]
        json: bool,
    },
    /// Put a backup in the database. Without a name, list the backups.
    Restore {
        /// The name of a backup, for example kartaro-2026-12-21.
        name: Option<String>,
    },
    /// Start the headless agents of the workflows and the schedules. Runs until Ctrl+C.
    Work {
        /// Project key. Default: all projects.
        #[arg(short, long)]
        project: Option<String>,
    },
    /// The process of one run of the workflow. Kartaro starts it.
    #[command(hide = true)]
    RunExec { id: i64 },
    /// The process of one agent of a schedule. Kartaro starts it.
    #[command(hide = true)]
    ScheduleExec { id: i64 },
    /// Saves the end of a conversation of "Run agent". The script of the run calls it.
    #[command(hide = true)]
    SessionEnd { id: i64 },
    /// Developer tools.
    #[command(hide = true)]
    Dev {
        #[command(subcommand)]
        command: DevCmd,
    },
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Create a project and link the current repo to it.
    Add {
        key: String,
        #[arg(long, default_value = "")]
        name: String,
        /// Do not link the current directory.
        #[arg(long)]
        no_link: bool,
    },
    /// Link the current repo (or a remote URL) to a project.
    Link { key: String, remote: Option<String> },
    /// List projects.
    List,
    /// Let agents move tasks to done/archived in a project (on/off).
    AgentsCanFinish { key: String, value: OnOff },
    /// Change the name of a project. The key does not change.
    Rename { key: String, name: String },
    /// Set the check that an agent move to review must pass. An empty command removes it.
    Check {
        key: String,
        /// The shell command, for example "make check". It runs in the folder of the agent.
        command: String,
        /// The time limit, in seconds.
        #[arg(long, default_value_t = 300)]
        timeout: i64,
    },
    /// Archive or unarchive a project (on/off). The tasks stay.
    Archive { key: String, value: OnOff },
    /// Delete a project. It needs no tasks, unless --force is given.
    Delete {
        key: String,
        /// Delete the tasks of the project too.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
enum DevCmd {
    /// Create a `seed` project with N tasks, for performance tests.
    Seed { count: usize },
}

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

fn main() -> Result<()> {
    let started = Instant::now();
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let home = db::home_dir();
    // The board shows an error of the config.
    let config = config::read(&home).unwrap_or_default();
    kartaro_core::platform::use_shell(config.windows.shell);
    // The doctor changes nothing, so it writes no log.
    if !matches!(cli.command, Some(Cmd::Doctor)) {
        let source = match cli.command {
            None => "gui",
            Some(Cmd::Mcp) => "mcp",
            Some(_) => "cli",
        };
        journal::init(&home, source, config.log_level);
        journal::log_panics();
        journal::info("start", "", matches.subcommand_name().unwrap_or("board"));
    }
    start(cli, started).inspect_err(|e| journal::error("exit", "", format!("{e:#}")))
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
            let svc = Service::open(&path)?;
            kartaro_gui::mark("db open");
            if opts.screenshot.is_none() {
                start_backups(path);
            }
            kartaro_gui::run(svc, opts)
        }
        Some(Cmd::Mcp) => {
            // The event table stays small also when only agents use the database (rule 7).
            let mut svc = Service::open(&path)?;
            svc.prune_events().or_log("events.prune");
            start_backups(path.clone());
            kartaro_mcp::serve_stdio(path)?
        }
        // The restore does not open the database first: the database can be damaged.
        Some(Cmd::Restore { name }) => restore(&path, name.as_deref())?,
        // The doctor changes nothing. An open of the service can change the schema.
        Some(Cmd::Doctor) => doctor()?,
        Some(cmd) => run(cmd, &mut Service::open(&path)?)?,
    }
    Ok(())
}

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

/// Starts the headless agents of the workflows until the process stops (P-32).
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
        match config::load(&home) {
            Ok(config) => {
                let step = dispatcher.tick(svc, &config);
                for e in step.errors {
                    eprintln!("kartaro: {e}");
                }
                for (run, _) in step.started {
                    out!("{} {} started ({})", run.reference, run.choice.agent, run.rule.as_str());
                }
            }
            Err(e) => {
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

fn run(cmd: Cmd, svc: &mut Service) -> Result<()> {
    match cmd {
        Cmd::Mcp | Cmd::Doctor | Cmd::Restore { .. } => unreachable!(),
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
            };
            let t = svc.create_task(&Actor::Human, &p.key, new)?;
            out!("{}", kartaro_mcp::task_line(&t));
        }
        Cmd::Work { project } => work(project, svc)?,
        Cmd::RunExec { id } => dispatch::exec(svc, &db::home_dir(), id)?,
        Cmd::ScheduleExec { id } => dispatch::exec_schedule(svc, &db::home_dir(), id)?,
        Cmd::SessionEnd { id } => kartaro_core::session::end(svc, id)?,
        Cmd::Project { command } => project(command, svc)?,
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
            let costs = svc.project_costs(&current_project(svc, project.as_deref())?.key, since, &tz)?;
            print_costs(&costs)?;
        }
        Cmd::Move { id, status, comment } => {
            let up = TaskUpdate { status: Some(Status::parse(&status)?), comment, ..Default::default() };
            let t = svc.update_task(&Actor::Human, &id, up)?;
            out!("{}", kartaro_mcp::task_line(&t));
        }
        Cmd::Code { id, commits, branch, base } => {
            let spec = match (branch, base) {
                (Some(branch), Some(base)) => CodeSpec::Branch { branch, base },
                _ => CodeSpec::Commits(commits),
            };
            let dir = std::env::current_dir()?;
            let mut snap = repo::snapshot(&dir, &spec)?;
            snap.since = svc.last_round_range(&id)?.and_then(|last| repo::since(&dir, &last, &snap));
            let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..Default::default() };
            let t = svc.update_task(&Actor::Human, &id, up)?;
            out!("{}", kartaro_mcp::task_line(&t));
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
        Cmd::Done { id } => run(Cmd::Move { id, status: "done".into(), comment: None }, svc)?,
        Cmd::Watch { project, json, task, kind } => watch(svc, project.as_deref(), json, task, kind.as_deref())?,
        Cmd::Open { id } => open_task(&id)?,
        Cmd::Connect => connect()?,
        Cmd::Export { md, json } => export(svc, md && !json)?,
        Cmd::Dev { command: DevCmd::Seed { count } } => seed(svc, count)?,
    }
    Ok(())
}

/// Sends `open <id>` to the GUI socket. Starts the GUI and waits up to 5 s when it is closed.
fn open_task(id: &str) -> Result<()> {
    let path = db::gui_socket_path();
    let line = format!("open {id}");
    let mut reply = request(&path, &line);
    if reply == Reply::NoGui {
        Command::new(kartaro_core::connect::kartaro_exe()?).spawn().context("cannot start the kartaro gui")?;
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

fn project(cmd: ProjectCmd, svc: &mut Service) -> Result<()> {
    match cmd {
        ProjectCmd::Add { key, name, no_link } => {
            if no_link {
                let p = svc.create_project(&key, &name)?;
                out!("created project {}", p.key);
            } else {
                let identity = current_identity()?;
                let (p, id) = svc.create_linked_project(&key, &name, &identity, Some(&std::env::current_dir()?))?;
                out!("created project {}", p.key);
                out!("linked {id}");
            }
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
                let check = if p.check_command.is_empty() {
                    String::new()
                } else {
                    format!("  check:\"{}\" ({} s)", p.check_command, p.check_timeout_s)
                };
                out!("{}  \"{}\"  open:{}{finish}{check}  {}", p.key, p.name, p.open_tasks, p.repos.join(" "));
            }
        }
        ProjectCmd::AgentsCanFinish { key, value } => {
            svc.set_agents_can_finish(&key, matches!(value, OnOff::On))?;
            out!("ok");
        }
        ProjectCmd::Check { key, command, timeout } => {
            svc.set_check(&Actor::Human, &key, &command, timeout)?;
            out!("ok");
        }
        ProjectCmd::Rename { key, name } => {
            svc.rename_project(&key, &name)?;
            out!("ok");
        }
        ProjectCmd::Archive { key, value } => {
            svc.archive_project(&key, matches!(value, OnOff::On))?;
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
                out!("- [{done}] **{}** {}{tags}", t.reference, t.title);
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
            "no agent CLI found (claude, codex, agy, gemini, pi, opencode, cursor-agent). Register `{exe} mcp` as a stdio MCP server by hand"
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
    out!("created {count} tasks in {:?}", started.elapsed());
    Ok(())
}

fn parse_theme(s: &str) -> Result<ThemeChoice, String> {
    ThemeChoice::parse(s).ok_or_else(|| format!("unknown theme {s:?}; use light, dark or system"))
}

/// The filters and the format of `kartaro watch`.
struct WatchSpec<'a> {
    project_id: Option<i64>,
    kind: Option<&'a str>,
    json: bool,
    with_task: bool,
}

/// Prints one event per line until the process stops (Ctrl-C).
fn watch(svc: &mut Service, project: Option<&str>, json: bool, with_task: bool, kind: Option<&str>) -> Result<()> {
    let project_id = project.map(|key| svc.project(key).map(|p| p.id)).transpose()?;
    let spec = WatchSpec { project_id, kind, json, with_task };
    let mut watch = svc.watch();
    let mut version = svc.data_version()?;
    let mut cursor = svc.last_seq()?;
    loop {
        version = svc.wait_change(&mut watch, version, None)?;
        for line in event_lines(svc, &mut cursor, &spec)? {
            out!("{line}");
        }
    }
}

/// The lines of the events after `cursor` that match `spec`. Moves `cursor` to the last event.
fn event_lines(svc: &Service, cursor: &mut i64, spec: &WatchSpec) -> Result<Vec<String>> {
    let Some(events) = svc.events_since(*cursor)? else {
        eprintln!("the event cursor is too old; some events were lost");
        *cursor = svc.last_seq()?;
        return Ok(Vec::new());
    };
    let mut lines = Vec::new();
    for e in &events {
        if spec.project_id.is_some_and(|pid| e.project_id != Some(pid)) || spec.kind.is_some_and(|k| e.kind != k) {
            continue;
        }
        lines.push(event_line(svc, e, spec.json, spec.with_task)?);
    }
    if let Some(last) = events.last() {
        *cursor = last.seq;
    }
    Ok(lines)
}

/// One line of `kartaro watch`: text, or a JSON object.
fn event_line(svc: &Service, e: &Event, json: bool, with_task: bool) -> Result<String> {
    let task = match e.task_id {
        Some(id) => svc.task_by_id(id)?,
        None => None,
    };
    let project = match &task {
        Some(t) => Some(t.project.clone()),
        None => match e.project_key.clone() {
            Some(key) => Some(key),
            None => match e.project_id {
                Some(pid) => svc
                    .list_projects()?
                    .into_iter()
                    .chain(svc.list_archived_projects()?)
                    .find(|p| p.id == pid)
                    .map(|p| p.key),
                None => None,
            },
        },
    };
    if json {
        let task_value = match (&task, e.task_id) {
            (Some(t), _) => serde_json::Value::String(t.reference.clone()),
            (None, Some(id)) => serde_json::json!(id),
            (None, None) => serde_json::Value::Null,
        };
        let obj = serde_json::json!({
            "seq": e.seq,
            "kind": e.kind,
            "project": project,
            "task": task_value,
            "created_at": e.created_at,
        });
        return Ok(obj.to_string());
    }
    let mut line = format!("{} {}", iso_time(e.created_at), e.kind);
    let subject = match (&task, e.task_id) {
        (Some(t), _) => Some(t.reference.clone()),
        (None, Some(id)) => Some(id.to_string()),
        (None, None) => project,
    };
    if let Some(subject) = subject {
        line.push(' ');
        line.push_str(&subject);
    }
    if with_task && let Some(t) = &task {
        line.push(' ');
        line.push_str(&kartaro_mcp::task_line(t));
    }
    Ok(line)
}

/// Unix time to UTC ISO 8601, for example `2026-12-19T12:34:56Z`.
fn iso_time(ts: i64) -> String {
    let (y, m, d, hh, mm, ss) = civil_time(ts);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

#[cfg(test)]
mod tests {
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
