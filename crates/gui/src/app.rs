//! The board window: state, data and actions. The views are in the submodules.
//! Doc: docs/architecture/crates.md

// decisions (G-06, G-107)
mod actions;
mod activity;
mod agent_picker;
mod agents;
mod alerts;
// platform-check: allow. Only the menu of the macOS item opens this window.
#[cfg(target_os = "macos")]
pub(crate) mod answer_window;
mod autonomy;
mod away;
mod bench;
mod board;
mod chats;
mod code;
mod conversation;
mod copy;
mod costs;
mod detail;
mod dialogs;
mod filter_box;
mod first_commit;
mod floating;
mod guide;
mod header;
mod inbox;
mod issues;
mod members;
mod memory;
mod merge;
mod merge_branches;
mod merge_queue;
mod overview;
pub(crate) mod palette;
mod plan;
mod prefs;
mod projects;
pub(crate) mod question;
pub(crate) mod quick_add;
mod reload;
mod request;
mod revert;
mod review;
mod reviewer_picker;
mod schedules;
mod selection;
mod settings;
mod sidebar;
mod team;
mod terminals;
mod undo;
mod views;
mod window_buttons;
pub(crate) mod windows;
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
    ActivityItem, Attention, CardBranch, CardReviewers, HUMAN, InboxItem, Project, Service, Status, Step, Task,
    TaskDetail, TaskState, TaskUpdate, Workflow, db, now,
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

mod keys;
mod navigation;
mod start;
mod switcher;
mod widgets;

pub use keys::bindings;
use start::screenshot_to_folder;
pub(super) use widgets::{avatar, count_pill, owner_chip, owner_mark, priority_bars, tooltip_text};
use widgets::{list_value, section_label, split_list};

actions!(
    kartaro,
    [
        Up,
        Down,
        Left,
        Right,
        NewCard,
        Search,
        MoveCard,
        OpenDetail,
        Close,
        Palette,
        Inbox,
        ToReview,
        MyTasks,
        Agents,
        SwitchProject,
        Quit,
        Screenshot,
        Help,
        Undo,
        SelectCard,
        Approve,
        RequestChanges,
        ZoomIn,
        ZoomOut,
        ZoomReset
    ]
);

/// Opens the project with this number in the switcher (G-159).
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = kartaro, no_json)]
struct OpenProject(usize);

/// The shortest time between two reads of the changes of other processes.
const POLL: Duration = Duration::from_millis(50);
/// The longest time between two reads: a lease that expires does not change the database.
const HEARTBEAT: Duration = Duration::from_secs(5);
const SIDEBAR_W: f32 = 220.;
/// The Archived column shows this many cards when its search is empty (G-92).
pub(super) const ARCHIVED_SHOWN: usize = 10;

/// Sets the terminal settings of `config.toml` for all terminals (G-94).
pub fn set_terminal_prefs(gui: &config::GuiConfig, cx: &mut gpui::App) {
    cx.set_global(crate::terminal::TerminalPrefs {
        font_size: gui.terminal_font_size() * theme::zoom(),
        idle: gui.terminal_idle(),
    });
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
        .on_close_window(|_, window, cx| windows::close(window, cx))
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
    /// The key of the project of `reviewers` and `workflow`.
    project: String,
    /// The reviewers that the human chose (P-142). `None`: the card follows the project.
    reviewers: Option<CardReviewers>,
    /// The workflow of the project. The renders run no SQL (G-67).
    workflow: Option<Workflow>,
}

impl NewCardForm {
    /// The members and the reviewers belong to one project, so a different project drops the choice.
    fn set_project(&mut self, key: &str) {
        if self.project != key {
            self.project = key.to_string();
            self.reviewers = None;
        }
    }
}

/// The view of the main area. `KartaroApp::current` gives its project, or all the projects (G-159).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scope {
    Project(i64),
    /// "Overview": the state of each project. It is always of all the projects.
    Overview,
    /// "Waiting for me": the open questions of the agents (G-64).
    Inbox,
    /// "To review": the cards in Review (G-135).
    Review,
    /// "My tasks": the tasks that match `[gui] my_tasks_query`.
    MyTasks,
    /// The agents (G-110).
    Agents,
    /// "Getting started" (G-155).
    Guide,
    /// A saved filter (G-85): the tasks that match `[[gui.views]]` item `n`.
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

// decisions (G-14, G-125, G-51)
pub struct KartaroApp {
    svc: Service,
    /// The main window, when this window is an extra one (G-158). `None` in the main window.
    main: Option<windows::BoardWindow>,
    /// The title that an extra window shows.
    window_title: String,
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
    activity_seq: Option<(Option<i64>, i64)>,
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
    /// The command of the external alerts and the minutes of "When nobody acts" in Settings (P-108).
    alert_command_input: Entity<InputState>,
    alert_delay_input: Entity<InputState>,
    telegram_token_input: Entity<InputState>,
    telegram: settings::TelegramForm,
    slack_webhook_input: Entity<InputState>,
    slack_token_input: Entity<InputState>,
    slack_search_input: Entity<InputState>,
    slack: settings::SlackForm,
    ntfy_server_input: Entity<InputState>,
    ntfy_topic_input: Entity<InputState>,
    ntfy_token_input: Entity<InputState>,
    ntfy: settings::Calls,
    /// `true` while the test of the alert command runs.
    alert_testing: bool,
    /// The last send of each destination, for the page Integrations.
    alert_last: Vec<kartaro_core::LastDelivery>,
    secrets: kartaro_core::secrets::Secrets,
    /// The destination of the page Integrations that is open.
    integration_open: Option<kartaro_core::config::Destination>,
    /// The logins of `gh` and `glab`. `None`: the check runs.
    git_logins: Option<Vec<(kartaro_core::forge::ForgeKind, kartaro_core::forge::CliLogin)>>,
    wip_limit_input: Entity<InputState>,
    /// The check commands of the project in Settings (P-c160).
    check_form: settings::CheckForm,
    setup_command_input: Entity<InputState>,
    setup_timeout_input: Entity<InputState>,
    /// The instructions of the project in Settings (P-69).
    instructions_input: Entity<TextareaState>,
    /// The page Workflow of the project settings (G-103).
    workflow_form: settings::WorkflowForm,
    /// The run that each card shows, by task ID (P-32).
    board_runs: HashMap<i64, kartaro_core::Run>,
    /// The "Agents" view (G-110).
    agents_view: agents::AgentsView,
    /// The state of each project, by its ID. A reload fills it while "Overview" is open.
    overview: overview::OverviewView,
    /// Why the workflow does not start a card yet, by task ID.
    run_waiting: HashMap<i64, String>,
    /// The IDs of the cards in `run_waiting`, in the start order, project after project.
    queue_order: Vec<i64>,
    /// The cards that the workflow starts next.
    next_cards: HashSet<i64>,
    /// The runs with no sign of work, with the time of the last sign (P-57).
    quiet_runs: HashMap<i64, i64>,
    /// The cards that change the same files (P-59).
    conflicts: kartaro_core::conflicts::Conflicts,
    /// The cards in review that have a branch to merge (P-34).
    review_branches: HashMap<i64, CardBranch>,
    /// The cards in review that the reviewer agent approved, with the agent name (G-138).
    agent_approvals: HashMap<i64, Vec<String>>,
    /// The reviewers of the cards in `review` with 2 or more of them (P-124).
    review_progress: HashMap<i64, Vec<kartaro_core::ReviewerProgress>>,
    /// The active runs that `board_runs` does not have: the other reviewers that work on a card.
    other_runs: Vec<kartaro_core::Run>,
    merge_form: Option<merge::MergeForm>,
    merge_branches_form: Option<merge_branches::MergeBranchesForm>,
    revert_form: Option<revert::RevertForm>,
    request_form: Option<request::RequestForm>,
    issues_form: Option<issues::IssuesForm>,
    server_form: settings::ServerForm,
    /// The projects that merge on their git server, with "PR" or "MR" (P-92).
    request_projects: HashMap<String, &'static str>,
    /// The last pull request of each card and plan.
    requests: HashMap<kartaro_core::RequestOf, kartaro_core::CardRequest>,
    /// The requests whose problems go to the agent now.
    sending_requests: HashSet<i64>,
    /// The cards with a revert in progress. A dialog that closed does not stop the revert.
    reverting: HashSet<String>,
    /// The card of the task dialog can be reverted. A load or a reload of the card reads it.
    revertable: bool,
    queue_form: Option<merge_queue::QueueForm>,
    away: away::Away,
    /// The cards in the merge queues (P-67).
    merge_queue: Vec<kartaro_core::QueuedMerge>,
    /// The memory of the projects (P-43).
    memory_form: memory::MemoryForm,
    team: team::TeamView,
    /// The page Sandbox of the settings of a project.
    sandbox_form: settings::SandboxForm,
    /// The open plans (P-35), the goal dialog and the page of a plan.
    plans: Vec<kartaro_core::Plan>,
    /// The revision of each open plan at the last read. A higher revision sends a notification.
    plan_revisions: Option<HashMap<i64, i64>>,
    /// The open plans whose planner or reviewer asks a question, with the text for "Waiting for me".
    plan_asks: HashMap<i64, &'static str>,
    goal_form: Option<plan::GoalForm>,
    /// The plan that the main area shows in place of the board (G-113).
    plan_page: Option<plan::PlanPage>,
    /// The project of the guide "Getting started" (G-155).
    guide: guide::GuideState,
    /// The plans of the project of the board (P-38).
    project_plans: Vec<kartaro_core::PlanProgress>,
    /// The approved plans of all the projects (G-c150). A reload reads them for the proposals.
    approved_plans: Vec<kartaro_core::Plan>,
    /// The pending change proposal of each approved plan, by plan ID (G-c150).
    plan_changes: std::collections::HashMap<i64, kartaro_core::PlanChange>,
    /// The last change request of each approved plan, by plan ID (G-c150).
    plan_change_requests: std::collections::HashMap<i64, kartaro_core::PlanChangeRequest>,
    /// The comment of the last refused proposal of each approved plan, by plan ID (G-c150).
    plan_change_refusals: std::collections::HashMap<i64, String>,
    /// The last approval error of each approved plan, by plan ID (G-c150).
    plan_change_errors: std::collections::HashMap<i64, String>,
    /// The plans whose pending proposal touches a card that cannot change.
    plan_change_blocked: std::collections::HashSet<i64>,
    /// The scroll of the difference of a proposal.
    plan_diff_scroll: gpui::ScrollHandle,
    /// The plan whose branch updates from its base branch (P-152).
    plan_updating: Option<i64>,
    /// The phases of the cards of the plans, by card ID. Only the tab "Plans" reads them.
    plan_timelines: std::collections::HashMap<i64, kartaro_core::timeline::CardTimeline>,
    /// The tab "Plans", when it is open.
    plans_view: Option<plan::PlansView>,
    /// The page of each project when the human left it (G-195). A project on its board has no entry.
    last_pages: HashMap<i64, navigation::ProjectPage>,
    /// The list of the plans shows the chart "Timeline".
    plans_roadmap: bool,
    /// The scroll and the highlighted card of the graph of a plan.
    plan_graph: plan::GraphState,
    /// The scales of the charts of one plan and of all the plans.
    plan_zoom: plan::Zoom,
    /// The timeline of the card of the task dialog, and the scale of its chart (G-190).
    card_line: Option<kartaro_core::timeline::CardTimeline>,
    card_zoom: plan::Zoom,
    roadmap_zoom: plan::Zoom,
    /// The plans that show their cards on that chart.
    expanded_plans: std::collections::HashSet<i64>,
    /// The section "Archived" of the tab "Plans" is open. It is not saved.
    archived_plans_open: bool,
    /// The plan of the dialog "Archive plan".
    archive_confirm: Option<i64>,
    /// The plans whose terminal is closing and whose processes did not end yet (P-40).
    plan_finishing: Vec<i64>,
    /// The schedules (P-47) and their dialog.
    schedules: schedules::SchedulesView,
    schedule_form: Option<schedules::ScheduleForm>,
    /// The tab "Costs" (P-52).
    costs: costs::CostsView,
    /// The page "Conversations" (P-89).
    chats: chats::ChatsView,
    window_active: bool,
    /// The use of the agents of each card, by task ID.
    card_costs: HashMap<i64, kartaro_core::Spent>,
    /// What the notifications know from the last reads (G-154).
    alerts: alerts::Alerts,
    /// The failed runs of the last reload. `None` before the first reload.
    failed_runs: Option<HashSet<i64>>,
    /// The title wraps, so a long title shows in full.
    title_input: Entity<TextareaState>,
    tags_input: Entity<InputState>,
    /// The members of all the teams, also the archived ones (P-138).
    members: Vec<kartaro_core::Member>,
    /// The members that review in the workflow of their project.
    reviewing: HashSet<i64>,
    /// The agent of the open card (P-41).
    card_picker: Entity<AgentPicker>,
    /// The "Reviewers" field of the task dialog (P-142).
    reviewer_picker: Entity<reviewer_picker::ReviewerPicker>,
    /// The "Reviewers" field of the draft card of a plan.
    plan_reviewer_picker: Entity<reviewer_picker::ReviewerPicker>,
    /// The "Reviewers" field of the "New card" dialog.
    new_reviewer_picker: Entity<reviewer_picker::ReviewerPicker>,
    /// The "Final review" reviewers field of a plan (P-154).
    plan_final_reviewer_picker: Entity<reviewer_picker::ReviewerPicker>,
    /// The workflow of the project of the board. The renders run no SQL (G-67).
    current_workflow: Option<(String, kartaro_core::Workflow)>,
    /// The workflow of the open card and its reviewers.
    detail_reviewers: Option<(kartaro_core::Workflow, kartaro_core::EffectiveReviewers)>,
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
    /// The questions of "Waiting for me" that show the full description of their card.
    inbox_expanded: HashSet<i64>,
    /// One counter for each status of `[gui] waiting_statuses`, in board order. The menu bar
    /// shows them (G-75).
    waiting_counts: Vec<(Status, usize)>,
    palette: Option<PaletteState>,
    /// `Some` while the "New project" dialog is open: name and key inputs.
    project_form: Option<(Entity<InputState>, Entity<InputState>)>,
    /// The repository folder of the "New project" dialog (G-96).
    project_folder: Option<PathBuf>,
    /// The git state of `project_folder` (G-173).
    folder_git: first_commit::FolderGit,
    /// The autonomy of the "New project" dialog (P-84). `None` = the user did not select one.
    project_mode: Option<kartaro_core::Autonomy>,
    /// The user permits all the commands of the agents of the new project.
    project_skip: bool,
    /// The cards that wait for the human in the automatic projects. `None` before the first read.
    stalled: Option<HashSet<i64>>,
    /// The last error of the "New project" dialog.
    project_error: Option<SharedString>,
    /// The key made from the name. The key input follows the name while it shows this value.
    key_suggestion: String,
    /// The Enter subscriptions of the "New project" inputs.
    project_subs: Vec<Subscription>,
    /// The ID of the comment that is in edit mode.
    editing_comment: Option<i64>,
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
    /// The project that the window shows. `None` = "All projects" (G-159). `scope` is the view.
    current: Option<i64>,
    /// The last project of this window. The next start opens it.
    last_project: Option<i64>,
    /// The project switcher is open (G-159).
    switcher_open: bool,
    /// What waits for the human in each project (G-159).
    attention: HashMap<i64, Attention>,
    inbox_count: usize,
    my_tasks_count: usize,
    /// The task count of each saved filter, in the order of `[[gui.views]]` (G-85).
    view_counts: Vec<usize>,
    /// The saved filter that the dialog changes: `Some(None)` saves a new filter (G-85).
    view_edit: Option<Option<String>>,
    /// The search of the project switcher (G-93).
    project_search: Entity<InputState>,
    /// The group dialog: the group to rename (`None` = new) and the project for the new group (G-93).
    group_edit: Option<(Option<String>, Option<String>)>,
    group_name_input: Entity<InputState>,
    /// The project of the delete dialog and the field for its key (G-93).
    delete_project: Option<projects::DeleteProject>,
    project_confirm: Option<projects::ProjectConfirm>,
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
    /// The code font size field of the Appearance page (G-137).
    code_font_input: Entity<InputState>,
    /// One prompt field per agent of the board for "Copy prompt for" (G-46).
    prompt_inputs: Vec<(String, Entity<InputState>)>,
    /// The fields of the default prompts, in the order of `PromptKind::ALL` (G-112).
    default_prompt_inputs: Vec<Entity<TextareaState>>,
    /// The "Run agent" command fields in Settings, one pair (terminal, headless) per CLI (G-86).
    command_inputs: Vec<settings::CommandInputs>,
    /// The name (binary) of the custom agent of "Run agent" in Settings (G-89).
    custom_agent_input: Entity<InputState>,
    /// The floating card window: handle and view (G-48).
    floating: Option<(gpui::AnyWindowHandle, Entity<floating::FloatingWindow>)>,
    /// Done and Archived columns opened in this session (G-50).
    open_collapsed: HashSet<Status>,
    /// The number of cards in Review of the project or of all projects, and the scroll of "To review" (G-135).
    review_total: usize,
    review_scroll: gpui::ScrollHandle,
    /// A narrow task dialog shows the code, not the task (G-136).
    detail_code_tab: bool,
    /// The task dialog of a card in Review shows all its properties next to the code (G-136).
    show_properties: bool,
    /// The search field of the Archived column (G-92).
    pub(super) archive_search: Entity<InputState>,
    /// The search of the tab "Plans", and the project of its text.
    plan_search: Entity<InputState>,
    plan_search_project: i64,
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
    /// The conversations with the ACP agents (P-80). They use the IDs of the terminals.
    talks: Vec<Entity<conversation::Conversation>>,
    /// The merges and the reverts that this window started and that did not end.
    git_work: usize,
    /// The terminal that the rename dialog changes and its name field.
    terminal_rename: Option<u64>,
    terminal_name_input: Entity<InputState>,
    /// The status of the task of each "Run agent" terminal and `true` when its lease is
    /// expired, by reference (G-88), then the title.
    terminal_tasks: HashMap<String, (Status, bool, String)>,
    /// Alive while the question before the quit is open.
    quit_asked: std::rc::Weak<()>,
    /// The user closes the window without its text (G-171).
    leaving: bool,
    _subs: Vec<Subscription>,
}

impl KartaroApp {
    /// The detail of the task. The windows that are not the board use it.
    // platform-check: allow. Only `answer_window` uses it.
    #[cfg(target_os = "macos")]
    pub(super) fn detail_of(&self, reference: &str) -> Option<TaskDetail> {
        journal::found("read.task_detail", self.svc.task_detail(reference))
    }
}

impl Render for KartaroApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_window_title(window);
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
        // The search of the plans is of one project (G-151).
        if let Some(Scope::Project(id)) = self.scope
            && id != self.plan_search_project
        {
            self.plan_search_project = id;
            self.plan_search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        // An open terminal or an open plan takes the place of the board (G-87, G-113).
        let main = self.render_terminal_main(cx).or_else(|| self.render_plan_page(window, cx));
        let main = main.or_else(|| self.render_plans(cx)).or_else(|| self.render_schedules(window, cx));
        let main = main.or_else(|| self.render_chats(cx));
        let main = main.or_else(|| self.render_team(cx));
        let main = match main.or_else(|| self.render_costs(cx)) {
            Some(terminal) => terminal,
            None => {
                let header = self.render_header(cx);
                let chips = self.render_filter_chips(cx);
                let away = self.render_away_line(cx);
                let board = self.render_board(window, cx);
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(header)
                    .children(chips)
                    .children(away)
                    .child(h_flex().flex_1().min_h_0().child(board))
                    .into_any_element()
            }
        };
        let switcher = self.switcher_open.then(|| self.render_switcher(cx));
        let palette = self.palette.as_ref().map(|p| self.render_palette(p, cx));
        let toast = self.message.clone().map(|m| self.render_toast(m, cx));
        let celebration = self.celebration_start.map(|_| self.render_celebration(cx));
        let sensor = Self::use_sensor(cx);
        let theme = cx.theme();

        let root = h_flex()
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(|_: &Quit, _, cx| cx.defer(windows::quit))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_in(cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_out(cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.set_zoom(100, cx)))
            .on_action(cx.listener(|_, _: &Screenshot, window, _| screenshot_to_folder(window)))
            .on_action(cx.listener(|this, _: &Palette, window, cx| this.open_palette("", window, cx)))
            .on_action(cx.listener(|this, n: &OpenProject, window, cx| this.open_numbered(n.0, window, cx)))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_up))
            .on_action(cx.listener(Self::on_down))
            .child(sidebar)
            .child(main)
            .child(sensor)
            .children(switcher)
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
