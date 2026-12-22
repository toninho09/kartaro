//! The board window: state, data and actions. The views are in the submodules.

mod activity;
#[cfg(target_os = "macos")]
pub(crate) mod answer_window;
mod board;
mod code;
mod copy;
mod detail;
mod dialogs;
mod floating;
mod inbox;
pub(crate) mod palette;
mod projects;
pub(crate) mod question;
pub(crate) mod quick_add;
mod selection;
mod settings;
mod sidebar;
mod terminals;
mod views;
mod workflow;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::FontWeight;
use gpui::ListState;
use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, Keystroke,
    PathPromptOptions, Pixels, ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window, actions,
    deferred, div, point,
};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, TitleBar, h_flex, v_flex};
use kartaro_core::config::{self, Config, MenuBarFormat, ThemeChoice};
use kartaro_core::{
    ActivityItem, Actor, HUMAN, InboxItem, NewTask, Project, Service, Status, Step, Task, TaskDetail, TaskState,
    TaskUpdate, db, now, repo,
};

use crate::theme::px;
use crate::{RunOptions, notify, sound, theme};
use palette::PaletteState;
use question::AnswerForm;

actions!(
    kartaro,
    [
        Up, Down, Left, Right, NewCard, Search, MoveCard, OpenDetail, Close, Palette, Inbox, MyTasks, Quit, Screenshot,
        Help, Undo, SelectCard, ZoomIn, ZoomOut, ZoomReset
    ]
);

/// One human change of a task that Undo can revert: a move or a field edit.
#[derive(Clone)]
struct UndoEntry {
    reference: String,
    /// Undoes the change: status and position for a move; the changed fields for an edit.
    revert: TaskUpdate,
    /// The values the change set. Undo runs only when the task still has these values.
    after: TaskUpdate,
    /// `"moved"` for a move; `"changed"` for a field edit. It shows in the conflict toast.
    verb: &'static str,
    /// The status label to show in the toast of a move.
    status: Option<&'static str>,
    /// The entries of one batch operation (move, tag, priority of many cards) have the same number.
    /// Undo reverts them together.
    batch: Option<u64>,
}

/// The autocomplete list under the filter box (G-35).
#[derive(Clone, PartialEq, Eq)]
struct Suggestions {
    /// The prefix before `:`, for example `tag`.
    prefix: String,
    /// The text after `:` up to the caret.
    typed: String,
    /// The matching values, at most 8.
    values: Vec<String>,
    /// The highlighted value.
    selected: usize,
}

/// The prefixes of the filter that have suggestions.
const SUGGESTION_PREFIXES: [&str; 9] = ["tag", "owner", "project", "status", "priority", "is", "has", "no", "sort"];

const POLL: Duration = Duration::from_millis(50);
/// The time a toast stays on the screen.
const TOAST: Duration = Duration::from_secs(6);
const SIDEBAR_W: f32 = 220.;
/// The Archived column shows this many cards when its search is empty (G-92).
pub(super) const ARCHIVED_SHOWN: usize = 10;
/// The scroll bench (`--bench-scroll`): the duration and the pixels of each frame.
const BENCH_DURATION: Duration = Duration::from_secs(3);
const BENCH_STEP: f32 = 240.;

/// The state of the scroll bench. It measures the time between two frames and the time of each render.
struct Bench {
    started: Instant,
    last: Option<Instant>,
    intervals: Vec<f32>,
    renders: Vec<f32>,
    offset: f32,
}

impl Bench {
    /// Records one frame. Returns `false` when the bench is done.
    fn frame(&mut self) -> bool {
        let now = Instant::now();
        if let Some(last) = self.last {
            self.intervals.push(ms(now - last));
        }
        self.last = Some(now);
        self.offset += BENCH_STEP;
        now.duration_since(self.started) < BENCH_DURATION
    }

    /// Prints the result: the intervals between two frames and the time of the renders.
    fn print(self, refresh: Option<Duration>) {
        let budget = refresh.map(|r| ms(r) * 1.5).unwrap_or(25.);
        let over = self.intervals.iter().filter(|i| **i > budget).count();
        let hz = refresh.map(|r| format!("{:.0} Hz", 1000. / ms(r))).unwrap_or_else(|| "?".into());
        eprintln!(
            "kartaro: scroll bench: {} frames, display {hz}, interval avg {:.1} ms, p95 {:.1} ms, max {:.1} ms, \
             over budget {over}, render avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            self.renders.len(),
            avg(&self.intervals),
            p95(&self.intervals),
            max(&self.intervals),
            avg(&self.renders),
            p95(&self.renders),
            max(&self.renders)
        );
    }
}

fn lap(label: &str, t: &mut Instant, on: bool) {
    let n = Instant::now();
    if on {
        eprintln!("kartaro:   reload {label} {:.2} ms", ms(n - *t));
    }
    *t = n;
}

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.
}

fn avg(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn p95(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s.get(s.len().saturating_sub(1) * 95 / 100).copied().unwrap_or(0.)
}

fn max(v: &[f32]) -> f32 {
    v.iter().cloned().fold(0., f32::max)
}

/// The time of the system clock, in microseconds. The latency test compares it with the write.
fn unix_us() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0)
}

/// Sets the terminal settings of `config.toml` for all terminals (G-94).
pub fn set_terminal_prefs(gui: &config::GuiConfig, cx: &mut gpui::App) {
    cx.set_global(crate::terminal::TerminalPrefs {
        font_size: gui.terminal_font_size() * theme::zoom(),
        idle: gui.terminal_idle(),
    });
}

/// A shortcut of the app: cmd on macOS, ctrl on Linux (G-95). `KeyBinding::new` does not read `secondary-`.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

pub fn bindings() -> Vec<KeyBinding> {
    // A text field in the board (the search of Archived, G-92) gets its keys, not the shortcuts.
    let board = Some("Board && !Input");
    #[allow(unused_mut)]
    let mut bindings = vec![
        KeyBinding::new("k", Up, board),
        KeyBinding::new("j", Down, board),
        KeyBinding::new("h", Left, board),
        KeyBinding::new("l", Right, board),
        KeyBinding::new("up", Up, board),
        KeyBinding::new("down", Down, board),
        KeyBinding::new("left", Left, board),
        KeyBinding::new("right", Right, board),
        KeyBinding::new("n", NewCard, board),
        KeyBinding::new("/", Search, board),
        KeyBinding::new("m", MoveCard, board),
        KeyBinding::new("enter", OpenDetail, board),
        KeyBinding::new("i", Inbox, board),
        KeyBinding::new("u", MyTasks, board),
        KeyBinding::new(secondary!("z"), Undo, board),
        KeyBinding::new("x", SelectCard, board),
        KeyBinding::new("?", Help, board),
        KeyBinding::new(secondary!("/"), Help, None),
        KeyBinding::new("up", Up, Some("Palette")),
        KeyBinding::new("down", Down, Some("Palette")),
        KeyBinding::new("escape", Close, None),
        KeyBinding::new(secondary!("k"), Palette, None),
        KeyBinding::new(secondary!("q"), Quit, None),
        // `+` is shift-= on many keyboards, and its own key on others.
        KeyBinding::new(secondary!("="), ZoomIn, None),
        KeyBinding::new(secondary!("+"), ZoomIn, None),
        KeyBinding::new(secondary!("shift-="), ZoomIn, None),
        KeyBinding::new(secondary!("-"), ZoomOut, None),
        KeyBinding::new(secondary!("0"), ZoomReset, None),
        // A terminal gets escape, tab and shift-tab: vim and the shells need them (G-87).
        KeyBinding::new("escape", gpui::NoAction, Some("Terminal")),
        // gpui-component binds tab and shift-tab to move the focus. A terminal sends them to
        // the shell, for completion.
        KeyBinding::new("tab", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", gpui::NoAction, Some("Terminal")),
        // gpui-component also binds cmd-c. The terminal copies its own selection.
        KeyBinding::new("cmd-c", gpui::NoAction, Some("Terminal")),
        KeyBinding::new(secondary!("shift-s"), Screenshot, None),
    ];
    // On Linux the shortcuts of the app use ctrl. In a terminal, these keys go to the shell (G-95).
    #[cfg(not(target_os = "macos"))]
    bindings.extend(
        ["ctrl-c", "ctrl-k", "ctrl-q", "ctrl-z", "ctrl-/"]
            .map(|key| KeyBinding::new(key, gpui::NoAction, Some("Terminal"))),
    );
    bindings
}

/// The height of a title bar. It grows with the zoom, but the window buttons need the normal height.
fn title_bar_height() -> gpui::Pixels {
    px(34.).max(gpui::px(34.))
}

/// The title bar of the main area. On Linux it draws the window buttons, and its close button
/// does the same as the close request of the system (G-95).
fn title_bar() -> TitleBar {
    TitleBar::new().h(title_bar_height()).on_close_window(|_, _, cx| cx.defer(crate::menubar::close_main))
}

/// The state of the "New card" dialog. The text fields are the task fields of `KartaroApp`.
struct NewCardForm {
    status: Status,
    priority: Option<u8>,
    human: bool,
    /// The parent of a new subtask (P-30).
    parent: Option<String>,
    error: Option<SharedString>,
}

/// What the board shows.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Project(i64),
    /// "Waiting for me": the open questions of the agents in all projects (G-64).
    Inbox,
    /// "My tasks": the tasks that match `[gui] my_tasks_query` in all projects.
    MyTasks,
    /// A saved filter (G-85): the tasks that match `[[gui.views]]` item `n` in all projects.
    View(usize),
}

/// How the cards of a column are grouped into lanes (G-29). The choice is not saved.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum GroupBy {
    #[default]
    None,
    Priority,
    Owner,
    Tag,
}

impl GroupBy {
    /// The label of the menu item and of the header button.
    pub(super) fn label(self) -> &'static str {
        match self {
            GroupBy::None => "None",
            GroupBy::Priority => "Priority",
            GroupBy::Owner => "Owner",
            GroupBy::Tag => "Tag",
        }
    }
}

pub struct KartaroApp {
    svc: Service,
    projects: Vec<Project>,
    /// The agent names of the board (`Service::agents`). The reload reads them (G-46).
    agent_names: Vec<String>,
    /// The data of the Settings dialog. A reload reads them only while the dialog is open.
    archived_projects: Vec<Project>,
    settings_open: bool,
    scope: Option<Scope>,
    group_by: GroupBy,
    columns: Vec<Vec<Task>>,
    cursor: (usize, usize),
    /// The task of the task dialog.
    /// The task of the open dialog. `Rc` stops a copy of the task at each render.
    detail: Option<Rc<TaskDetail>>,
    /// `Some` while the "New card" dialog is open.
    new_card: Option<NewCardForm>,
    /// Counts the opened dialogs, so a closed dialog does not clear the state of a newer one.
    dialog_seq: u64,
    /// The focus of the task dialog body. With this focus, the arrow keys select other cards.
    task_focus: FocusHandle,
    /// The text of the toast and `true` when it is an error. `None` hides the toast.
    message: Option<(SharedString, bool)>,
    /// Counts the toasts, so an old timer does not close a new toast.
    message_id: u64,
    data_version: i64,
    cursor_seq: i64,
    /// The sequence of the last sync of the board. `None` forces a full read.
    board_seq: Option<i64>,
    activity_seq: Option<i64>,
    board_focus: FocusHandle,
    scrolls: Vec<UniformListScrollHandle>,
    /// The lanes of each column for the grouped board, and the list of each column (G-70).
    lanes: Vec<Vec<(String, Vec<usize>)>>,
    lane_scrolls: Vec<ListState>,
    search: Entity<InputState>,
    project_name_input: Entity<InputState>,
    my_tasks_input: Entity<InputState>,
    wip_limit_input: Entity<InputState>,
    /// The check command of the project and its time limit in Settings (P-29).
    check_command_input: Entity<InputState>,
    check_timeout_input: Entity<InputState>,
    /// The page Workflow of the project settings (G-103).
    workflow_form: settings::WorkflowForm,
    /// The run that each card shows, by task ID (P-32).
    board_runs: HashMap<i64, kartaro_core::Run>,
    /// Why the workflow does not start a card yet, by task ID.
    run_waiting: HashMap<i64, String>,
    /// The failed runs of the last reload. `None` before the first reload.
    failed_runs: Option<HashSet<i64>>,
    title_input: Entity<InputState>,
    tags_input: Entity<InputState>,
    waits_input: Entity<InputState>,
    /// The "Parent" field of the task dialog (P-30).
    parent_input: Entity<InputState>,
    description: Entity<TextareaState>,
    reply: Entity<TextareaState>,
    /// The text of the comment that is in edit mode.
    comment_edit: Entity<TextareaState>,
    /// The text of a new line of the work log.
    /// The answer form for the open question of the task dialog.
    answer_form: Option<Entity<AnswerForm>>,
    /// The items of the "Waiting for me" feed, newest first (G-64).
    inbox: Vec<InboxItem>,
    /// One answer form for each item of the feed.
    inbox_forms: Vec<Entity<AnswerForm>>,
    /// One counter for each status of `[gui] waiting_statuses`, in board order. The menu bar
    /// shows them (G-75).
    waiting_counts: Vec<(Status, usize)>,
    palette: Option<PaletteState>,
    /// `Some` while the "New project" dialog is open: name and key inputs.
    project_form: Option<(Entity<InputState>, Entity<InputState>)>,
    /// The repository folder of the "New project" dialog (G-96).
    project_folder: Option<PathBuf>,
    /// The last error of the "New project" dialog.
    project_error: Option<SharedString>,
    /// The key made from the name. The key input follows the name while it shows this value.
    key_suggestion: String,
    /// The Enter subscriptions of the "New project" inputs.
    project_subs: Vec<Subscription>,
    /// The first click on "Delete" sets this flag. The second click deletes.
    confirm_delete: bool,
    /// The ID of the comment that is in edit mode.
    editing_comment: Option<i64>,
    /// The comment ID whose Delete button was clicked once. The next click deletes.
    confirm_delete_comment: Option<i64>,
    /// The description shows rendered markdown instead of the input.
    desc_preview: bool,
    /// The human changes (moves and field edits) that Undo can revert, newest last.
    undo_stack: VecDeque<UndoEntry>,
    /// The number of the batch operation in progress, if any. `try_write` does not reload for each write.
    batch: Option<u64>,
    /// The number of the next batch operation.
    next_batch: u64,
    /// The IDs of the cards in the batch selection. Empty = no batch selection.
    selection: Vec<i64>,
    /// The first click on the batch "Delete" button. The second click deletes the cards.
    confirm_delete_selection: bool,
    /// The tag input of the batch "Tag" dialog.
    selection_tag_input: Entity<InputState>,
    /// The filter autocomplete list. `None` = no list.
    suggestions: Option<Suggestions>,
    /// The input for a new checklist step.
    step_input: Entity<InputState>,
    /// The checklist of the open task, saved with "Save".
    steps: Vec<Step>,
    /// The values loaded into the task dialog fields. The close guard compares the fields with these.
    detail_baseline: Option<detail::DetailBaseline>,
    /// The code panel of the open task (G-80). `None` when the task has no code round.
    code: Option<code::CodeView>,
    /// The number of the task dialog (`dialog_seq`). Only that dialog can be wide.
    code_seq: u64,
    /// `true` when the human hides the code panel (session only).
    code_hidden: bool,
    /// The tab of the right panel of the task dialog (G-90).
    detail_tab: terminals::DetailTab,
    /// The files that the human marked as viewed: (round id, path). Session only.
    viewed: HashSet<(i64, String)>,
    /// The text of a new line note.
    code_note: Entity<TextareaState>,
    /// The pending close or card switch while the "Discard changes?" layer shows.
    discard: Option<dialogs::PendingDiscard>,
    /// The focus of the "Discard changes?" layer.
    discard_focus: FocusHandle,
    inbox_count: usize,
    my_tasks_count: usize,
    /// The task count of each saved filter, in the order of `[[gui.views]]` (G-85).
    view_counts: Vec<usize>,
    /// The saved filter that the dialog changes: `Some(None)` saves a new filter (G-85).
    view_edit: Option<Option<String>>,
    /// The sidebar search of the projects (G-93).
    project_search: Entity<InputState>,
    /// The group dialog: the group to rename (`None` = new) and the project for the new group (G-93).
    group_edit: Option<(Option<String>, Option<String>)>,
    group_name_input: Entity<InputState>,
    /// The project of the delete dialog and the field for its key (G-93).
    delete_project: Option<projects::DeleteProject>,
    delete_key_input: Entity<InputState>,
    view_name_input: Entity<InputState>,
    view_query_input: Entity<InputState>,
    /// The number of cards in `doing` of the current project, without the filter (P-17).
    doing_count: usize,
    /// The tasks with unseen agent changes or comments (G-43).
    unread: HashSet<i64>,
    /// The recent activity of the agents, newest first (G-44).
    activity: Vec<ActivityItem>,
    activity_open: bool,
    activity_filter: activity::ActivityFilter,
    /// `true` while the Quick add shortcut field waits for the keys (G-57).
    shortcut_recording: bool,
    /// The action that the confirmation dialog of a Done or Archived column runs (G-58).
    column_action: Option<(dialogs::ColumnAction, usize)>,
    /// The project that the rename dialog (G-62) or the project settings dialog (G-102) changes.
    project_edit_key: Option<String>,
    /// The page that Settings shows (G-94).
    settings_page: settings::SettingsPage,
    /// Open Settings again after the save of a dialog that the Sidebar page opened (G-94).
    settings_return: bool,
    terminal_font_input: Entity<InputState>,
    terminal_idle_input: Entity<InputState>,
    /// One prompt field per agent of the board for "Send to agent" (G-46).
    prompt_inputs: Vec<(String, Entity<InputState>)>,
    /// The "Run agent" command fields in Settings, one pair (terminal, headless) per CLI (G-86).
    command_inputs: Vec<(String, Entity<InputState>, Entity<InputState>)>,
    /// The name (binary) of the custom agent of "Run agent" in Settings (G-89).
    custom_agent_input: Entity<InputState>,
    /// The floating card window: handle and view (G-48).
    floating: Option<(gpui::AnyWindowHandle, Entity<floating::FloatingWindow>)>,
    /// Done and Archived columns opened in this session (G-50).
    open_collapsed: HashSet<Status>,
    /// The search field of the Archived column (G-92).
    pub(super) archive_search: Entity<InputState>,
    /// The number of archived cards of the view before the limit of 10 and the column search (G-92).
    pub(super) archived_total: usize,
    /// The number of cards of the current view without the search filter (G-36).
    filter_total: usize,
    /// The agent CLI rows of Settings → Agents (G-40).
    agents: Vec<settings::AgentRow>,
    /// The cards of the menu bar. The menu shows the first `MAX_CARDS` cards that wait.
    menu_cards: Vec<crate::menubar::WaitingCard>,
    /// The open tasks at the last sound check and the time of the check (G-42).
    sound_state: Option<(Vec<TaskState>, i64)>,
    /// The start of the confetti after a move that empties the review column (G-42).
    celebration_start: Option<Instant>,
    config: Config,
    theme: ThemeChoice,
    started: Option<Instant>,
    bench_scroll: bool,
    bench_poll: bool,
    bench: Option<Bench>,
    /// The terminals of the Kartaro window, in sidebar order (G-87).
    terminals: Vec<Entity<crate::terminal::TerminalSession>>,
    /// The terminal that the main area shows in place of the board. `None` shows the board.
    terminal_open: Option<u64>,
    /// The ID of the next terminal.
    next_terminal: u64,
    /// The terminal that the rename dialog changes and its name field.
    terminal_rename: Option<u64>,
    terminal_name_input: Entity<InputState>,
    /// The status of the task of each "Run agent" terminal and `true` when its lease is
    /// expired, by reference (G-88).
    terminal_tasks: HashMap<String, (Status, bool)>,
    /// The action that waits for the answer of the terminal confirmation dialog.
    terminal_confirm: Option<terminals::TerminalConfirm>,
    _subs: Vec<Subscription>,
}

impl KartaroApp {
    /// `config` is the content of `config.toml`. `Err` gives the text of the error toast; the app then
    /// starts with the default config.
    pub fn new(
        svc: Service,
        config: Result<Config, String>,
        opts: RunOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // A GUI app opened from the Dock does not get the PATH of the shell (A-17).
        // The read takes about one second, so it runs in the background.
        cx.background_executor().spawn(async { kartaro_core::connect::login_shell_path() }).detach();
        let started = opts.started;
        let bench_scroll = opts.bench_scroll;
        let bench_poll = opts.bench_poll;
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter: tag:x status:todo priority:<=P1"));
        let archive_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search archived cards…"));
        let project_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Project name"));
        let project_search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a project"));
        let group_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example Work"));
        let delete_key_input = cx.new(|cx| InputState::new(window, cx));
        let view_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example Urgent"));
        let terminal_name_input = cx.new(|cx| InputState::new(window, cx));
        let view_query_input = cx.new(|cx| InputState::new(window, cx).placeholder("priority:<=P1 is:open"));
        let my_tasks_input = cx.new(|cx| InputState::new(window, cx).placeholder("is:human is:open"));
        let custom_agent_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example aider"));
        let wip_limit_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        let terminal_font_input = cx.new(|cx| InputState::new(window, cx).placeholder("13"));
        let terminal_idle_input = cx.new(|cx| InputState::new(window, cx).placeholder("5"));
        let check_command_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example make check"));
        let check_timeout_input = cx.new(|cx| InputState::new(window, cx).placeholder("300"));
        let workflow_form = settings::WorkflowForm::new(window, cx);
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
        let tags_input = cx.new(|cx| InputState::new(window, cx).placeholder("Comma separated"));
        let waits_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example api#3, api#7"));
        let parent_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example api#3"));
        let description =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 14).placeholder("Add a description…"));
        let reply = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Leave a comment…"));
        let comment_edit = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Edit comment…"));
        let selection_tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example backend"));
        let step_input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a step"));
        let code_note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Leave a line note…"));

        let mut subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    this.update_suggestions(cx);
                    this.reload(cx);
                }
                InputEvent::Focus => this.update_suggestions(cx),
                InputEvent::Blur => this.clear_suggestions(cx),
                _ => {}
            }),
            cx.subscribe_in(&archive_search, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    this.reload_board(cx);
                }
            }),
            cx.subscribe_in(&project_search, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.open_first_found(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&group_name_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_group(window, cx);
                }
            }),
            cx.subscribe_in(&delete_key_input, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.delete_project_now(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&project_name_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    // The Settings dialog stays open. The rename dialog closes.
                    if this.settings_open {
                        this.save_project_name(cx);
                    } else {
                        this.save_renamed_project(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&my_tasks_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_my_tasks_query(cx);
                }
            }),
            cx.subscribe_in(&terminal_font_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_terminal_prefs(cx);
                }
            }),
            cx.subscribe_in(&terminal_idle_input, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.save_terminal_prefs(cx);
                }
            }),
            cx.subscribe_in(&step_input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.add_step(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.theme == ThemeChoice::System {
                    theme::apply(ThemeChoice::System, Some(window), cx);
                }
            }),
        ];
        for input in [&title_input, &tags_input, &waits_input, &parent_input] {
            subs.push(cx.subscribe_in(input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    if this.new_card.is_some() {
                        this.create_card(window, cx);
                    } else {
                        this.save_detail(cx);
                    }
                }
            }));
        }
        crate::mark("inputs");

        // Complete the filter suggestions before the input handles the keys (G-35).
        let weak = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, window, cx| {
            let Some(key) = autocomplete_key(&event.keystroke) else { return };
            let Some(this) = weak.upgrade() else { return };
            if this.update(cx, |app, cx| app.on_autocomplete_key(key, window, cx)) {
                cx.stop_propagation();
            }
        }));

        // Take the next keys while the Quick add shortcut field waits for them (G-57).
        let weak_shortcut = cx.weak_entity();
        subs.push(cx.intercept_keystrokes(move |event, _, cx| {
            let Some(this) = weak_shortcut.upgrade() else { return };
            if this.update(cx, |app, cx| app.on_shortcut_key(&event.keystroke, cx)) {
                cx.stop_propagation();
            }
        }));

        let (config, config_error) = match config {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let theme = opts.theme.unwrap_or(config.gui.theme);
        my_tasks_input.update(cx, |s, cx| s.set_value(config.gui.my_tasks_query.clone(), window, cx));
        let quick_add_shortcut = config.gui.quick_add_shortcut();
        theme::apply(theme, Some(window), cx);
        theme::set_zoom(config.gui.zoom(), cx);
        set_terminal_prefs(&config.gui, cx);
        crate::mark("theme");

        let mut app = KartaroApp {
            svc,
            projects: Vec::new(),
            agent_names: Vec::new(),
            archived_projects: Vec::new(),
            settings_open: false,
            scope: None,
            group_by: GroupBy::None,
            columns: vec![Vec::new(); Status::ALL.len()],
            cursor: (1, 0),
            detail: None,
            new_card: None,
            dialog_seq: 0,
            task_focus: cx.focus_handle(),
            detail_baseline: None,
            code: None,
            code_seq: 0,
            code_hidden: false,
            detail_tab: terminals::DetailTab::Code,
            viewed: HashSet::new(),
            code_note,
            discard: None,
            discard_focus: cx.focus_handle(),
            message: None,
            message_id: 0,
            data_version: 0,
            cursor_seq: 0,
            board_seq: None,
            activity_seq: None,
            board_focus: cx.focus_handle(),
            scrolls: (0..Status::ALL.len()).map(|_| UniformListScrollHandle::new()).collect(),
            lanes: vec![Vec::new(); Status::ALL.len()],
            lane_scrolls: Self::new_lane_scrolls(),
            search,
            project_name_input,
            my_tasks_input,
            wip_limit_input,
            check_command_input,
            check_timeout_input,
            workflow_form,
            board_runs: HashMap::new(),
            run_waiting: HashMap::new(),
            failed_runs: None,
            title_input,
            tags_input,
            waits_input,
            parent_input,
            description,
            reply,
            comment_edit,
            answer_form: None,
            inbox: Vec::new(),
            inbox_forms: Vec::new(),
            waiting_counts: Vec::new(),
            palette: None,
            project_form: None,
            project_folder: None,
            project_error: None,
            key_suggestion: String::new(),
            project_subs: Vec::new(),
            confirm_delete: false,
            editing_comment: None,
            confirm_delete_comment: None,
            desc_preview: false,
            undo_stack: VecDeque::new(),
            batch: None,
            next_batch: 1,
            selection: Vec::new(),
            confirm_delete_selection: false,
            selection_tag_input,
            suggestions: None,
            step_input,
            steps: Vec::new(),
            inbox_count: 0,
            my_tasks_count: 0,
            view_counts: Vec::new(),
            view_edit: None,
            project_search,
            group_edit: None,
            group_name_input,
            delete_project: None,
            delete_key_input,
            view_name_input,
            view_query_input,
            doing_count: 0,
            unread: HashSet::new(),
            activity: Vec::new(),
            activity_open: false,
            activity_filter: activity::ActivityFilter::All,
            shortcut_recording: false,
            column_action: None,
            project_edit_key: None,
            settings_page: settings::SettingsPage::General,
            settings_return: false,
            terminal_font_input,
            terminal_idle_input,
            prompt_inputs: Vec::new(),
            command_inputs: Vec::new(),
            custom_agent_input,
            floating: None,
            open_collapsed: HashSet::new(),
            archive_search,
            archived_total: 0,
            filter_total: 0,
            agents: Vec::new(),
            menu_cards: Vec::new(),
            sound_state: None,
            celebration_start: None,
            config,
            theme,
            started,
            bench_scroll,
            bench_poll,
            bench: None,
            terminals: Vec::new(),
            terminal_open: None,
            next_terminal: 1,
            terminal_rename: None,
            terminal_name_input,
            terminal_confirm: None,
            terminal_tasks: HashMap::new(),
            _subs: subs,
        };
        if let Some(e) = config_error {
            app.error(e, cx);
        }
        let _ = app.svc.prune_events();
        app.data_version = app.svc.data_version().unwrap_or(0);
        app.cursor_seq = app.svc.last_seq().unwrap_or(0);
        if let Some(key) = &opts.project {
            app.scope = app.projects_by_key(key, cx);
        }
        app.reload(cx);
        // The menu bar is made after the first frame, so that it does not delay the first frame.
        // `reload` makes the menu again each time that the cards change.
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            crate::menubar::init(this.clone(), window.window_handle(), cx);
            if let Some(app) = this.upgrade() {
                app.update(cx, |app, cx| app.update_menubar(cx));
            }
        });
        if let Some(text) = opts.filter.as_deref() {
            app.search.update(cx, |s, cx| s.set_value(text, window, cx));
            app.reload(cx);
        }
        for reference in &opts.select {
            if let Some(t) = app.columns.iter().flatten().find(|t| t.reference == *reference) {
                app.selection.push(t.id);
            }
        }
        if let Some(group) = opts.group.as_deref() {
            let value = match group {
                "priority" => GroupBy::Priority,
                "owner" => GroupBy::Owner,
                "tag" => GroupBy::Tag,
                _ => GroupBy::None,
            };
            app.set_group_by(value, cx);
        }
        crate::mark("reload");
        app.reset_sound_state();
        if opts.activity {
            app.activity_open = true;
        }
        app.board_focus.focus(window, cx);
        let restore =
            (opts.project.is_none() && opts.open.is_none()).then(|| app.config.gui.last_view.clone()).flatten();
        let quick_add = opts.open.as_deref() == Some("quick-add");
        if let Some(target) = opts.open {
            // The dialogs need the window root, so open them after the first frame.
            cx.defer_in(window, move |this, window, cx| match target.as_str() {
                "settings" => this.open_settings(window, cx),
                "new-project" => this.show_project_form(window, cx),
                "new-card" => this.open_new_card(Status::Todo, None, window, cx),
                "help" => this.open_help(window, cx),
                "palette" => this.open_palette("", window, cx),
                "terminal" => this.new_terminal(window, cx),
                // `<task>@<path>` opens the task and shows the image `path` of its code round large.
                value if value.contains('@') => {
                    let (reference, path) = value.split_once('@').expect("the value has '@'");
                    let _ = this.open_reference(reference, window, cx);
                    if !this.show_code_image(path, cx) {
                        eprintln!("kartaro: no image {path} in the code round of {reference}");
                    }
                }
                "quick-add" => {
                    let app = cx.entity().downgrade();
                    quick_add::open(app, cx);
                }
                "my-tasks" => {
                    this.scope = Some(Scope::MyTasks);
                    this.reload(cx);
                }
                "waiting" => {
                    this.scope = Some(Scope::Inbox);
                    this.reload(cx);
                }
                reference => {
                    let _ = this.open_reference(reference, window, cx);
                }
            });
        }
        if let Some(view) = restore {
            cx.defer_in(window, move |this, _, cx| this.restore_view(&view, cx));
        }
        // A screenshot or a benchmark starts no agent.
        if opts.screenshot.is_none() && !bench_scroll && !bench_poll {
            app.start_dispatcher(cx);
        }
        if let Some(path) = opts.screenshot {
            // Wait for a few frames, so the window shows the final layout.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(800)).await;
                let _ = this.update_in(cx, |_, window, cx| {
                    // The quick-add window is a second window. The capture takes it, not the board.
                    let other =
                        quick_add.then(|| cx.windows().into_iter().find(|w| *w != window.window_handle())).flatten();
                    let result = match other {
                        Some(handle) => handle.update(cx, |_, window, _| save_screenshot(window, &path)).flatten(),
                        None => save_screenshot(window, &path),
                    };
                    match result {
                        Ok(()) => println!("saved {}", path.display()),
                        Err(e) => eprintln!("kartaro: screenshot failed: {e}"),
                    }
                    cx.quit();
                });
            })
            .detach();
        }

        // Watch the database. `data_version` changes only when another connection
        // (an agent, the CLI) commits, so the check costs almost nothing.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // Receive requests from the Unix socket, for example `open api#12` or `focus` (G-47).
        let (order_tx, order_rx) = async_channel::unbounded::<crate::socket::Request>();
        crate::socket::listen(order_tx);
        let main = window.window_handle();
        cx.spawn(async move |this, cx| {
            while let Ok(request) = order_rx.recv().await {
                match request {
                    crate::socket::Request::Open(reference, reply) => {
                        // The reply is `ok` or the error text. The CLI shows it.
                        let result = cx.update(|cx| {
                            crate::menubar::show(cx);
                            main.update(cx, |_, window, cx| {
                                this.update(cx, |app, cx| app.open_reference(&reference, window, cx))
                                    .unwrap_or_else(|_| Err("the board is closed".into()))
                            })
                            .unwrap_or_else(|_| Err("the board window is closed".into()))
                        });
                        let _ = reply.send(result.err().unwrap_or_else(|| "ok".into()));
                    }
                    crate::socket::Request::Show(reply) => {
                        // A second GUI started: this GUI comes to the front (G-65).
                        cx.update(crate::menubar::show);
                        let _ = reply.send("ok".into());
                    }
                    crate::socket::Request::Focus(reply) => {
                        let reference = cx.update(|cx| {
                            let active = main.update(cx, |_, window, cx| window.has_active_dialog(cx)).unwrap_or(false);
                            if !active {
                                return None;
                            }
                            main.update(cx, |_, _, cx| {
                                this.update(cx, |app, _| app.detail.as_ref().map(|d| d.task.reference.clone()))
                                    .ok()
                                    .flatten()
                            })
                            .ok()
                            .flatten()
                        });
                        let _ = reply.send(reference.unwrap_or_default());
                    }
                }
            }
        })
        .detach();

        // The global shortcut opens the Quick add window.
        let quick_rx = crate::menubar::quick_add_channel(quick_add_shortcut.as_deref());
        let view = cx.entity().downgrade();
        cx.on_keyboard_layout_change(move |cx| {
            if let Some(view) = view.upgrade() {
                let shortcut = view.read(cx).config.gui.quick_add_shortcut();
                let _ = crate::menubar::set_quick_add(shortcut.as_deref());
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while quick_rx.recv().await.is_ok() {
                cx.update(|cx| crate::app::quick_add::open(this.clone(), cx));
            }
        })
        .detach();
        app
    }

    // ------------------------------------------------------------------ data

    /// Shows an error toast. The toast closes after `TOAST`.
    fn error(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(text.into(), true, cx);
    }

    /// Shows a toast with an information icon, for example "Copied" (G-68). The toast closes after `TOAST`.
    fn notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(text.into(), false, cx);
    }

    /// Shows a toast. `error` is `true` for an error and `false` for information.
    fn toast(&mut self, text: SharedString, error: bool, cx: &mut Context<Self>) {
        self.message_id += 1;
        let id = self.message_id;
        self.message = Some((text, error));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST).await;
            let _ = this.update(cx, |this, cx| {
                if this.message_id == id {
                    this.message = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let Ok(dv) = self.svc.data_version() else { return };
        if dv == self.data_version {
            self.poll_lease_sound();
            return;
        }
        self.data_version = dv;
        if self.bench_poll {
            eprintln!("kartaro: change seen at {} us", unix_us());
        }
        // The tasks that a human moved in another process (the CLI). Their moves do not sound.
        let mut human_moved = Vec::new();
        match self.svc.events_since(self.cursor_seq) {
            Ok(Some(events)) => {
                for ev in &events {
                    self.cursor_seq = self.cursor_seq.max(ev.seq);
                    if ev.kind != "task.moved" {
                        continue;
                    }
                    let Some(Ok(Some(t))) = ev.task_id.map(|id| self.svc.task_by_id(id)) else { continue };
                    if ev.human_move {
                        human_moved.push(t.reference);
                        continue;
                    }
                    if !self.config.gui.notifications || !self.config.gui.waiting_statuses.contains(&t.status) {
                        continue;
                    }
                    let body = if t.status == Status::AwaitingHuman {
                        self.first_question(&t.reference, t.title.clone())
                    } else {
                        t.title.clone()
                    };
                    notify::send(self.waiting_text(&t), body);
                }
            }
            Ok(None) => self.cursor_seq = self.svc.last_seq().unwrap_or(self.cursor_seq),
            Err(e) => self.error(e.to_string(), cx),
        }
        let reload = Instant::now();
        self.reload_changed(cx);
        self.check_sounds(&human_moved);
        if self.bench_poll {
            eprintln!("kartaro: reload {:.2} ms", ms(reload.elapsed()));
        }
    }

    /// The open tasks as the sound comparison sees them (G-42).
    /// `None` on a read error: the callers then keep the old snapshot. An empty snapshot
    /// makes every expired lease sound again.
    fn sound_snapshot(&self) -> Option<Vec<TaskState>> {
        self.svc.open_task_states().ok()
    }

    /// Sets the sound snapshot without a sound. Human writes call this, so they never sound.
    fn reset_sound_state(&mut self) {
        if let Some(snapshot) = self.sound_snapshot() {
            self.sound_state = Some((snapshot, now()));
        }
    }

    /// Plays the system sounds of the events of the last sound check (G-42).
    fn play_sounds(&self, events: Vec<sound::SoundEvent>) {
        if !self.config.gui.sounds {
            return;
        }
        for event in events {
            sound::play(event);
        }
    }

    /// Compares the sound snapshot with the open tasks after a change of the database.
    /// The moves of the tasks in `human_moved` do not sound.
    fn check_sounds(&mut self, human_moved: &[String]) {
        let at = now();
        let Some(new) = self.sound_snapshot() else { return };
        let events = match &self.sound_state {
            Some((old, old_at)) => sound::sound_events(old, &new, *old_at, at, human_moved),
            None => Vec::new(),
        };
        self.sound_state = Some((new, at));
        self.play_sounds(events);
    }

    /// Checks lease expiry between changes of the database (G-42).
    fn poll_lease_sound(&mut self) {
        let at = now();
        let Some((snapshot, old_at)) = &self.sound_state else { return };
        if *old_at == at {
            return;
        }
        let events = sound::sound_events(snapshot, snapshot, *old_at, at, &[]);
        let snapshot = snapshot.clone();
        self.sound_state = Some((snapshot, at));
        self.play_sounds(events);
    }

    /// The number of cards in Review in the view. The search box does not filter the count (G-69):
    /// a card that the search box hides is still in Review.
    fn review_count(&self) -> Option<usize> {
        match self.scope {
            Some(Scope::Project(id)) => self.svc.count_tasks(Some(id), "status:review").ok(),
            Some(Scope::MyTasks | Scope::View(_)) => {
                let query = self.cross_query().map(|q| format!("{q} status:review"))?;
                self.svc.count_tasks(None, &query).ok()
            }
            None | Some(Scope::Inbox) => None,
        }
    }

    /// Starts the 1.5 s confetti after a human move that empties the review column (G-42).
    fn celebrate(&mut self, cx: &mut Context<Self>) {
        if !self.config.gui.celebrations {
            return;
        }
        let start = Instant::now();
        self.celebration_start = Some(start);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.celebration_start == Some(start) {
                    this.celebration_start = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The confetti overlay of the celebration (G-42).
    fn render_celebration(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(start) = self.celebration_start else { return div().into_any_element() };
        let accent = theme::hex(theme::ACCENT);
        let colors = [accent, theme::hex(0x4cb782), theme::hex(0xeb5757), cx.theme().warning];
        div()
            .absolute()
            .inset_0()
            .child(gpui::canvas(
                move |bounds, _, _| bounds,
                move |_, bounds, window, _| {
                    let t = Instant::now().saturating_duration_since(start).as_secs_f32() / 1.5;
                    if t >= 1.0 {
                        return;
                    }
                    let w = bounds.size.width.as_f32();
                    let h = bounds.size.height.as_f32();
                    let ox = bounds.origin.x.as_f32();
                    let oy = bounds.origin.y.as_f32();
                    for i in 0..56u32 {
                        let seed = i.wrapping_mul(2_654_435_761);
                        let rx = (seed % 1000) as f32 / 1000.;
                        let delay = ((seed / 7) % 100) as f32 / 1000. * 0.25;
                        let progress = ((t - delay) / (1.0 - delay)).clamp(0.0, 1.0);
                        if progress <= 0.0 || progress >= 1.0 {
                            continue;
                        }
                        let sway = ((progress * std::f32::consts::TAU * 1.5) + i as f32).sin() * 24.0;
                        let x = ox + rx * w + sway;
                        let y = oy - 16.0 + progress * (h + 32.0);
                        let color = colors[i as usize % colors.len()];
                        window.paint_quad(gpui::fill(
                            Bounds::new(point(gpui::px(x), gpui::px(y)), gpui::size(px(6.0), px(10.0))),
                            color.opacity(1.0 - progress * 0.4),
                        ));
                    }
                    if t < 1.0 {
                        window.request_animation_frame();
                    }
                },
            ))
            .into_any_element()
    }

    /// The header and text of the first open question of a task, or `fallback`.
    fn first_question(&mut self, reference: &str, fallback: String) -> String {
        let Ok(d) = self.svc.task_detail(reference) else { return fallback };
        let q = d.comment_list.iter().rev().find(|c| c.kind == kartaro_core::CommentKind::Question);
        match q.and_then(|c| c.questions.first()) {
            Some(q) if q.header.is_empty() => q.question.clone(),
            Some(q) => format!("{}: {}", q.header, q.question),
            None => fallback,
        }
    }

    /// The reason a card waits for the user, for the notifications and the menu bar.
    fn waiting_text(&self, t: &Task) -> String {
        match t.status {
            Status::AwaitingHuman => format!("{} asks you", t.reference),
            Status::Review => format!("{} is ready for review", t.reference),
            _ => format!("{} is {}", t.reference, t.status.label()),
        }
    }

    /// Puts the database in the GUI: the counts, then the full board.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_counts(cx);
        self.reload_board(cx);
    }

    /// Puts the database in the GUI after a write. Only the cards of the new events change
    /// when the events permit it (G-66). The other reloads read the full board.
    fn reload_changed(&mut self, cx: &mut Context<Self>) {
        let changed = self.changed_cards(cx);
        self.reload_counts(cx);
        match changed {
            Some(ids) => self.reload_cards(&ids, cx),
            None => self.reload_board(cx),
        }
    }

    /// The IDs of the tasks of the events after the last sync of the board. `None` means that
    /// the board needs a full read: the cursor is unknown or too old, the view is not one project
    /// with no filter, or an event is not of one task. The cursor goes to the last event.
    fn changed_cards(&mut self, cx: &mut Context<Self>) -> Option<Vec<i64>> {
        let seq = self.board_seq?;
        if !matches!(self.scope, Some(Scope::Project(_))) || !self.search.read(cx).value().is_empty() {
            return None;
        }
        let events = self.svc.events_since(seq).ok()??;
        let mut ids = Vec::with_capacity(events.len());
        for ev in &events {
            ids.push(ev.task_id?);
        }
        // The cursor moves to the last event. A full read sets it again.
        if let Some(last) = events.last() {
            self.board_seq = Some(last.seq);
        }
        ids.sort_unstable();
        ids.dedup();
        Some(ids)
    }

    /// The sidebar, the counts, the menu bar and the activity. A reload always runs it.
    fn reload_counts(&mut self, cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        match self.svc.list_projects() {
            Ok(p) => self.projects = p,
            Err(e) => self.error(e.to_string(), cx),
        }
        self.agent_names = self.svc.agents().unwrap_or_default();
        self.reload_runs();
        // The Settings dialog reads no SQL at each render: a reload reads its lists while it is open.
        if self.settings_open {
            self.reload_settings_lists();
        }
        lap("projects", &mut t, on);
        let scope = match self.scope {
            Some(Scope::Project(id)) if self.projects.iter().any(|p| p.id == id) => Some(Scope::Project(id)),
            Some(Scope::Inbox) => Some(Scope::Inbox),
            Some(Scope::MyTasks) => Some(Scope::MyTasks),
            Some(Scope::View(i)) if i < self.config.gui.views.len() => Some(Scope::View(i)),
            _ => self.projects.first().map(|p| Scope::Project(p.id)),
        };
        self.scope = scope;
        // The menu needs only the first cards. A counter needs no row.
        let waiting_query = self.config.gui.waiting_query();
        let waiting = waiting_query
            .as_deref()
            .and_then(|q| self.svc.list_tasks(None, q, Some(crate::menubar::MAX_CARDS)).ok())
            .unwrap_or_default();
        self.waiting_counts = Status::ALL
            .into_iter()
            .filter(|s| self.config.gui.waiting_statuses.contains(s))
            .map(|s| (s, self.svc.count_tasks(None, &format!("status:{}", s.as_str())).unwrap_or_default()))
            .collect();
        let my_query = self.config.gui.my_tasks_query();
        self.my_tasks_count = my_query.as_deref().and_then(|q| self.svc.count_tasks(None, q).ok()).unwrap_or_default();
        self.view_counts =
            self.config.gui.views.iter().map(|v| self.svc.count_tasks(None, &v.query).unwrap_or_default()).collect();
        self.inbox = Vec::new();
        // The search box filters the feed too.
        let query = self.search.read(cx).value().to_string();
        if matches!(scope, Some(Scope::Inbox)) {
            match self.svc.inbox(&query) {
                Ok(items) => self.inbox = items,
                Err(e) => self.error(e.to_string(), cx),
            }
        }
        // The sidebar count is the number of open questions, with no filter.
        self.inbox_count = if matches!(scope, Some(Scope::Inbox)) && query.is_empty() {
            self.inbox.len()
        } else {
            self.svc.inbox_count().unwrap_or(0)
        };
        self.filter_total = match scope {
            None => 0,
            Some(Scope::Project(id)) => self.svc.count_tasks(Some(id), "").unwrap_or(0),
            Some(Scope::Inbox) => self.inbox_count,
            Some(Scope::MyTasks) => self.my_tasks_count,
            Some(Scope::View(i)) => self.view_counts.get(i).copied().unwrap_or(0),
        };
        self.doing_count = match scope {
            Some(Scope::Project(id)) => self.svc.count_tasks(Some(id), "status:doing").unwrap_or(0),
            _ => 0,
        };
        self.unread = match scope {
            Some(Scope::Project(id)) => self.svc.unread(id).unwrap_or_default(),
            _ => self.projects.iter().flat_map(|p| self.svc.unread(p.id).unwrap_or_default()).collect(),
        };
        if let Ok(seq) = self.svc.last_seq()
            && self.activity_seq != Some(seq)
            && let Ok(activity) = self.svc.activity(100)
        {
            self.activity = activity;
            self.activity_seq = Some(seq);
        }
        lap("waiting", &mut t, on);
        self.menu_cards = waiting
            .iter()
            .map(|t| crate::menubar::WaitingCard {
                text: format!("{} · {}", self.waiting_text(t), t.title),
                reference: t.reference.clone(),
            })
            .collect::<Vec<_>>();
        self.reload_terminal_tasks(cx);
        self.update_menubar(cx);
        lap("menu", &mut t, on);
    }

    /// Reads the full board.
    fn reload_board(&mut self, cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        // Read the sequence before the tasks. The events after it come in the next sync.
        self.board_seq = self.svc.last_seq().ok();
        // The search box filters the board.
        let query = self.search.read(cx).value().to_string();
        let tasks = match self.scope {
            // The feed is not a board. It has no columns.
            None | Some(Scope::Inbox) => Ok(Vec::new()),
            Some(Scope::Project(id)) => self.svc.list_tasks(Some(id), &query, None),
            Some(Scope::MyTasks | Scope::View(_)) => match self.cross_query() {
                Some(q) => self.svc.list_tasks(None, &format!("{q} {query}"), None),
                None => Ok(Vec::new()),
            },
        };
        lap("tasks", &mut t, on);
        for col in &mut self.columns {
            col.clear();
        }
        match tasks {
            Ok(tasks) => {
                for t in tasks {
                    self.columns[t.status.index()].push(t);
                }
                // The board uses the position order. sort: applies to the My tasks view.
                if matches!(self.scope, Some(Scope::Project(_))) {
                    for col in &mut self.columns {
                        col.sort_by(|a, b| a.position.total_cmp(&b.position));
                    }
                }
            }
            Err(e) => self.error(e.to_string(), cx),
        }
        self.trim_archived(cx);
        let present: Vec<i64> = self.columns.iter().flatten().map(|t| t.id).collect();
        self.selection.retain(|id| present.contains(id));
        self.finish_board(cx);
        lap("rest", &mut t, on);
    }

    /// Keeps the last 10 archived cards, or all the cards that match the column search (G-92).
    fn trim_archived(&mut self, cx: &mut Context<Self>) {
        let text = self.archive_search.read(cx).value().trim().to_lowercase();
        let col = &mut self.columns[Status::Archived.index()];
        col.sort_by_key(|t| std::cmp::Reverse((t.status_at, t.id)));
        self.archived_total = col.len();
        if text.is_empty() {
            col.truncate(ARCHIVED_SHOWN);
        } else {
            col.retain(|t| {
                t.title.to_lowercase().contains(&text)
                    || t.reference.to_lowercase().contains(&text)
                    || t.tags.iter().any(|tag| tag.to_lowercase().contains(&text))
            });
        }
    }

    /// Puts the cards of the tasks `ids` in the columns. A card that is not in the project of
    /// the scope, or that is deleted, leaves the board.
    fn reload_cards(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        let Some(Scope::Project(project_id)) = self.scope else { return };
        // A change in Archived can change the last 10. Read the full board then (G-92).
        let archived = Status::Archived.index();
        let tasks: Vec<Option<Task>> = ids.iter().map(|id| self.svc.task_by_id(*id).ok().flatten()).collect();
        let in_archive = |id: &i64| self.columns[archived].iter().any(|t| t.id == *id);
        if ids.iter().any(in_archive) || tasks.iter().flatten().any(|t| t.status == Status::Archived) {
            return self.reload_board(cx);
        }
        let mut removed = Vec::new();
        let mut dirty = vec![false; self.columns.len()];
        for (id, task) in ids.iter().zip(tasks) {
            for (c, col) in self.columns.iter_mut().enumerate() {
                if let Some(i) = col.iter().position(|t| t.id == *id) {
                    col.remove(i);
                    dirty[c] = true;
                }
            }
            match task {
                Some(t) if t.project_id == project_id => {
                    let c = t.status.index();
                    self.columns[c].push(t);
                    dirty[c] = true;
                }
                _ => removed.push(*id),
            }
        }
        for (c, col) in self.columns.iter_mut().enumerate() {
            if dirty[c] {
                col.sort_by(|a, b| a.position.total_cmp(&b.position));
            }
        }
        lap("cards", &mut t, on);
        self.selection.retain(|id| !removed.contains(id));
        self.finish_board(cx);
        lap("rest", &mut t, on);
    }

    /// The end of a sync of the board: the cursor, the open dialog and the floating window.
    fn finish_board(&mut self, cx: &mut Context<Self>) {
        self.rebuild_lanes();
        let (c, r) = self.cursor;
        self.cursor = (c, r.min(self.columns[c].len().saturating_sub(1)));
        if self.selection.is_empty() {
            self.confirm_delete_selection = false;
        }
        if let Some(d) = &self.detail {
            self.detail = self.svc.task_detail(&d.task.reference).ok().map(Rc::new);
            self.sync_code(cx);
        }
        if let Some((_, view)) = &self.floating {
            view.update(cx, |f, cx| f.sync(cx));
        }
        cx.notify();
    }

    fn projects_by_key(&mut self, key: &str, cx: &mut Context<Self>) -> Option<Scope> {
        self.reload(cx);
        let found = self.projects.iter().find(|p| p.key == key).map(|p| Scope::Project(p.id));
        if found.is_none() {
            self.error(format!("no project with key {key}"), cx);
        }
        found.or(self.scope)
    }

    /// The detail of the task. The windows that are not the board use it.
    #[cfg(target_os = "macos")]
    pub(super) fn detail_of(&self, reference: &str) -> Option<TaskDetail> {
        self.svc.task_detail(reference).ok()
    }

    /// Opens the task dialog of `reference`. `Err` gives the text for the error toast.
    pub(super) fn open_reference(
        &mut self,
        reference: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // A dialog with unsaved changes asks first. The new dialog opens after the user discards.
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            self.open_discard(dialogs::PendingDiscard::OpenTask(reference.to_string()), window, cx);
            return Ok(());
        }
        let found = self
            .columns
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.iter().position(|t| t.reference == reference).map(|r| (c, r)));
        match found {
            Some((c, r)) => {
                self.select(c, r, window, cx);
                self.open_task(window, cx);
                Ok(())
            }
            None => match self.svc.task_detail(reference) {
                Ok(d) => {
                    self.fill_detail(d, window, cx);
                    self.open_detail_dialog(window, cx);
                    Ok(())
                }
                Err(e) => {
                    let text = e.to_string();
                    self.error(text.clone(), cx);
                    Err(text)
                }
            },
        }
    }

    fn project(&self) -> Option<&Project> {
        match self.scope {
            Some(Scope::Project(id)) => self.projects.iter().find(|p| p.id == id),
            _ => None,
        }
    }

    /// The project that the open dialog changes: the project of the menu, else the project of the board.
    fn edited_project(&self) -> Option<&Project> {
        match &self.project_edit_key {
            Some(key) => self.projects.iter().find(|p| p.key == *key),
            None => self.project(),
        }
    }

    fn selected(&self) -> Option<&Task> {
        self.columns[self.cursor.0].get(self.cursor.1)
    }

    /// Runs a human write, then skips its own events in the notification feed.
    fn try_write<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Service) -> Result<T, kartaro_core::Error>,
    ) -> Result<T, kartaro_core::Error> {
        // Handle the changes of other processes first. Else the sound reset after the write
        // hides them, and their sounds are lost.
        if self.batch.is_none() {
            self.poll(cx);
        }
        let res = f(&mut self.svc);
        // A batch operation reloads one time at its end.
        if self.batch.is_none() {
            self.reload_changed(cx);
            self.reset_sound_state();
        }
        res
    }

    /// Runs many writes as one batch operation: one reload at the end, and one Undo for all.
    fn batch<F>(&mut self, cx: &mut Context<Self>, f: F)
    where
        F: FnOnce(&mut Self, &mut Context<Self>),
    {
        let id = self.next_batch;
        self.next_batch += 1;
        self.batch = Some(id);
        f(self, cx);
        self.batch = None;
        self.reload_changed(cx);
        self.reset_sound_state();
    }

    /// Like `try_write`, but shows an error toast. Returns `true` when the write succeeds.
    fn write<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Service) -> Result<T, kartaro_core::Error>,
    ) -> bool {
        match self.try_write(cx, f) {
            Ok(_) => true,
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// Creates the card of the "New card" dialog, selects it and closes the dialog.
    fn create_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = &self.new_card else { return };
        // A subtask goes in the project of its parent (P-30).
        let parent_key = n.parent.as_deref().and_then(|p| p.split_once('#')).map(|(key, _)| key.to_string());
        let Some(key) = parent_key.or_else(|| self.project().map(|p| p.key.clone())) else {
            return self.error("select a project first", cx);
        };
        let title = self.title_input.read(cx).value().trim().to_string();
        let new = NewTask {
            title,
            description: self.description.read(cx).value().to_string(),
            tags: list_value(&self.tags_input, cx),
            priority: n.priority,
            status: Some(n.status),
            waits_on: list_value(&self.waits_input, cx),
            human: n.human,
            steps: Vec::new(),
            parent: n.parent.clone(),
        };
        let error = if new.title.is_empty() {
            Some("Enter a title.".to_string())
        } else {
            match self.try_write(cx, |svc| svc.create_task(&Actor::Human, &key, new)) {
                Ok(t) => {
                    let col = t.status.index();
                    if let Some(row) = self.columns[col].iter().position(|c| c.id == t.id) {
                        self.select(col, row, window, cx);
                    }
                    window.close_dialog(cx);
                    None
                }
                Err(e) => Some(e.to_string()),
            }
        };
        if let Some(n) = &mut self.new_card {
            n.error = error.map(Into::into);
        }
        cx.notify();
    }

    fn update_selected(&mut self, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return false };
        self.update_human(&reference, up, cx)
    }

    /// Applies a human field change to a task and records it for Undo.
    fn update_human(&mut self, reference: &str, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let before = self.svc.task(reference).ok();
        let retry = up.clone();
        let result = self.try_write(cx, |svc| svc.update_task(&Actor::Human, reference, retry));
        self.record_human(before, result, up, cx)
    }

    /// Adds or removes one tag on a card in one transaction. An edit of the tags of an agent that
    /// starts at the same time is not lost. Undo reverts the tags.
    fn toggle_tag_human(&mut self, reference: &str, tag: &str, on: bool, cx: &mut Context<Self>) -> bool {
        let before = self.svc.task(reference).ok();
        let result = self.try_write(cx, |svc| svc.toggle_tag(&Actor::Human, reference, tag, on));
        let up = result
            .as_ref()
            .map_or(TaskUpdate::default(), |after| TaskUpdate { tags: Some(after.tags.clone()), ..Default::default() });
        self.record_human(before, result, up, cx)
    }

    /// Shows the error of a failed write. A successful write adds an entry to the Undo stack
    /// for the fields that changed (`up`).
    fn record_human(
        &mut self,
        before: Option<Task>,
        result: Result<Task, kartaro_core::Error>,
        up: TaskUpdate,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(after) => {
                if let Some(before) = before
                    && let Some(mut undo) = edit_undo(&before, &after, &up)
                {
                    undo.batch = self.batch;
                    self.undo_stack.push_back(undo);
                }
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// The column and row of the task `reference` on the board, when it is visible.
    fn find_card(&self, reference: &str) -> Option<(usize, usize)> {
        self.columns
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.iter().position(|t| t.reference == reference).map(|r| (c, r)))
    }

    /// Reverts the last human change when the task did not change since. The changes of one batch
    /// operation revert together; an entry of a task that changed since does not run.
    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.undo_stack.pop_back() else {
            return self.error("Nothing to undo", cx);
        };
        let mut entries = vec![last];
        let (first_ref, verb) = (entries[0].reference.clone(), entries[0].verb);
        if let Some(id) = entries[0].batch {
            while self.undo_stack.back().is_some_and(|e| e.batch == Some(id)) {
                entries.push(self.undo_stack.pop_back().unwrap());
            }
        }
        let total = entries.len();
        entries.retain(|e| matches!(self.svc.task(&e.reference), Ok(t) if matches_update(&t, &e.after)));
        let Some(entry) = entries.first().cloned() else {
            return match self.svc.task(&first_ref) {
                Err(_) => self.error(format!("{first_ref} does not exist; nothing to undo"), cx),
                Ok(_) => self.error(format!("{first_ref} {verb} since; nothing to undo"), cx),
            };
        };
        let result = self.try_write(cx, |svc| {
            for e in &entries {
                svc.update_task(&Actor::Human, &e.reference, e.revert.clone())?;
            }
            Ok(())
        });
        if let Err(e) = result {
            return self.error(e.to_string(), cx);
        }
        // One card keeps the old messages. Many cards show a count; a card that changed since does not run.
        let skipped = total - entries.len();
        let skipped = match skipped {
            0 => String::new(),
            1 => " (1 card changed since)".to_string(),
            n => format!(" ({n} cards changed since)"),
        };
        if entries.len() == 1 {
            match entry.status {
                Some(label) => self.notice(format!("Moved back {} to {label}", entry.reference), cx),
                None => self.notice(format!("Restored {}", entry.reference), cx),
            }
        } else {
            match entry.status {
                Some(label) => self.notice(format!("Moved back {} cards to {label}{skipped}", entries.len()), cx),
                None => self.notice(format!("Restored {} cards{skipped}", entries.len()), cx),
            }
        }
        if let Some((col, row)) = self.find_card(&entry.reference) {
            self.select(col, row, window, cx);
        }
    }

    /// Saves the fields of the open task that changed. A field that did not change is not sent,
    /// so a change of an agent in that field stays.
    fn save_detail(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(base) = self.detail_baseline.clone() else { return false };
        let title = self.title_input.read(cx).value().to_string();
        let tags = list_value(&self.tags_input, cx);
        let waits = list_value(&self.waits_input, cx);
        let parent = self.parent_input.read(cx).value().trim().to_string();
        let description = self.description.read(cx).value().to_string();
        let up = TaskUpdate {
            parent: (base.parent != parent).then(|| Some(parent).filter(|p| !p.is_empty())),
            title: (base.title != title).then_some(title),
            description: (base.description != description).then_some(description),
            tags: (split_list(&base.tags) != tags).then_some(tags),
            waits_on: (split_list(&base.waits) != waits).then_some(waits),
            steps: (base.steps != self.steps).then_some(self.steps.clone()),
            ..Default::default()
        };
        if up.is_empty() {
            return true;
        }
        if !self.update_selected(up, cx) {
            return false;
        }
        self.detail_baseline = Some(self.baseline_from_fields(cx));
        true
    }

    fn delete_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_delete {
            self.confirm_delete = true;
            return cx.notify();
        }
        self.confirm_delete = false;
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        if self.write(cx, |svc| svc.delete_task(&Actor::Human, &reference)) {
            window.close_dialog(cx);
        }
    }

    /// The cards that "Archive N cards" moves (G-92): in a project view all Done tasks of the
    /// project, in other views the cards of the Done column.
    pub(super) fn done_references(&self) -> Vec<String> {
        match self.scope {
            Some(Scope::Project(id)) => self.svc.list_tasks(Some(id), "status:done", None).unwrap_or_default(),
            _ => self.columns[Status::Done.index()].clone(),
        }
        .into_iter()
        .map(|t| t.reference)
        .collect()
    }

    /// Moves the cards of `done_references` to Archived (G-58, G-92).
    pub(super) fn archive_done(&mut self, cx: &mut Context<Self>) {
        let references = self.done_references();
        if references.is_empty() {
            return;
        }
        self.batch(cx, |this, cx| {
            for reference in references {
                this.move_task_record(&reference, Status::Archived, cx, |svc| {
                    svc.place_task(&reference, Status::Archived, None)
                });
            }
        });
    }

    /// Deletes the visible cards of Archived (G-58).
    pub(super) fn delete_archived_cards(&mut self, cx: &mut Context<Self>) {
        let references: Vec<String> =
            self.columns[Status::Archived.index()].iter().map(|t| t.reference.clone()).collect();
        if references.is_empty() {
            return;
        }
        self.batch(cx, |this, cx| {
            for reference in references {
                this.write(cx, |svc| svc.delete_task(&Actor::Human, &reference));
            }
        });
    }

    /// Deletes all archived cards of the project of the view (G-92).
    pub(super) fn delete_all_archived(&mut self, cx: &mut Context<Self>) {
        if let Some(Scope::Project(id)) = self.scope {
            self.write(cx, |svc| svc.delete_archived(&Actor::Human, id));
        }
    }

    /// Opens the folder dialog and links the git remote of that folder to the project.
    fn pick_repo_folder(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        self.pick_folder(cx, move |this, dir, cx| this.link_repo_folder(&key, &dir, cx));
    }

    /// Opens the folder dialog of the system and calls `done` with the folder.
    fn pick_folder(
        &mut self,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Link repository".into()),
        };
        let rx = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(picked) = rx.await else { return };
            let _ = this.update(cx, |this, cx| match picked {
                Ok(paths) => {
                    if let Some(dir) = paths.and_then(|p| p.into_iter().next()) {
                        done(this, dir, cx);
                    }
                }
                Err(e) => this.error(format!("cannot open the folder dialog: {e}"), cx),
            });
        })
        .detach();
    }

    fn link_repo_folder(&mut self, key: &str, dir: &Path, cx: &mut Context<Self>) {
        match repo::identities(dir).into_iter().next() {
            Some(id) => {
                self.write(cx, |svc| svc.link_repo(key, &id, Some(dir)));
            }
            None => self.error(format!("cannot read the folder {}", dir.display()), cx),
        }
    }

    /// Moves project `key` before `before`, or to the end (`None`). A drop of a project that is above
    /// its target puts the project after the target, so the drop moves it down one row.
    fn reorder_project(&mut self, key: &str, before: Option<&str>, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.projects.iter().map(|p| p.key.clone()).collect();
        let from = keys.iter().position(|k| *k == key);
        let to = before.and_then(|target| keys.iter().position(|k| *k == target));
        let before = match (from, to) {
            (Some(from), Some(to)) if from < to => keys.get(to + 1).cloned(),
            _ => before.map(str::to_string),
        };
        self.write(cx, |svc| svc.reorder_project(key, before.as_deref()));
    }

    /// Moves a task to `status`. With `before`, the task goes above that row of the column.
    fn move_task(&mut self, reference: &str, status: Status, before: Option<usize>, cx: &mut Context<Self>) {
        let anchor = match before {
            Some(row) => match self.svc.task(reference).ok().map(|t| t.project_id) {
                Some(project) => match anchor_before(&self.columns[status.index()], reference, project, row) {
                    Ok(anchor) => anchor,
                    Err(()) => return,
                },
                None => None,
            },
            None => None,
        };
        let moved = if before.is_some() {
            self.move_task_record(reference, status, cx, |svc| svc.place_task(reference, status, anchor.as_deref()))
        } else {
            self.move_task_to(reference, status, None, cx)
        };
        if moved && let Some(row) = self.columns[status.index()].iter().position(|t| t.reference == reference) {
            self.cursor = (status.index(), row);
        }
    }

    /// Approves a review task: moves it to Done and closes the task dialog (G-31).
    /// The dialog stays open when the move fails.
    fn approve_task(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_task_to(reference, Status::Done, None, cx) {
            window.close_dialog(cx);
        }
    }

    /// Adds the review comment and moves the task to Todo in one write (G-31). It needs a comment,
    /// or a line note of the human since the task entered review (G-81).
    fn request_changes(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let comment = self.reply.read(cx).value().trim().to_string();
        if comment.is_empty() && !self.has_review_note() {
            self.error("Enter a comment or add a line note, then select Request changes.", cx);
            self.reply.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let comment = (!comment.is_empty()).then_some(comment);
        let up = TaskUpdate { status: Some(Status::Todo), comment, ..Default::default() };
        if self.move_task_with(reference, up, cx) {
            self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.reply.update(cx, |s, cx| s.focus(window, cx));
    }

    /// `true` when the open task has a line note of the human since it entered its status.
    fn has_review_note(&self) -> bool {
        self.detail.as_ref().is_some_and(|d| {
            d.comment_list
                .iter()
                .any(|c| c.note.is_some() && c.author_kind == HUMAN && c.created_at >= d.task.status_at)
        })
    }

    /// Opens the review dialog and puts the focus in the comment box.
    fn request_changes_from_card(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_reference(reference, window, cx).is_ok() && self.discard.is_none() {
            self.reply.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// Moves a task to `status` at `position` (the end of the column when `None`) and records Undo.
    fn move_task_to(&mut self, reference: &str, status: Status, position: Option<f64>, cx: &mut Context<Self>) -> bool {
        let up = TaskUpdate { status: Some(status), position, ..Default::default() };
        self.move_task_with(reference, up, cx)
    }

    /// Moves a task with `up` and records Undo for the change of status or position.
    fn move_task_with(&mut self, reference: &str, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let status = up.status.unwrap_or(Status::Todo);
        self.move_task_record(reference, status, cx, |svc| svc.update_task(&Actor::Human, reference, up))
    }

    fn move_task_record(
        &mut self,
        reference: &str,
        status: Status,
        cx: &mut Context<Self>,
        write: impl FnOnce(&mut Service) -> Result<Task, kartaro_core::Error>,
    ) -> bool {
        let r = reference.to_string();
        let previous = self.svc.task(reference).ok();
        let from_review = previous.as_ref().is_some_and(|b| b.status == Status::Review);
        let ok = self.write(cx, write);
        if ok
            && let (Some(before), Ok(after)) = (previous, self.svc.task(reference))
            && (before.status != after.status || before.position != after.position)
        {
            self.undo_stack.push_back(UndoEntry {
                reference: r,
                revert: TaskUpdate {
                    status: Some(before.status),
                    position: Some(before.position),
                    ..Default::default()
                },
                after: TaskUpdate { status: Some(after.status), position: Some(after.position), ..Default::default() },
                verb: "moved",
                status: Some(before.status.label()),
                batch: self.batch,
            });
        }
        if ok && from_review && status != Status::Review && self.review_count() == Some(0) {
            self.celebrate(cx);
        }
        ok
    }

    /// Loads the selected task into the task fields. Returns `false` when no task is selected or on an error.
    fn load_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(reference) = self.selected().map(|t| t.reference.clone()) else { return false };
        let ok = match self.svc.task_detail(&reference) {
            Ok(d) => {
                self.fill_detail(d, window, cx);
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        };
        cx.notify();
        ok
    }

    /// The view for `[gui] last_view`: `project:<key>`, `waiting`, `my-tasks` or `view:<name>` (G-39, G-85).
    fn last_view(&self) -> String {
        match self.scope {
            Some(Scope::Project(id)) => match self.projects.iter().find(|p| p.id == id) {
                Some(p) => format!("project:{}", p.key),
                None => String::new(),
            },
            Some(Scope::Inbox) => "waiting".to_string(),
            Some(Scope::MyTasks) => "my-tasks".to_string(),
            Some(Scope::View(i)) => {
                self.config.gui.views.get(i).map(|v| format!("view:{}", v.name)).unwrap_or_default()
            }
            None => String::new(),
        }
    }

    /// Restores the view of the last run after the first frame (G-39).
    fn restore_view(&mut self, view: &str, cx: &mut Context<Self>) {
        match view {
            "waiting" => self.scope = Some(Scope::Inbox),
            "my-tasks" => self.scope = Some(Scope::MyTasks),
            other => {
                if let Some(key) = other.strip_prefix("project:")
                    && let Some(id) = self.projects.iter().find(|p| p.key == key).map(|p| p.id)
                {
                    self.scope = Some(Scope::Project(id));
                }
                if let Some(name) = other.strip_prefix("view:")
                    && let Some(i) = self.config.gui.views.iter().position(|v| v.name == name)
                {
                    self.scope = Some(Scope::View(i));
                }
            }
        }
        self.reload(cx);
        cx.notify();
    }

    /// Saves the window bounds and the last view in `config.toml` (G-39).
    pub(crate) fn save_window_state(&mut self, bounds: Option<Bounds<Pixels>>) {
        if let Some(b) = bounds {
            self.config.gui.window_x = Some(f32::from(b.origin.x));
            self.config.gui.window_y = Some(f32::from(b.origin.y));
            self.config.gui.window_width = Some(f32::from(b.size.width));
            self.config.gui.window_height = Some(f32::from(b.size.height));
        }
        let view = self.last_view();
        if !view.is_empty() {
            self.config.gui.last_view = Some(view);
        }
        if let Err(e) = config::save(&db::home_dir(), &self.config) {
            eprintln!("kartaro: cannot save the window state: {e}");
        }
    }

    /// Puts the task and its activity in the task dialog fields.
    fn fill_detail(&mut self, d: TaskDetail, window: &mut Window, cx: &mut Context<Self>) {
        let tags = d.task.tags.join(", ");
        let waits = d.task.waits_on.join(", ");
        let parent = d.task.parent.clone().unwrap_or_default();
        let baseline = detail::DetailBaseline {
            parent: parent.clone(),
            title: d.task.title.clone(),
            description: d.task.description.clone(),
            tags: tags.clone(),
            waits: waits.clone(),
            steps: d.task.steps.clone(),
        };
        let desc_preview = !d.task.description.trim().is_empty();
        self.title_input.update(cx, |s, cx| s.set_value(d.task.title.clone(), window, cx));
        self.tags_input.update(cx, |s, cx| s.set_value(tags, window, cx));
        self.waits_input.update(cx, |s, cx| s.set_value(waits, window, cx));
        self.parent_input.update(cx, |s, cx| s.set_value(parent, window, cx));
        self.description.update(cx, |s, cx| s.set_value(d.task.description.clone(), window, cx));
        self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        self.step_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.steps = d.task.steps.clone();
        // The next render makes a new form with empty fields.
        self.answer_form = None;
        let reference = d.task.reference.clone();
        let id = d.task.id;
        self.detail = Some(Rc::new(d));
        self.detail_baseline = Some(baseline);
        self.sync_code(cx);
        if let Err(e) = self.svc.mark_seen(&reference) {
            self.error(e.to_string(), cx);
        }
        self.unread.remove(&id);
        self.discard = None;
        self.new_card = None;
        self.confirm_delete = false;
        self.editing_comment = None;
        self.confirm_delete_comment = None;
        self.desc_preview = desc_preview;
    }

    /// Saves `config.toml`. An error goes to the toast.
    fn save_config(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = config::save(&db::home_dir(), &self.config) {
            self.error(e.to_string(), cx);
        }
    }

    /// Sets the zoom of the interface, in the limits, and saves it in `config.toml` (G-98).
    fn set_zoom(&mut self, percent: u16, cx: &mut Context<Self>) {
        let percent = percent.clamp(*config::ZOOMS.start(), *config::ZOOMS.end());
        if percent == self.config.gui.zoom() {
            return;
        }
        self.config.gui.zoom = percent;
        self.save_config(cx);
        theme::set_zoom(percent, cx);
        set_terminal_prefs(&self.config.gui, cx);
        // The lists of the grouped board keep the height of a card.
        self.lane_scrolls = Self::new_lane_scrolls();
        self.lanes.iter_mut().for_each(Vec::clear);
        self.rebuild_lanes();
        cx.notify();
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.config.gui.zoom() + config::ZOOM_STEP, cx);
    }

    fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.config.gui.zoom() - config::ZOOM_STEP, cx);
    }

    /// Applies a theme and saves it in `config.toml`.
    fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = choice;
        theme::apply(choice, Some(window), cx);
        self.config.gui.theme = choice;
        self.save_config(cx);
        cx.notify();
    }

    /// Sets the format of the menu bar counters, saves the config and changes the item at once.
    /// The function reads no database: it uses the cards and the counters in memory (G-75).
    fn set_menubar_format(&mut self, format: MenuBarFormat, cx: &mut Context<Self>) {
        self.config.gui.menubar_format = format;
        self.save_config(cx);
        self.update_menubar(cx);
        cx.notify();
    }

    /// Sets the menu bar item and the Dock badge from the cards and the counters in memory,
    /// and the terminals that rang the bell (G-88).
    fn update_menubar(&self, cx: &mut Context<Self>) {
        let bells = self.bell_terminals(cx);
        let gui = &self.config.gui;
        let look =
            crate::menubar::Look { format: gui.menubar_format, counters: gui.menubar_counters, badge: gui.dock_badge };
        crate::menubar::update(&self.menu_cards, &self.waiting_counts, &bells, look, cx);
    }

    /// Sets the statuses that wait for the user, saves the config and reloads the board.
    fn set_waiting_statuses(&mut self, clicked: &[usize], cx: &mut Context<Self>) {
        self.config.gui.waiting_statuses = Status::ALL
            .into_iter()
            .enumerate()
            .filter(|(i, _)| clicked.contains(i))
            .map(|(_, status)| status)
            .collect();
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Adds or removes `status` from the statuses that wait for the user (G-56).
    pub(super) fn toggle_waiting_status(&mut self, status: Status, cx: &mut Context<Self>) {
        let mut clicked: Vec<usize> = Status::ALL
            .into_iter()
            .enumerate()
            .filter(|(_, s)| self.config.gui.waiting_statuses.contains(s))
            .map(|(i, _)| i)
            .collect();
        match clicked.iter().position(|i| Status::ALL[*i] == status) {
            Some(pos) => {
                clicked.remove(pos);
            }
            None => clicked.push(status.index()),
        }
        self.set_waiting_statuses(&clicked, cx);
    }

    /// Saves the "My tasks" query in `config.toml` and reloads the board.
    pub(super) fn save_my_tasks_query(&mut self, cx: &mut Context<Self>) {
        self.config.gui.my_tasks_query = self.my_tasks_input.read(cx).value().trim().to_string();
        self.save_config(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Shows the hidden column `status` of the current project and saves `config.toml` (G-30).
    pub(super) fn show_column(&mut self, status: Status, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let mut list = self.config.gui.columns_for(&key);
        add_column(&mut list, status);
        self.save_columns(&key, list, cx);
    }

    /// Saves the visible columns of the project `key` in `config.toml`.
    /// The full default list removes the key, so the project uses the defaults.
    pub(super) fn save_columns(&mut self, key: &str, list: Vec<Status>, cx: &mut Context<Self>) {
        if list.as_slice() == Status::ALL.as_slice() {
            self.config.gui.columns.remove(key);
        } else {
            self.config.gui.columns.insert(key.to_string(), list);
        }
        self.save_config(cx);
        let (visible, _) = self.board_columns();
        if !visible.iter().any(|s| s.index() == self.cursor.0)
            && let Some(status) = visible.first()
        {
            self.cursor.0 = status.index();
            self.cursor.1 = self.cursor.1.min(self.columns[self.cursor.0].len().saturating_sub(1));
        }
        cx.notify();
    }

    /// Saves the global Quick add shortcut in `config.toml` and registers it (G-57).
    /// A shortcut that Carbon cannot register is not saved: the old shortcut stays active.
    pub(super) fn set_quick_add(&mut self, shortcut: Option<String>, cx: &mut Context<Self>) {
        let old = self.config.gui.quick_add_shortcut();
        let new = shortcut.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if !crate::menubar::set_quick_add(new) {
            let _ = crate::menubar::set_quick_add(old.as_deref());
            let text = new.unwrap_or_default();
            self.error(format!("cannot use {text}: another app uses it, or the key is not on the keyboard"), cx);
            return;
        }
        self.config.gui.quick_add_shortcut = shortcut;
        self.save_config(cx);
        cx.notify();
    }

    /// Handles the next key while the Quick add shortcut field waits for the keys (G-57).
    /// Returns `true` when the key belongs to the field.
    pub(super) fn on_shortcut_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        if !self.shortcut_recording {
            return false;
        }
        match keystroke.key.to_ascii_lowercase().as_str() {
            "escape" => {
                self.shortcut_recording = false;
                cx.notify();
            }
            "backspace" | "delete" if !has_shortcut_modifier(&keystroke.modifiers) => {
                self.shortcut_recording = false;
                self.set_quick_add(None, cx);
            }
            _ => {
                if let Some(text) = shortcut_text(keystroke) {
                    self.shortcut_recording = false;
                    self.set_quick_add(Some(text), cx);
                }
            }
        }
        true
    }

    /// Adds `term` to the filter box, or removes it when it is already there, and reloads the board (G-33).
    fn filter_by_term(&mut self, term: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.search.read(cx).value().to_string();
        let next = toggle_filter_term(&current, term);
        if next == current {
            return;
        }
        self.search.update(cx, |s, cx| s.set_value(next, window, cx));
        self.reload(cx);
    }

    fn select(&mut self, col: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A collapsed Done or Archived column opens when the cursor goes into it (G-50).
        if let Some(status) = Status::ALL.iter().find(|s| s.index() == col) {
            self.open_collapsed.remove(status);
        }
        self.cursor = (col, row);
        if let Some(ix) = self.grouped_row(col, row) {
            self.lane_scrolls[col].scroll_to_reveal_item(ix);
        } else {
            self.scrolls[col].scroll_to_item(row, ScrollStrategy::Nearest);
        }
        // In the task dialog, the arrow keys show the newly selected task.
        if self.detail.is_some() && window.has_active_dialog(cx) {
            self.load_detail(window, cx);
        }
        cx.notify();
    }

    /// Adds the text of the reply box as a comment.
    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        let reference = d.task.reference.clone();
        let body = self.reply.read(cx).value().trim().to_string();
        if body.is_empty() {
            return;
        }
        let up = TaskUpdate { comment: Some(body), ..Default::default() };
        if self.write(cx, |svc| svc.update_task(&Actor::Human, &reference, up)) {
            self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    // ---------------------------------------------------------------- actions

    fn on_up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.palette {
            p.selected = p.selected.saturating_sub(1);
            return cx.notify();
        }
        let (c, r) = self.cursor;
        self.select(c, r.saturating_sub(1), window, cx);
    }

    fn on_down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            let n = self.palette_items(cx).len();
            if let Some(p) = &mut self.palette {
                // The rows after `PALETTE_ROWS` are not on the screen.
                p.selected = (p.selected + 1).min(n.saturating_sub(1)).min(palette::PALETTE_ROWS - 1);
            }
            return cx.notify();
        }
        let (c, r) = self.cursor;
        let last = self.columns[c].len().saturating_sub(1);
        self.select(c, (r + 1).min(last), window, cx);
    }

    fn on_side(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let (visible, _) = self.board_columns();
        if visible.is_empty() {
            return;
        }
        let current = visible.iter().position(|s| s.index() == self.cursor.0).unwrap_or(0) as isize;
        let next = (current + step).clamp(0, visible.len() as isize - 1) as usize;
        let c = visible[next].index();
        let r = self.cursor.1.min(self.columns[c].len().saturating_sub(1));
        self.select(c, r, window, cx);
    }

    /// Esc closes the palette or clears the batch selection. The dialogs close themselves on Esc.
    fn on_close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.palette = None;
        } else if !self.selection.is_empty() {
            self.selection.clear();
            self.confirm_delete_selection = false;
        }
        self.board_focus.focus(window, cx);
        cx.notify();
    }

    // ---------------------------------------------------------------- render

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The title: the project mark and name, or the icon of a view in a tinted square (G-78).
        let view_mark = |icon: Icon, color: gpui::Hsla| {
            div()
                .size(px(22.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(color.opacity(0.16))
                .child(icon.xsmall().text_color(color))
                .into_any_element()
        };
        let (mark, title, open): (AnyElement, String, Option<i64>) = match (self.scope, self.project()) {
            (Some(Scope::Inbox), _) => {
                (view_mark(IconName::Inbox.into(), theme::question_color()), "Waiting for me".into(), None)
            }
            (Some(Scope::MyTasks), _) => {
                (view_mark(IconName::User.into(), theme::hex(theme::ACCENT)), "My tasks".into(), None)
            }
            (Some(Scope::View(i)), _) => (
                view_mark(Icon::new(gpui_kit_assets::IconName::Bookmark), theme::hex(theme::ACCENT)),
                self.config.gui.views.get(i).map(|v| v.name.clone()).unwrap_or_default(),
                None,
            ),
            (_, Some(p)) => (sidebar::project_mark(p, 22.).into_any_element(), p.name.clone(), Some(p.open_tasks)),
            (_, None) => (
                view_mark(Icon::new(gpui_kit_assets::IconName::Kanban), cx.theme().muted_foreground),
                "No project".into(),
                None,
            ),
        };
        let can_add = self.project().is_some();
        let selecting = !self.selection.is_empty();
        let query = self.search.read(cx).value().to_string();
        let terms = kartaro_core::filter::terms(&query);
        let count_color = cx.theme().muted_foreground;
        let filter_count: Option<AnyElement> = (!terms.is_empty()).then(|| {
            let filtered: usize = if matches!(self.scope, Some(Scope::Inbox)) {
                self.inbox.len()
            } else {
                self.columns.iter().map(Vec::len).sum()
            };
            let text = format!("{} of {} cards", format_number(filtered), format_number(self.filter_total));
            div().text_xs().text_color(count_color).child(text).into_any_element()
        });
        let suggestion_top = if terms.is_empty() { 34. } else { 64. };
        let empty_search = query.is_empty();
        let search_icon_color = cx.theme().muted_foreground;
        let bubble_border = cx.theme().title_bar;
        let theme = cx.theme();
        // In a small window or at a large zoom, the title and the filter get smaller (G-98). The bar of
        // `TitleBar` is not narrower than its content. An absolute row has no effect on that width.
        let row = h_flex()
            .absolute()
            .inset_0()
            .gap_2()
            .child(mark)
            .child(div().min_w_0().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(open.map(|n| {
                div()
                    .id("open-count")
                    .tooltip(tooltip_text("Open cards"))
                    .child(count_pill(n.max(0) as usize, theme.muted_foreground))
            }))
            .child(div().flex_1())
            .when(!selecting, |d| {
                d.child(
                    div()
                        .relative()
                        .w(px(300.))
                        .min_w(px(90.))
                        .child(
                            Input::new(&self.search)
                                .small()
                                .rounded(px(8.))
                                .prefix(Icon::new(IconName::Search).xsmall().text_color(search_icon_color))
                                .when(empty_search, |i| i.suffix(Kbd::label("/")))
                                .cleanable(true),
                        )
                        .children(
                            self.suggestions.as_ref().map(|s| deferred(self.render_suggestions(s, suggestion_top, cx))),
                        ),
                )
                .children(filter_count)
                .child(self.render_views_menu(cx))
                // The feed has no columns, so it has no lanes.
                .when(!matches!(self.scope, Some(Scope::Inbox)), |d| d.child(self.render_group_menu(cx)))
                .when(can_add, |d| {
                    d.child(
                        Button::new("new-card")
                            .icon(IconName::Plus)
                            .label("New card")
                            .primary()
                            .small()
                            .tooltip("New card")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_new_card(Status::Todo, None, window, cx)),
                            ),
                    )
                })
            })
            .when(selecting, |d| d.child(self.render_selection_bar(cx)))
            .children(self.project().map(|p| {
                let key = p.key.clone();
                let paused = p.paused;
                Button::new("pause-agents")
                    .icon(if paused { IconName::Play } else { IconName::Pause })
                    .ghost()
                    .small()
                    .tooltip(if paused { "Resume agents" } else { "Pause agents" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let key = key.clone();
                        this.write(cx, |svc| svc.set_paused(&Actor::Human, &key, !paused));
                    }))
            }))
            .child(
                Button::new("commands")
                    .ghost()
                    .small()
                    .child(Kbd::label(if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" }))
                    .tooltip("Command palette")
                    .on_click(cx.listener(|this, _, window, cx| this.open_palette("", window, cx))),
            )
            .child({
                // The bell has a bubble with the count of unread activity (G-78).
                let unread = self.unread_activity();
                div()
                    .relative()
                    .child(
                        Button::new("activity")
                            .icon(IconName::Bell)
                            .ghost()
                            .small()
                            .tooltip("Activity")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_activity(cx))),
                    )
                    .when(unread > 0, |d| {
                        let accent = theme::hex(theme::ACCENT);
                        d.child(
                            div()
                                .absolute()
                                .top(px(-3.))
                                .right(px(-3.))
                                .min_w(px(15.))
                                .h(px(15.))
                                .px(px(3.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(accent)
                                .border_1()
                                .border_color(bubble_border)
                                .text_size(px(9.))
                                .line_height(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(gpui::white())
                                .child(if unread > 99 { "99+".to_string() } else { unread.to_string() }),
                        )
                    })
            });
        title_bar().pl(px(14.)).pr(px(10.)).child(div().relative().flex_1().h_full().child(row))
    }

    // ------------------------------------------------------------- suggestions

    /// Recomputes the filter suggestions for the text and the caret (G-35).
    fn update_suggestions(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let state = self.search.read(cx);
            (state.value().to_string(), state.cursor())
        };
        let updated = suggestion_prefix(&text, caret).and_then(|(prefix, typed)| {
            let all = self.suggestion_values(&prefix)?;
            let typed_lower = typed.to_ascii_lowercase();
            let values: Vec<String> =
                all.into_iter().filter(|v| v.to_ascii_lowercase().starts_with(&typed_lower)).take(8).collect();
            (!values.is_empty()).then_some(Suggestions { prefix, typed, values, selected: 0 })
        });
        if self.suggestions != updated {
            self.suggestions = updated;
            cx.notify();
        }
    }

    fn clear_suggestions(&mut self, cx: &mut Context<Self>) {
        if self.suggestions.take().is_some() {
            cx.notify();
        }
    }

    /// The values for a suggestion prefix. `None` = no suggestions for the prefix.
    fn suggestion_values(&self, prefix: &str) -> Option<Vec<String>> {
        match prefix {
            "tag" => self.svc.tags(self.suggestion_project_id()).ok(),
            "owner" => self.svc.owners(self.suggestion_project_id()).ok(),
            "project" => self.svc.list_projects().ok().map(|ps| ps.into_iter().map(|p| p.key).collect()),
            "status" => Some(Status::ALL.iter().map(|s| s.as_str().to_string()).collect()),
            "priority" => Some(vec!["P0".into(), "P1".into(), "P2".into(), "P3".into()]),
            "is" => Some(vec!["waiting".into(), "human".into(), "open".into(), "finished".into()]),
            "has" | "no" => {
                Some(vec!["deps".into(), "owner".into(), "priority".into(), "tags".into(), "description".into()])
            }
            "sort" if self.project().is_none() => {
                Some(vec!["updated".into(), "created".into(), "priority".into(), "id".into()])
            }
            _ => None,
        }
    }

    /// The project of the tag and owner suggestions. `None` = all visible projects.
    fn suggestion_project_id(&self) -> Option<i64> {
        self.project().map(|p| p.id)
    }

    /// Handles a key of the suggestion list. Returns `true` when the key is used here.
    fn on_autocomplete_key(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.search.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(s) = self.suggestions.clone() else {
            return false;
        };
        match key {
            "up" => {
                let selected = (s.selected + s.values.len() - 1) % s.values.len();
                self.suggestions = Some(Suggestions { selected, ..s });
                cx.notify();
                true
            }
            "down" => {
                let selected = (s.selected + 1) % s.values.len();
                self.suggestions = Some(Suggestions { selected, ..s });
                cx.notify();
                true
            }
            "tab" | "enter" => {
                self.complete_value(s.selected, window, cx);
                true
            }
            "escape" => {
                self.suggestions = None;
                cx.notify();
                true
            }
            "move" => {
                self.suggestions = None;
                cx.notify();
                false
            }
            _ => false,
        }
    }

    /// Replaces the typed part of the filter term with the value `index` and a space.
    fn complete_value(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.suggestions.clone() else { return };
        let Some(value) = s.values.get(index).cloned() else { return };
        let (text, caret) = {
            let state = self.search.read(cx);
            (state.value().to_string(), state.cursor())
        };
        let start = caret.saturating_sub(s.typed.len());
        let mut end = caret;
        if let Some(ch) = text[end..].chars().next()
            && ch.is_whitespace()
        {
            end += ch.len_utf8();
        }
        let replacement = format!("{value} ");
        self.search.update(cx, |state, cx| {
            state.set_selected_range(start..end, cx);
            state.replace(replacement, window, cx);
        });
        self.suggestions = None;
        self.reload(cx);
        cx.notify();
    }

    fn render_suggestions(&self, s: &Suggestions, top: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let mut list = v_flex()
            .absolute()
            .top(px(top))
            .left_0()
            .right_0()
            .p_1()
            .gap_1()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::lifted_shadow(cx));
        for (i, value) in s.values.iter().enumerate() {
            let active = i == s.selected;
            list = list.child(
                h_flex()
                    .id(("suggestion", i))
                    .h(px(28.))
                    .px_2()
                    .rounded(theme.radius)
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme.accent))
                    .hover(|d| d.bg(theme.accent))
                    .child(div().flex_1().truncate().child(format!("{}:{value}", s.prefix)))
                    .on_click(cx.listener(move |this, _, window, cx| this.complete_value(i, window, cx))),
            );
        }
        list
    }

    /// The row of filter terms under the header (G-36). `None` when the filter has no terms.
    fn render_filter_chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.search.read(cx).value().to_string();
        let terms = kartaro_core::filter::terms(&text);
        if terms.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let mut row = h_flex()
            .w_full()
            .justify_end()
            .items_center()
            .flex_wrap()
            .gap_1()
            .px(px(12.))
            .pb(px(6.))
            .child(div().text_xs().text_color(theme.muted_foreground).child("Filter:"));
        let accent = theme::hex(theme::ACCENT);
        for (i, term) in terms.into_iter().enumerate() {
            row = row.child(
                h_flex()
                    .gap_0p5()
                    .items_center()
                    .pl_2()
                    .pr_0p5()
                    .rounded_full()
                    .bg(accent.opacity(0.12))
                    .border_1()
                    .border_color(accent.opacity(0.3))
                    .text_xs()
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(term))
                    .child(
                        Button::new(("remove-term", i))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove this term")
                            .on_click(cx.listener(move |this, _, window, cx| this.remove_filter_term(i, window, cx))),
                    ),
            );
        }
        Some(row.into_any_element())
    }

    fn remove_filter_term(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().to_string();
        let mut terms = kartaro_core::filter::terms(&text);
        if index >= terms.len() {
            return;
        }
        terms.remove(index);
        let next = terms.join(" ");
        self.search.update(cx, |s, cx| s.set_value(next, window, cx));
        self.update_suggestions(cx);
        self.reload(cx);
        cx.notify();
    }

    /// Clears the search box and shows the full board again (G-36).
    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.suggestions = None;
        self.reload(cx);
        cx.notify();
    }

    fn render_toast(&self, message: (SharedString, bool), cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (text, error) = message;
        // An error shows the warning icon. Information shows the info icon in the accent color (G-68).
        let (icon, color) = match error {
            true => (IconName::TriangleAlert, theme.danger),
            false => (IconName::Info, theme::hex(theme::ACCENT)),
        };
        // The icon is in a circle of its color (G-78).
        let icon = div()
            .size(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(color.opacity(0.16))
            .child(Icon::new(icon).small().text_color(color));
        div().absolute().bottom(px(16.)).right(px(16.)).child(
            h_flex()
                .max_w(px(440.))
                .gap_2p5()
                .pl_2()
                .pr_1()
                .py_2()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow(theme::lifted_shadow(cx))
                .text_sm()
                .child(icon)
                .child(div().flex_1().child(text))
                .child(Button::new("toast-close").icon(IconName::Close).ghost().xsmall().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.message = None;
                        cx.notify();
                    },
                ))),
        )
    }
    /// The scroll bench: runs after each frame. It moves the scroll of the first column and asks for a new frame.
    fn bench_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut bench) = self.bench.take() else { return };
        if self.group_by == GroupBy::None {
            self.scrolls[0].0.borrow().base_handle.set_offset(point(px(0.), px(bench.offset)));
        } else {
            self.lane_scrolls[0].set_offset_from_scrollbar(point(px(0.), px(-bench.offset)));
        }
        if !bench.frame() {
            bench.print(window.refresh_interval(cx));
            return;
        }
        self.bench = Some(bench);
        cx.notify();
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.bench_step(window, cx));
            }
        });
    }
}

impl Render for KartaroApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_started = Instant::now();
        if let Some(started) = self.started.take() {
            eprintln!("kartaro: first frame after {:?}", started.elapsed());
            window.on_next_frame(move |_, _| {
                eprintln!("kartaro: first frame drawn after {} ms", started.elapsed().as_millis())
            });
        }
        // One bench for each run of the GUI: a render does not start the bench again.
        if self.bench_scroll && self.bench.is_none() {
            self.bench = Some(Bench {
                started: render_started,
                last: None,
                intervals: Vec::new(),
                renders: Vec::new(),
                offset: 0.,
            });
            let this = cx.entity().downgrade();
            window.on_next_frame(move |window, cx| {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |this, cx| this.bench_step(window, cx));
                }
            });
        }
        let sidebar = self.render_sidebar(cx);
        // An open terminal takes the place of the board (G-87).
        let main = match self.render_terminal_main(cx) {
            Some(terminal) => terminal,
            None => {
                let header = self.render_header(cx);
                let chips = self.render_filter_chips(cx);
                let board = self.render_board(window, cx);
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(header)
                    .children(chips)
                    .child(h_flex().flex_1().min_h_0().child(board))
                    .into_any_element()
            }
        };
        let palette = self.palette.as_ref().map(|p| self.render_palette(p, cx));
        let toast = self.message.clone().map(|m| self.render_toast(m, cx));
        let celebration = self.celebration_start.map(|_| self.render_celebration(cx));
        let theme = cx.theme();

        let root = h_flex()
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.request_quit(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_in(cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_out(cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.set_zoom(100, cx)))
            .on_action(cx.listener(|_, _: &Screenshot, window, _| screenshot_to_folder(window)))
            .on_action(cx.listener(|this, _: &Palette, window, cx| this.open_palette("", window, cx)))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .child(sidebar)
            .child(main)
            .children(palette)
            .children(self.activity_open.then(|| {
                // A click outside the panel closes it (G-54). The panel stops the propagation.
                div()
                    .id("activity-backdrop")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_activity(cx)))
            }))
            .children(self.activity_open.then(|| self.render_activity_panel(cx)))
            .children(toast)
            .children(celebration);
        if let Some(bench) = &mut self.bench {
            bench.renders.push(ms(render_started.elapsed()));
        }
        root
    }
}

/// Saves a PNG of the window. Builds without the `screenshot` feature return an error.
fn save_screenshot(window: &Window, path: &Path) -> anyhow::Result<()> {
    #[cfg(feature = "screenshot")]
    {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        window.render_to_image()?.save(path)?;
        Ok(())
    }
    #[cfg(not(feature = "screenshot"))]
    {
        let _ = (window, path);
        anyhow::bail!("this build has no screenshot support; build with `--features screenshot` (make shot)")
    }
}

/// cmd-shift-s: saves a PNG to `screenshots/` in the current directory and shows a notification.
fn screenshot_to_folder(window: &Window) {
    let path = Path::new("screenshots").join(format!("kartaro-{}.png", now()));
    match save_screenshot(window, &path) {
        Ok(()) => notify::send("Screenshot saved".into(), path.display().to_string()),
        Err(e) => notify::send("Screenshot failed".into(), e.to_string()),
    }
}

/// The comma-separated values of an input, trimmed, without empty values.
fn list_value(input: &Entity<InputState>, cx: &gpui::App) -> Vec<String> {
    split_list(&input.read(cx).value())
}

/// Splits a comma separated list. Empty items are removed.
fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// `true` when the task has every field value that `up` gives.
fn matches_update(task: &Task, up: &TaskUpdate) -> bool {
    up.status.is_none_or(|v| task.status == v)
        && up.position.is_none_or(|v| task.position == v)
        && up.title.as_ref().is_none_or(|v| &task.title == v)
        && up.description.as_ref().is_none_or(|v| &task.description == v)
        && up.tags.as_ref().is_none_or(|v| &task.tags == v)
        && up.priority.is_none_or(|v| task.priority == v)
        && up.waits_on.as_ref().is_none_or(|v| &task.waits_on == v)
        && up.human.is_none_or(|v| task.human == v)
}

/// The reference of the card before which `reference` goes in `column`. `Err(())` when the
/// drop target is the card itself.
fn anchor_before(column: &[Task], reference: &str, project_id: i64, row: usize) -> Result<Option<String>, ()> {
    if column.get(row).is_some_and(|t| t.reference == reference) {
        return Err(());
    }
    Ok(column
        .iter()
        .skip(row)
        .find(|t| t.reference != reference && t.project_id == project_id)
        .map(|t| t.reference.clone()))
}

/// The Undo entry for a field change from `before` to `after`. `None` when no field changes.
fn edit_undo(before: &Task, after: &Task, up: &TaskUpdate) -> Option<UndoEntry> {
    let mut revert = TaskUpdate::default();
    let mut after_update = TaskUpdate::default();
    if up.title.is_some() && after.title != before.title {
        revert.title = Some(before.title.clone());
        after_update.title = Some(after.title.clone());
    }
    if up.description.is_some() && after.description != before.description {
        revert.description = Some(before.description.clone());
        after_update.description = Some(after.description.clone());
    }
    if up.tags.is_some() && after.tags != before.tags {
        revert.tags = Some(before.tags.clone());
        after_update.tags = Some(after.tags.clone());
    }
    if up.priority.is_some() && after.priority != before.priority {
        revert.priority = Some(before.priority);
        after_update.priority = Some(after.priority);
    }
    if up.waits_on.is_some() && after.waits_on != before.waits_on {
        revert.waits_on = Some(before.waits_on.clone());
        after_update.waits_on = Some(after.waits_on.clone());
    }
    if up.human.is_some() && after.human != before.human {
        revert.human = Some(before.human);
        after_update.human = Some(after.human);
    }
    if after_update.is_empty() {
        return None;
    }
    Some(UndoEntry {
        reference: before.reference.clone(),
        revert,
        after: after_update,
        verb: "changed",
        status: None,
        batch: None,
    })
}

/// A small muted label above a group of fields.
fn section_label(text: &'static str, cx: &gpui::App) -> impl IntoElement + use<> {
    div().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(text)
}

/// A small rounded count, in `color` on a tint of `color` (G-78).
pub(super) fn count_pill(count: usize, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(16.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(count.to_string())
}

/// A round avatar of `size` px: the first letter of an agent name on its color, or the
/// `User` icon on the accent color for the human (G-78).
pub(super) fn avatar(name: &str, size: f32) -> gpui::Div {
    let color = if name == HUMAN { theme::hex(theme::ACCENT) } else { theme::agent_color(name) };
    let base = div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.2))
        .border_1()
        .border_color(color.opacity(0.45))
        .text_color(color);
    if name == HUMAN {
        return base.child(Icon::new(IconName::User).size(px(size * 0.6)));
    }
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    base.text_size(px(size * 0.5)).line_height(px(size)).font_weight(FontWeight::BOLD).child(letter)
}

/// The priority as three bars of signal, in the priority color. P0 is a red square with "!" (G-78).
pub(super) fn priority_bars(priority: u8, cx: &gpui::App) -> AnyElement {
    let color = theme::priority_color(Some(priority), cx);
    if priority == 0 {
        return div()
            .size(px(14.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .bg(color)
            .text_size(px(10.))
            .line_height(px(14.))
            .font_weight(FontWeight::BOLD)
            .text_color(gpui::white())
            .child("!")
            .into_any_element();
    }
    // P1 fills three bars, P2 two and P3 one.
    let filled = 4usize.saturating_sub(priority as usize);
    let off = cx.theme().muted_foreground.opacity(0.3);
    h_flex()
        .flex_none()
        .h(px(14.))
        .items_end()
        .gap(px(1.5))
        .children((0..3).map(|i| {
            div().w(px(3.)).h(px(5. + 3.5 * i as f32)).rounded(px(1.)).bg(if i < filled { color } else { off })
        }))
        .into_any_element()
}

/// Adds `term` to the filter text, or removes it when it is already a term (G-33).
fn toggle_filter_term(filter: &str, term: &str) -> String {
    let mut terms = kartaro_core::filter::terms(filter);
    if terms.iter().any(|t| t == term) {
        terms.retain(|t| t != term);
    } else {
        terms.push(term.to_string());
    }
    terms.join(" ")
}

/// Adds `status` to `list` at its default position: before the first column that comes after it (G-30).
/// A column that is in the list does not move.
fn add_column(list: &mut Vec<Status>, status: Status) {
    if list.contains(&status) {
        return;
    }
    let pos = list.iter().position(|s| s.index() > status.index()).unwrap_or(list.len());
    list.insert(pos, status);
}

/// The owner of a task or the author of a comment: an avatar and the name (G-32, G-78).
/// An agent name has a fixed color from `theme::agent_color`. The human has the accent color.
/// `id` gives the tooltip its element ID (G-42).
pub(super) fn owner_chip(owner: &str, id: impl Into<gpui::ElementId>) -> AnyElement {
    let (color, tooltip) = if owner == HUMAN {
        (theme::hex(theme::ACCENT), "Human".to_string())
    } else {
        (theme::agent_color(owner), format!("Agent: {owner}"))
    };
    h_flex()
        .id(id)
        .flex_none()
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(tooltip_text(tooltip))
        .child(avatar(owner, 16.))
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(color).truncate().child(owner.to_string()))
        .into_any_element()
}

/// The gpui-component tooltip builder for a plain text (G-42).
pub(super) fn tooltip_text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

/// Formats a count with `,` between thousands: `1234` → `1,234` (G-36).
fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The prefix and the typed text when the caret is right after `prefix:` (G-35).
fn suggestion_prefix(text: &str, caret: usize) -> Option<(String, String)> {
    let before = text.get(..caret)?;
    let token = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let (prefix, typed) = token.split_once(':')?;
    if !SUGGESTION_PREFIXES.contains(&prefix) {
        return None;
    }
    Some((prefix.to_string(), typed.to_string()))
}

/// The key of the suggestion list, when it has no modifier (G-35).
fn autocomplete_key(keystroke: &Keystroke) -> Option<&'static str> {
    let m = &keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function {
        return None;
    }
    match keystroke.key.as_str() {
        "up" if !m.shift => Some("up"),
        "down" if !m.shift => Some("down"),
        "tab" if !m.shift => Some("tab"),
        "enter" if !m.shift => Some("enter"),
        "escape" => Some("escape"),
        "left" | "right" => Some("move"),
        _ => None,
    }
}

/// `true` when the modifiers include one that a global shortcut needs (G-57).
fn has_shortcut_modifier(m: &gpui::Modifiers) -> bool {
    m.platform || m.control || m.alt
}

/// The `config.toml` text of a keystroke, for example `cmd-shift-k` (G-57). `None` when the
/// keystroke cannot be a global shortcut.
fn shortcut_text(keystroke: &Keystroke) -> Option<String> {
    let m = &keystroke.modifiers;
    if !has_shortcut_modifier(m) || keystroke.key.is_empty() {
        return None;
    }
    let mut text = String::new();
    for (set, name) in [(m.platform, "cmd-"), (m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-")] {
        if set {
            text.push_str(name);
        }
    }
    text.push_str(&keystroke.key.to_ascii_lowercase());
    crate::menubar::is_valid_shortcut(&text).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn makes_the_text_of_a_shortcut() {
        let key = Keystroke {
            modifiers: gpui::Modifiers { platform: true, shift: true, ..Default::default() },
            key: "k".into(),
            key_char: None,
        };
        assert_eq!(shortcut_text(&key).as_deref(), Some("cmd-shift-k"));
        let plain = Keystroke { key: "k".into(), ..Default::default() };
        assert!(shortcut_text(&plain).is_none());
        let no_key = Keystroke {
            modifiers: gpui::Modifiers { platform: true, ..Default::default() },
            key: String::new(),
            key_char: None,
        };
        assert!(shortcut_text(&no_key).is_none());
    }

    #[test]
    fn formats_counts_with_commas() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1234), "1,234");
        assert_eq!(format_number(6009), "6,009");
        assert_eq!(format_number(1234567), "1,234,567");
    }

    #[test]
    fn suggestion_prefix_at_the_caret() {
        assert_eq!(suggestion_prefix("tag:ap", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:x status:", 13), Some(("status".into(), String::new())));
        assert_eq!(suggestion_prefix("foo ba", 6), None);
        assert_eq!(suggestion_prefix("title:foo", 9), None);
        assert_eq!(suggestion_prefix("tag:ap status:todo", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:ap status:todo", 8), None);
        assert_eq!(suggestion_prefix("", 0), None);
        assert_eq!(suggestion_prefix("tag:ap", 999), None);
        assert_eq!(suggestion_prefix("tag:ap", 2), None);
    }

    #[test]
    fn toggles_filter_terms() {
        assert_eq!(toggle_filter_term("", "tag:ui"), "tag:ui");
        assert_eq!(toggle_filter_term("status:todo", "tag:ui"), "status:todo tag:ui");
        assert_eq!(toggle_filter_term("tag:ui status:todo", "tag:ui"), "status:todo");
        assert_eq!(toggle_filter_term("status:todo tag:ui owner:me", "tag:ui"), "status:todo owner:me");
        assert_eq!(toggle_filter_term("  status:todo   priority:P1 ", "priority:P1"), "status:todo");
        assert_eq!(toggle_filter_term("tag:ui-extra", "tag:ui"), "tag:ui-extra tag:ui");
    }

    fn task() -> Task {
        Task {
            id: 1,
            reference: "api#1".into(),
            project: "api".into(),
            project_id: 1,
            number: 1,
            title: "Old".into(),
            description: "Old description".into(),
            status: Status::Todo,
            position: 1.,
            priority: Some(2),
            human: false,
            owner: None,
            created_by: "human".into(),
            tags: vec!["a".into()],
            waits_on: Vec::new(),
            parent: None,
            children: (0, 0),
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            steps: Vec::new(),
            lease_at: None,
            code_stat: None,
            checked: false,
        }
    }

    #[test]
    fn edit_undo_reverts_only_changed_fields() {
        let before = task();
        let up = TaskUpdate {
            title: Some("New".into()),
            tags: Some(vec!["b".into()]),
            priority: Some(Some(2)),
            ..Default::default()
        };
        let mut after = before.clone();
        after.title = "New".into();
        after.tags = vec!["b".into()];
        let undo = edit_undo(&before, &after, &up).unwrap();
        assert_eq!(undo.revert.title.as_deref(), Some("Old"));
        assert_eq!(undo.revert.tags, Some(vec!["a".into()]));
        assert_eq!(undo.revert.priority, None);
        assert_eq!(undo.revert.description, None);
        assert_eq!(undo.after.title.as_deref(), Some("New"));
        assert_eq!(undo.after.tags, Some(vec!["b".into()]));
        assert!(matches_update(&before, &undo.revert));
        let mut changed = before.clone();
        changed.title = "Other".into();
        assert!(!matches_update(&changed, &undo.after));
        assert!(edit_undo(&before, &before, &TaskUpdate { title: Some("Old".into()), ..Default::default() }).is_none());
    }

    #[test]
    fn edit_undo_uses_normalized_after_values() {
        let mut before = task();
        before.tags = vec!["api".into()];
        let mut after = before.clone();
        after.tags = vec!["api".into(), "ui".into()];
        let up = TaskUpdate { tags: Some(vec!["UI".into(), "api".into()]), ..Default::default() };
        let undo = edit_undo(&before, &after, &up).unwrap();
        assert_eq!(undo.revert.tags, Some(vec!["api".into()]));
        assert_eq!(undo.after.tags, Some(vec!["api".into(), "ui".into()]));
        assert!(matches_update(&before, &undo.revert));
        assert!(matches_update(&after, &undo.after));
    }

    #[test]
    fn drop_anchor_in_same_column_keeps_the_target_before() {
        let mut a = task();
        a.reference = "api#1".into();
        let mut b = task();
        b.reference = "api#2".into();
        let mut c = task();
        c.reference = "api#3".into();
        let column = vec![a, b, c];
        assert_eq!(anchor_before(&column, "api#1", 1, 2), Ok(Some("api#3".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 1), Ok(Some("api#2".into())));
        assert_eq!(anchor_before(&column, "api#3", 1, 0), Ok(Some("api#1".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 0), Err(()));
    }

    #[test]
    fn undo_move_conflict_checks_status_and_position() {
        let before = task();
        let after = TaskUpdate { status: Some(Status::Doing), position: Some(2.), ..Default::default() };
        let revert = TaskUpdate { status: Some(Status::Todo), position: Some(1.), ..Default::default() };
        assert!(matches_update(&before, &revert));
        assert!(!matches_update(&before, &after));
        let mut moved = before.clone();
        moved.status = Status::Doing;
        moved.position = 2.;
        assert!(matches_update(&moved, &after));
    }
}

#[cfg(test)]
mod binding_tests {
    /// `KeyBinding::new` panics on a key that it cannot read.
    #[test]
    fn all_bindings_parse() {
        assert!(!super::bindings().is_empty());
    }
}
