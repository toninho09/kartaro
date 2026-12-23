//! The board window: state, data and actions. The views are in the submodules.

mod actions;
mod activity;
mod agent_picker;
mod agents;
// platform-check: allow. Only the menu of the macOS item opens this window.
#[cfg(target_os = "macos")]
pub(crate) mod answer_window;
mod bench;
mod board;
mod code;
mod copy;
mod costs;
mod detail;
mod dialogs;
mod filter_box;
mod floating;
mod header;
mod inbox;
mod memory;
mod merge;
pub(crate) mod palette;
mod plan;
mod prefs;
mod projects;
pub(crate) mod question;
pub(crate) mod quick_add;
mod reload;
mod schedules;
mod selection;
mod settings;
mod sidebar;
mod terminals;
mod undo;
mod views;
mod window_buttons;
mod workflow;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::FontWeight;
use gpui::ListState;
use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, Bounds, ClickEvent, Context, Entity, FocusHandle, KeyBinding, Pixels, ScrollHandle,
    ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window, actions, div,
};
use gpui_component::WindowExt;
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::{ActiveTheme, Icon, IconName, TitleBar, h_flex, v_flex};
use kartaro_core::config::{self, Config, ThemeChoice};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{
    ActivityItem, CardBranch, HUMAN, InboxItem, Project, Service, Status, Step, Task, TaskDetail, TaskState,
    TaskUpdate, db, now,
};

use crate::platform::primary_key;
use crate::theme::px;
use crate::{RunOptions, notify, theme};
use agent_picker::{AgentList, AgentListKey, AgentMenu, AgentPicked, AgentPicker};
use bench::{Bench, ms};
use filter_box::{Suggestions, autocomplete_key};
use palette::PaletteState;
use question::AnswerForm;
use undo::UndoEntry;

actions!(
    kartaro,
    [
        Up, Down, Left, Right, NewCard, Search, MoveCard, OpenDetail, Close, Palette, Inbox, MyTasks, Agents, Quit,
        Screenshot, Help, Undo, SelectCard, ZoomIn, ZoomOut, ZoomReset
    ]
);

/// The shortest time between two reads of the changes of other processes.
const POLL: Duration = Duration::from_millis(50);
/// The longest time between two reads: a lease that expires does not change the database.
const HEARTBEAT: Duration = Duration::from_secs(5);
const SIDEBAR_W: f32 = 220.;
/// The Archived column shows this many cards when its search is empty (G-92).
pub(super) const ARCHIVED_SHOWN: usize = 10;

/// Waits for the changes of the database on its own thread (A-24), so an idle board does not wake the
/// main thread. Each receiver gets one message for a change and for each `HEARTBEAT`.
fn watch_database() -> (async_channel::Receiver<()>, async_channel::Receiver<()>) {
    let ((board, board_rx), (runs, runs_rx)) = (async_channel::bounded(1), async_channel::bounded(1));
    std::thread::spawn(move || {
        let mut open: Option<(Service, kartaro_core::watch::Watch)> = None;
        let mut version = -1;
        while !board.is_closed() {
            if open.is_none() {
                open = Service::open(&db::default_db_path()).or_log("watch.open").map(|svc| {
                    let watch = svc.watch();
                    (svc, watch)
                });
            }
            let seen = open
                .as_mut()
                .and_then(|(svc, watch)| svc.wait_change(watch, version, Some(HEARTBEAT)).or_log("watch.wait"));
            match seen {
                Some(seen) => version = seen,
                // The next turn opens the database again.
                None => {
                    open = None;
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            // A full channel has a message that the receiver did not read yet.
            let _ = board.try_send(());
            let _ = runs.try_send(());
        }
    });
    (board_rx, runs_rx)
}

/// Sets the terminal settings of `config.toml` for all terminals (G-94).
pub fn set_terminal_prefs(gui: &config::GuiConfig, cx: &mut gpui::App) {
    cx.set_global(crate::terminal::TerminalPrefs {
        font_size: gui.terminal_font_size() * theme::zoom(),
        idle: gui.terminal_idle(),
    });
}

pub fn bindings() -> Vec<KeyBinding> {
    // A text field in the board (the search of Archived, G-92) gets its keys, not the shortcuts.
    let board = Some("Board && !Input");
    let plan = Some("Plan && !Input && !Terminal");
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
        KeyBinding::new("a", Agents, board),
        KeyBinding::new(primary_key!("z"), Undo, board),
        KeyBinding::new("x", SelectCard, board),
        KeyBinding::new("?", Help, board),
        KeyBinding::new(primary_key!("/"), Help, None),
        KeyBinding::new("up", Up, plan),
        KeyBinding::new("down", Down, plan),
        KeyBinding::new("left", Left, plan),
        KeyBinding::new("right", Right, plan),
        KeyBinding::new("space", SelectCard, plan),
        KeyBinding::new("enter", OpenDetail, plan),
        KeyBinding::new("?", Help, plan),
        KeyBinding::new("up", Up, Some("Palette")),
        KeyBinding::new("down", Down, Some("Palette")),
        KeyBinding::new("escape", Close, None),
        KeyBinding::new(primary_key!("k"), Palette, None),
        KeyBinding::new(primary_key!("q"), Quit, None),
        // `+` is shift-= on many keyboards, and its own key on others.
        KeyBinding::new(primary_key!("="), ZoomIn, None),
        KeyBinding::new(primary_key!("+"), ZoomIn, None),
        KeyBinding::new(primary_key!("shift-="), ZoomIn, None),
        KeyBinding::new(primary_key!("-"), ZoomOut, None),
        KeyBinding::new(primary_key!("0"), ZoomReset, None),
        // A terminal gets escape, tab and shift-tab: vim and the shells need them (G-87).
        KeyBinding::new("escape", gpui::NoAction, Some("Terminal")),
        // gpui-component binds tab and shift-tab to move the focus. A terminal sends them to
        // the shell, for completion.
        KeyBinding::new("tab", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", gpui::NoAction, Some("Terminal")),
        // A dialog binds enter to its confirm action. The terminal of a task is in a dialog (G-90).
        KeyBinding::new("enter", gpui::NoAction, Some("Terminal")),
        // gpui-component also binds cmd-c. The terminal copies its own selection.
        KeyBinding::new("cmd-c", gpui::NoAction, Some("Terminal")),
        KeyBinding::new(primary_key!("shift-s"), Screenshot, None),
    ];
    // On Linux the shortcuts of the app use ctrl. In a terminal, these keys go to the shell (G-95).
    bindings
        .extend(crate::platform::SHELL_KEYS.iter().map(|key| KeyBinding::new(key, gpui::NoAction, Some("Terminal"))));
    bindings
}

/// Below this width at 100% zoom, the header hides its less important parts.
const NARROW_W: f32 = 1200.;

/// The height of a title bar. It grows with the zoom, but the window buttons need the normal height.
fn title_bar_height() -> gpui::Pixels {
    px(34.).max(gpui::px(34.))
}

/// The title bar of the main area with `content`. On Linux it draws the window buttons, and its close button
/// does the same as the close request of the system (G-95).
fn title_bar(content: impl IntoElement) -> TitleBar {
    TitleBar::new()
        .h(title_bar_height())
        .on_close_window(|_, _, cx| cx.defer(crate::menubar::close_main))
        // On Windows the bar is a caption: the system moves the window on a press and takes the release.
        // A control prevents the default on its press, so the press stops here and the click completes.
        .child(div().flex().flex_1().h_full().min_w_0().items_center().child(content).on_mouse_down(
            gpui::MouseButton::Left,
            |_, window, cx| {
                if window.default_prevented() {
                    cx.stop_propagation();
                }
            },
        ))
        .child(window_buttons::MissingButtons)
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
    /// The agents of all projects (G-110).
    Agents,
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
    /// The scroll of the board to the side.
    board_scroll: ScrollHandle,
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
    /// The "Agents" view (G-110).
    agents_view: agents::AgentsView,
    /// Why the workflow does not start a card yet, by task ID.
    run_waiting: HashMap<i64, String>,
    /// The runs with no sign of work, with the time of the last sign (P-57).
    quiet_runs: HashMap<i64, i64>,
    /// The cards that change the same files (P-59).
    conflicts: kartaro_core::conflicts::Conflicts,
    /// The cards in review that have a branch to merge (P-34).
    review_branches: HashMap<i64, CardBranch>,
    merge_form: Option<merge::MergeForm>,
    /// The memory of the projects (P-43).
    memory_form: memory::MemoryForm,
    /// The open plans (P-35), the goal dialog and the page of a plan.
    plans: Vec<kartaro_core::Plan>,
    /// The revision of each open plan at the last read. A higher revision sends a notification.
    plan_revisions: Option<HashMap<i64, i64>>,
    goal_form: Option<plan::GoalForm>,
    /// The plan that the main area shows in place of the board (G-113).
    plan_page: Option<plan::PlanPage>,
    /// The plans of the project of the board (P-38).
    project_plans: Vec<kartaro_core::PlanProgress>,
    /// The tab "Plans", when it is open.
    plans_view: Option<plan::PlansView>,
    /// The schedules (P-47) and their dialog.
    schedules: schedules::SchedulesView,
    schedule_form: Option<schedules::ScheduleForm>,
    /// The tab "Costs" (P-52).
    costs: costs::CostsView,
    /// The use of the agents of each card, by task ID.
    card_costs: HashMap<i64, kartaro_core::Spent>,
    /// The failed runs of the last reload. `None` before the first reload.
    failed_runs: Option<HashSet<i64>>,
    title_input: Entity<InputState>,
    tags_input: Entity<InputState>,
    /// The agent of the open card (P-41).
    card_picker: Entity<AgentPicker>,
    /// The models and the profiles that the agent CLIs gave (P-44).
    agent_lists: HashMap<AgentListKey, AgentList>,
    /// The defaults of each CLI in Settings → Agents (P-44).
    default_pickers: Vec<(String, Entity<AgentPicker>)>,
    /// The models of the custom agent, separated by commas.
    custom_models_input: Entity<InputState>,
    /// The open card shows its agent.
    detail_agent: bool,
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
    /// The window is narrow for the zoom, so the header shows less (G-98).
    narrow: bool,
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
    /// The user hid the file list of the code panel. Session only (G-122).
    code_files_hidden: bool,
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
    column_action: Option<(dialogs::ColumnAction, usize, Vec<String>)>,
    /// The project that the rename dialog (G-62) or the project settings dialog (G-102) changes.
    project_edit_key: Option<String>,
    /// The page that Settings shows (G-94).
    settings_page: settings::SettingsPage,
    storage: settings::StorageView,
    log: settings::LogView,
    /// Open Settings again after the save of a dialog that the Sidebar page opened (G-94).
    settings_return: bool,
    terminal_font_input: Entity<InputState>,
    terminal_idle_input: Entity<InputState>,
    /// One prompt field per agent of the board for "Copy prompt for" (G-46).
    prompt_inputs: Vec<(String, Entity<InputState>)>,
    /// The fields of the default prompts, in the order of `PromptKind::ALL` (G-112).
    default_prompt_inputs: Vec<Entity<TextareaState>>,
    /// `true` while "Restore all defaults" waits for the confirmation.
    confirm_restore_prompts: bool,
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
    /// expired, by reference (G-88), then the title.
    terminal_tasks: HashMap<String, (Status, bool, String)>,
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
        // The time before this mark is the window and the GPU of GPUI.
        crate::mark("window and GPU");
        // A GUI app opened from the Dock does not get the PATH of the shell (A-17).
        // The read takes about one second, so it runs in the background.
        cx.background_executor().spawn(async { kartaro_core::platform::login_shell_path() }).detach();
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
        let log_search = cx.new(|cx| InputState::new(window, cx).placeholder("Card, operation or text"));
        let terminal_font_input = cx.new(|cx| InputState::new(window, cx).placeholder("13"));
        let terminal_idle_input = cx.new(|cx| InputState::new(window, cx).placeholder("5"));
        let check_command_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example make check"));
        let check_timeout_input = cx.new(|cx| InputState::new(window, cx).placeholder("300"));
        let workflow_form = settings::WorkflowForm::new(window, cx);
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
        let tags_input = cx.new(|cx| InputState::new(window, cx).placeholder("Comma separated"));
        let card_picker = AgentPicker::new(AgentMenu::OrEmpty("By the workflow"), window, cx);
        cx.subscribe_in(&card_picker, window, |this, _, AgentPicked(choice), _, cx| {
            let choice = (!choice.agent.is_empty()).then(|| choice.clone());
            this.update_selected(TaskUpdate { agent: Some(choice), ..Default::default() }, cx);
        })
        .detach();
        let custom_models_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example gpt-6, opus"));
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
            cx.subscribe_in(&log_search, window, |this, _, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    this.watch_log(cx);
                }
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
            narrow: false,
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
            code_files_hidden: false,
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
            board_scroll: ScrollHandle::new(),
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
            agents_view: Default::default(),
            run_waiting: HashMap::new(),
            quiet_runs: HashMap::new(),
            conflicts: HashMap::new(),
            review_branches: HashMap::new(),
            merge_form: None,
            memory_form: memory::MemoryForm::new(window, cx),
            plans: Vec::new(),
            plan_revisions: None,
            goal_form: None,
            plan_page: None,
            project_plans: Vec::new(),
            plans_view: None,
            schedules: Default::default(),
            schedule_form: None,
            costs: Default::default(),
            card_costs: HashMap::new(),
            failed_runs: None,
            title_input,
            tags_input,
            card_picker,
            agent_lists: HashMap::new(),
            default_pickers: Vec::new(),
            custom_models_input,
            detail_agent: false,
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
            storage: settings::StorageView::default(),
            log: settings::LogView::new(log_search),
            settings_return: false,
            terminal_font_input,
            terminal_idle_input,
            prompt_inputs: Vec::new(),
            default_prompt_inputs: Vec::new(),
            confirm_restore_prompts: false,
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
        app.svc.prune_events().or_log("events.prune");
        app.data_version = app.svc.data_version().or_log("read.data_version").unwrap_or(0);
        app.cursor_seq = app.svc.last_seq().or_log("read.last_seq").unwrap_or(0);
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
        let agents = opts.open.as_deref() == Some("agents");
        if let Some(target) = opts.open {
            // The dialogs need the window root, so open them after the first frame.
            cx.defer_in(window, move |this, window, cx| match target.as_str() {
                "settings" => this.open_settings(window, cx),
                "settings-agents" => this.open_settings_agents(window, cx),
                "settings-storage" => {
                    this.settings_page = settings::SettingsPage::Storage;
                    this.open_settings(window, cx);
                }
                "settings-log" => {
                    this.settings_page = settings::SettingsPage::Log;
                    this.open_settings(window, cx);
                }
                "workflow" | "budget" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_project_settings(&key, window, cx);
                        this.settings_page = match target.as_str() {
                            "budget" => settings::SettingsPage::Budget,
                            _ => settings::SettingsPage::Workflow,
                        };
                    }
                }
                "plan" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone()) {
                        this.open_plan_goal(&key, window, cx);
                    }
                }
                "schedules" => this.show_schedules(cx),
                "costs" => this.show_costs(cx),
                "plans" => this.show_plans(None, cx),
                "schedules-month" => {
                    this.show_schedules(cx);
                    this.set_schedule_view(schedules::View::Month, cx);
                }
                "schedules-week" => {
                    this.show_schedules(cx);
                    this.set_schedule_view(schedules::View::Week, cx);
                }
                "schedule" => this.open_schedule(None, None, window, cx),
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
                "agents" => {
                    this.scope = Some(Scope::Agents);
                    this.reload(cx);
                }
                "plan-page" => {
                    if let Some(key) = this.projects.first().map(|p| p.key.clone())
                        && let Some(plan) = this
                            .plans
                            .iter()
                            .filter(|p| p.project == key)
                            .find(|p| p.state == kartaro_core::PlanState::Ready)
                            .or_else(|| this.plans.iter().find(|p| p.project == key))
                    {
                        this.open_plan(plan.id, plan::PlanTab::Card, window, cx);
                    }
                }
                "plan-progress" => {
                    let in_progress = |p: &kartaro_core::PlanProgress| {
                        p.plan.state == kartaro_core::PlanState::Approved && !p.finished()
                    };
                    if let Some(plan) = this.project_plans.iter().find(|p| in_progress(p)) {
                        this.show_plans(Some(plan.plan.id), cx);
                    }
                }
                reference => {
                    let _ = this.open_reference(reference, window, cx);
                }
            });
        }
        if let Some(view) = restore {
            cx.defer_in(window, move |this, _, cx| this.restore_view(&view, cx));
        }
        let (changes, run_changes) = watch_database();
        // The Agents view reads the output of the agents from files. This starts no agent.
        app.start_agent_output(cx);
        // A screenshot or a benchmark starts no agent.
        if opts.screenshot.is_none() && !bench_scroll && !bench_poll {
            app.start_dispatcher(run_changes, cx);
            app.fail_stopped_plans(cx);
            app.start_storage_check(cx);
        }
        if let Some(path) = opts.screenshot {
            // Wait for a few frames, so the window shows the final layout.
            cx.spawn_in(window, async move |this, cx| {
                // The Agents view reads the output of the agents after one second.
                let millis = if agents { 1300 } else { 800 };
                cx.background_executor().timer(Duration::from_millis(millis)).await;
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

        // `data_version` changes only when another connection (an agent, the CLI) commits.
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        })
        .detach();

        // The time of work on the cards in Doing changes with no write (G-109). So does the calendar (G-119).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let tick = this.update(cx, |this, cx| {
                    let calendar = this.tick_calendar();
                    if calendar || this.columns.iter().flatten().any(|t| t.status == Status::Doing) {
                        cx.notify();
                    }
                });
                if tick.is_err() {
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
                if !crate::menubar::set_quick_add(shortcut.as_deref()) {
                    journal::warn("shortcut", "", "cannot set the shortcut of Quick add");
                }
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

    /// The detail of the task. The windows that are not the board use it.
    // platform-check: allow. Only `answer_window` uses it.
    #[cfg(target_os = "macos")]
    pub(super) fn detail_of(&self, reference: &str) -> Option<TaskDetail> {
        journal::found("read.task_detail", self.svc.task_detail(reference))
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

    /// The view for `[gui] last_view`: `project:<key>`, `waiting`, `my-tasks`, `agents` or `view:<name>` (G-39, G-85).
    fn last_view(&self) -> String {
        match self.scope {
            Some(Scope::Project(id)) => match self.projects.iter().find(|p| p.id == id) {
                Some(p) => format!("project:{}", p.key),
                None => String::new(),
            },
            Some(Scope::Inbox) => "waiting".to_string(),
            Some(Scope::MyTasks) => "my-tasks".to_string(),
            Some(Scope::Agents) => "agents".to_string(),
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
            "agents" => self.scope = Some(Scope::Agents),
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
            journal::warn("window.save", "", e);
        }
    }

    fn select(&mut self, col: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A collapsed Done or Archived column opens when the cursor goes into it (G-50).
        let status = Status::ALL[col];
        if matches!(status, Status::Done | Status::Archived) {
            self.open_collapsed.insert(status);
        }
        self.cursor = (col, row);
        // In a small window, the board scrolls to the column of the card (G-122).
        if let Some(ix) = self.board_columns().0.iter().position(|s| *s == status) {
            self.board_scroll.scroll_to_item(ix);
        }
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
        // `Close` comes before the Esc of an open menu. The propagation gives the key to the menu.
        if window.context_stack().iter().any(|c| c.contains("PopupMenu")) {
            return cx.propagate();
        }
        if self.palette.is_some() {
            self.palette = None;
        } else if !self.selection.is_empty() {
            self.selection.clear();
            self.confirm_delete_selection = false;
        } else if self.plan_page.is_some() && self.terminal_open.is_none() {
            return self.leave_plan_page(window, cx);
        } else if self.terminal_open.is_none() && self.leave_plans(cx) {
            // `leave_plans` closed one level.
        } else if self.terminal_open.is_none() {
            self.leave_schedules();
            self.leave_costs();
        }
        self.focus_main(window, cx);
        cx.notify();
    }
}

impl Render for KartaroApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.narrow = f32::from(window.viewport_size().width) / theme::zoom() < NARROW_W;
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
        // An open terminal or an open plan takes the place of the board (G-87, G-113).
        let main = self.render_terminal_main(cx).or_else(|| self.render_plan_page(window, cx));
        let main = main.or_else(|| self.render_plans(cx)).or_else(|| self.render_schedules(window, cx));
        let main = match main.or_else(|| self.render_costs(cx)) {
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
        // platform-check: allow. Screenshots are for development only.
        #[cfg(not(target_os = "linux"))]
        window.render_to_image()?.save(path)?;
        // platform-check: allow. Screenshots are for development only.
        #[cfg(target_os = "linux")]
        crate::x11_shot::save(window, path)?;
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

#[cfg(test)]
mod binding_tests {
    /// `KeyBinding::new` panics on a key that it cannot read.
    #[test]
    fn all_bindings_parse() {
        assert!(!super::bindings().is_empty());
    }

    /// The keys that a dialog or the window binds must go to the program of the terminal.
    #[test]
    fn a_terminal_in_a_dialog_gets_its_keys() {
        use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};
        let mut keymap = Keymap::default();
        // The bindings of gpui-component come first.
        keymap.add_bindings(["enter", "escape"].map(|k| KeyBinding::new(k, super::Close, Some("Dialog"))));
        keymap.add_bindings(super::bindings());
        let context = |names: &[&str]| names.iter().map(|n| KeyContext::parse(n).unwrap()).collect::<Vec<_>>();
        for key in ["enter", "escape", "tab", "shift-tab"] {
            let key = [Keystroke::parse(key).unwrap()];
            let found = |names: &[&str]| keymap.bindings_for_input(&key, &context(names)).0.len();
            assert_eq!(found(&["Dialog", "TaskDialog", "Terminal"]), 0, "{key:?}");
        }
        let enter = [Keystroke::parse("enter").unwrap()];
        assert_eq!(keymap.bindings_for_input(&enter, &context(&["Dialog", "TaskDialog"])).0.len(), 1);
    }
}
