//! The arguments of the command line.
//! Doc: docs/cli/commands.md

use super::*;
use kartaro_core::ToolProfile;

#[derive(Parser)]
#[command(
    name = "kartaro",
    version,
    about = "Kanban board for humans and AI agents. No command opens the board.",
    args_conflicts_with_subcommands = true
)]
pub(super) struct Cli {
    /// Print the time to the first frame of the board.
    #[arg(long)]
    pub(super) timing: bool,
    /// Save a PNG of the board window to this path, then quit.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "PATH")]
    pub(super) screenshot: Option<std::path::PathBuf>,
    /// With --screenshot: open a dialog or a view first: a task (for example api#3), `new-card`, `settings`, `new-project`, `help`, `quick-add`, `my-tasks`, `waiting`, `costs`, `chats` (a new conversation), `chat` (the last conversation of the project), `palette`, `terminal` (a new terminal), `talk` (the first open ACP conversation), or `<task>@<path>` to show the image `path` of the code round large.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "ID")]
    // The screenshot targets `agents`, `plan-page` and `plan-progress` exist only for the docs.
    pub(super) open: Option<String>,
    /// With --screenshot: select these tasks first, for example api#1,api#2.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_delimiter = ',', value_name = "IDS")]
    pub(super) select: Vec<String>,
    /// With --screenshot: group the board by `priority`, `owner` or `tag`.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "GROUP")]
    pub(super) group: Option<String>,
    /// With --screenshot: put this text in the filter box first.
    #[cfg(feature = "screenshot")]
    #[arg(long, value_name = "TEXT")]
    pub(super) filter: Option<String>,
    /// With --screenshot: open the activity panel first.
    #[cfg(feature = "screenshot")]
    #[arg(long)]
    pub(super) activity: bool,
    /// Show the board of this project key.
    #[arg(long, value_name = "KEY")]
    pub(super) project: Option<String>,
    /// Use this theme for this run only: light, dark or system. The saved choice does not change.
    #[arg(long, value_name = "THEME", value_parser = parse_theme)]
    pub(super) theme: Option<ThemeChoice>,
    /// Scroll the first column for 3 s after the first frame, then print the frame intervals (performance tests).
    #[arg(long, hide = true)]
    pub(super) bench_scroll: bool,
    /// Print the time of each change of the database and of the reload that follows (performance tests).
    #[arg(long, hide = true)]
    pub(super) bench_poll: bool,
    #[command(subcommand)]
    pub(super) command: Option<Cmd>,
}

#[derive(Subcommand)]
pub(super) enum Cmd {
    /// Check the data, git, the agent CLIs and the projects. It changes nothing.
    Doctor,
    /// Run the MCP server on stdio (agents start this).
    Mcp {
        /// The set of board tools: all, work, review or plan. Default: `KARTARO_TOOLS`, else all.
        #[arg(long, value_name = "PROFILE", value_parser = tool_profile)]
        tools: Option<ToolProfile>,
        /// The ACP conversation of the agent. The server then has only its question tools.
        #[arg(long, hide = true)]
        talk: Option<i64>,
    },
    /// Serve the MCP of an agent in a sandbox, outside of it (`sandbox-exec` starts it).
    #[command(hide = true)]
    McpServe {
        /// The process of the sandbox. The server ends with it.
        #[arg(long)]
        sandbox: u32,
        #[arg(long)]
        talk: Option<i64>,
        #[arg(long)]
        project: Option<String>,
    },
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
    /// The issues of the git server of a project (GitHub or GitLab).
    Issues {
        #[command(subcommand)]
        command: IssuesCmd,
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
        /// A branch whose commits after its base are the work of the task.
        #[arg(long)]
        branch: Option<String>,
        /// The branch where the work of --branch started. Not necessary for the branch that Kartaro made for the task.
        #[arg(long, requires = "branch", conflicts_with = "commits")]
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
    /// Show a task, with the question that waits for your answer.
    Show {
        /// Task ID, for example api#12.
        id: String,
    },
    /// Answer the question of a task: one answer for each question. A text that is not an option is
    /// your own answer. For a question with many choices, give the options with commas.
    Answer {
        /// Task ID, for example api#12, or plan:3 for the question of a plan.
        id: String,
        #[arg(required = true)]
        answers: Vec<String>,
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
    /// The process of an ACP conversation with no run. Kartaro starts it.
    #[command(hide = true)]
    AcpExec { id: i64 },
    /// The process of one agent of a schedule. Kartaro starts it.
    #[command(hide = true)]
    ScheduleExec { id: i64 },
    /// The process that sends the alerts. Kartaro starts it.
    #[command(hide = true)]
    AlertExec,
    /// The process that checks the cards in review of a project. Kartaro starts it.
    #[command(hide = true)]
    CheckExec { key: String },
    /// The process of the merge queue of a project. Kartaro starts it.
    #[command(hide = true)]
    MergeExec { key: String },
    /// The process that looks at the pull requests of a project. Kartaro starts it.
    #[command(hide = true)]
    RequestExec { key: String },
    /// Saves the end of a conversation of "Run agent". The script of the run calls it.
    #[command(hide = true)]
    SessionEnd { id: i64 },
    /// Runs the setup of the worktree of a "Run agent". The script of the run calls it.
    #[command(hide = true)]
    SessionSetup { id: i64 },
    /// Runs a command in the sandbox of a policy file. It does not open the database.
    #[command(hide = true)]
    SandboxExec {
        policy: PathBuf,
        #[arg(last = true, required = true)]
        command: Vec<OsString>,
    },
    /// Developer tools.
    #[command(hide = true)]
    Dev {
        #[command(subcommand)]
        command: DevCmd,
    },
}

#[derive(Subcommand)]
pub(super) enum ProjectCmd {
    /// Create a project and link the current repo to it.
    Add {
        key: String,
        #[arg(long, default_value = "")]
        name: String,
        /// Do not link the current directory.
        #[arg(long)]
        no_link: bool,
        /// How much the agents do: off, assisted (you approve) or auto (the reviewer approves and
        /// Kartaro merges).
        #[arg(long, default_value = "off", value_parser = Autonomy::parse)]
        autonomy: Autonomy,
    },
    /// Change how much the agents do: off, assisted or auto.
    Autonomy {
        key: String,
        #[arg(value_parser = Autonomy::parse)]
        mode: Autonomy,
    },
    /// Link the current repo (or a remote URL) to a project.
    Link { key: String, remote: Option<String> },
    /// Remove the link of a repository from a project. Without a remote: the current repo.
    Unlink { key: String, remote: Option<String> },
    /// List projects.
    List,
    /// Let agents move tasks to done/archived in a project (on/off).
    AgentsCanFinish { key: String, value: OnOff },
    /// Change the name of a project. The key does not change.
    Rename { key: String, name: String },
    /// Set the ordered checks that an agent move to review must pass. An empty command removes the check.
    Check {
        key: String,
        /// The shell commands, for example "make fmt" "make test". They run in order in the folder of the agent.
        #[arg(required = true, num_args = 1..)]
        command: Vec<String>,
        /// The time limit of each command, in seconds.
        #[arg(long, default_value_t = 300)]
        timeout: i64,
        /// The order of the commands: sequential or parallel. With no option, the project keeps its mode.
        #[arg(long, value_name = "MODE", value_parser = CheckMode::parse)]
        mode: Option<CheckMode>,
        /// What to do after a failure: stop or run-all. With no option, the project keeps its value.
        #[arg(long, value_name = "OPTION", value_parser = CheckOnFailure::parse)]
        on_failure: Option<CheckOnFailure>,
    },
    /// Set the command that prepares each new worktree. An empty command removes it.
    Setup {
        key: String,
        /// The shell command, for example "npm ci". It runs in the worktree. $KARTARO_REPO is the
        /// folder of the repository.
        command: String,
        /// The time limit, in seconds.
        #[arg(long, default_value_t = 600)]
        timeout: i64,
    },
    /// Show or change the sandbox of the agents of a project. With no option, it only shows it.
    Sandbox {
        key: String,
        value: Option<OnOff>,
        /// An extra folder that the agents can write. You can repeat it.
        #[arg(long, value_name = "PATH")]
        write: Vec<String>,
        /// Remove a folder from the writable list.
        #[arg(long, value_name = "PATH")]
        no_write: Vec<String>,
        /// A path that the agents cannot read. You can repeat it.
        #[arg(long, value_name = "PATH")]
        hide: Vec<String>,
        /// Let the agents read a path, also a default secret.
        #[arg(long, value_name = "PATH")]
        unhide: Vec<String>,
        /// A program that the agents cannot run: a name in PATH or a path. You can repeat it.
        #[arg(long, value_name = "PROGRAM")]
        block: Vec<String>,
        /// Remove a program from the blocked list.
        #[arg(long, value_name = "PROGRAM")]
        unblock: Vec<String>,
    },
    /// Show or change the git server of a project (GitHub or GitLab). With no option, it only shows it.
    Forge {
        key: String,
        /// github or gitlab. Kartaro knows it for github.com and gitlab.com.
        #[arg(long, value_parser = parse_forge)]
        kind: Option<ForgeKind>,
        /// The host of the API, for example git.example.com or git.example.com:8443.
        #[arg(long)]
        host: Option<String>,
        /// The full path of the repository, for example group/subgroup/api.
        #[arg(long)]
        path: Option<String>,
        /// How the approved code merges: `local`, or `request` for a pull request or a merge request.
        #[arg(long, value_parser = ["local", "request"])]
        delivery: Option<String>,
        /// The column of a card after its request opens: review or done.
        #[arg(long, value_parser = ["review", "done"])]
        on_open: Option<String>,
        /// A failed CI or a request for changes: `ask` waits for you, `agent` sends the card to the agent.
        #[arg(long, value_parser = ["ask", "agent"])]
        on_problem: Option<String>,
        /// The name of the branch on the server, for example feature/{key}-{number}.
        #[arg(long)]
        branch: Option<String>,
        /// Connect to the server and check the login and the permission.
        #[arg(long)]
        test: bool,
    },
    /// Archive or unarchive a project (on/off). The tasks stay.
    Archive {
        key: String,
        value: OnOff,
        /// Archive a project with open questions, reviews or runs. The runs stop.
        #[arg(long)]
        force: bool,
    },
    /// Delete a project. It needs no tasks, unless --force is given.
    Delete {
        key: String,
        /// Delete the tasks of the project too.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum IssuesCmd {
    /// List the open issues, one line each. An issue with a card shows the card.
    List {
        /// Only the issues with this text.
        #[arg(default_value = "")]
        search: String,
        /// Project key. Default: the project of the current repo.
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long, default_value = "")]
        label: String,
        /// The user name of the assignee.
        #[arg(long, default_value = "")]
        assignee: String,
        /// The title of the milestone.
        #[arg(long, default_value = "")]
        milestone: String,
        #[arg(long, default_value_t = 1)]
        page: usize,
    },
    /// Make a card in backlog from each issue.
    Import {
        /// The numbers of the issues, for example 12 15.
        #[arg(required = true)]
        numbers: Vec<i64>,
        /// Project key. Default: the project of the current repo.
        #[arg(short, long)]
        project: Option<String>,
    },
}

fn parse_forge(text: &str) -> Result<ForgeKind, String> {
    ForgeKind::parse(text).ok_or_else(|| "use github or gitlab".into())
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(super) enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
pub(super) enum DevCmd {
    /// Create a `seed` project with N tasks, for performance tests.
    Seed { count: usize },
}

fn tool_profile(name: &str) -> Result<ToolProfile, String> {
    let names = || ToolProfile::VALUES.map(ToolProfile::as_str).join(", ");
    ToolProfile::parse(name).ok_or_else(|| format!("write one of: {}", names()))
}
