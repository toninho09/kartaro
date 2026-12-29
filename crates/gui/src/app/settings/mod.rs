//! The "Settings" dialog (G-94): a list of pages on the left, one page on the right.
//! Each page is in its own file: `general` (General, Appearance, Notifications, Terminals),
//! `integrations`, `agents`, `budget`, `server` (Git server), `sandbox`, `prompts`, `storage`, `log`, `project` (Project, Columns, Archived projects), `memory`, `team`, `workflow` (with the diagram in `workflow_flow`) and `lists` (Sidebar).
//! Doc: docs/gui/settings/general.md

mod agents;
pub(in crate::app) mod budget;
mod general;
mod integrations;
pub(super) use integrations::Calls;
mod slack;
pub(super) use slack::SlackForm;
mod telegram;
pub(super) use telegram::TelegramForm;
mod lists;
mod log;
mod memory;
mod ntfy;
mod project;
mod prompts;
mod reviewers;
mod sandbox;
mod server;
mod storage;
mod team;
mod team_memory;
mod workflow;
mod workflow_flow;

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, Entity, SharedString, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::InputState;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use kartaro_core::journal::OrLog;

pub(in crate::app) use agents::{AgentRow, CommandInputs};
pub(in crate::app) use log::LogView;
pub(in crate::app) use sandbox::SandboxForm;
pub(in crate::app) use server::ServerForm;
pub(in crate::app) use storage::StorageView;
pub(in crate::app) use team::TeamForm;
pub(in crate::app) use workflow::WorkflowForm;

use super::KartaroApp;
use crate::theme;
use crate::theme::px;

/// The height of the body of the dialog. All pages have it, so the dialog does not change its size.
const BODY_H: f32 = 560.;
/// The width of the list of pages.
const NAV_W: f32 = 180.;

/// A page of the Settings dialog (G-94).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum SettingsPage {
    General,
    Appearance,
    Notifications,
    Integrations,
    Agents,
    Prompts,
    Terminals,
    Storage,
    Log,
    Sidebar,
    Project,
    Workflow,
    Team,
    Budget,
    Server,
    Sandbox,
    Memory,
    Columns,
    Archived,
}

impl SettingsPage {
    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Notifications => "Notifications",
            Self::Integrations => "Integrations",
            Self::Agents => "Agents",
            Self::Prompts => "Prompts",
            Self::Terminals => "Terminals",
            Self::Storage => "Storage",
            Self::Log => "Log",
            Self::Sidebar => "Sidebar",
            Self::Project => "Project",
            Self::Workflow => "Workflow",
            Self::Team => "Team",
            Self::Budget => "Budget",
            Self::Server => "Git server",
            Self::Sandbox => "Sandbox",
            Self::Memory => "Memory",
            Self::Columns => "Columns",
            Self::Archived => "Archived projects",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => IconName::Settings.into(),
            Self::Appearance => IconName::Palette.into(),
            Self::Notifications => IconName::Bell.into(),
            Self::Integrations => IconName::Globe.into(),
            Self::Agents => IconName::Bot.into(),
            Self::Prompts => gpui_kit_assets::IconName::MessageSquare.into(),
            Self::Terminals => Icon::new(gpui_kit_assets::IconName::SquareTerminal),
            Self::Storage => Icon::new(gpui_kit_assets::IconName::Database),
            Self::Log => Icon::new(gpui_kit_assets::IconName::ScrollText),
            Self::Sidebar => IconName::PanelLeft.into(),
            Self::Project => IconName::Folder.into(),
            Self::Workflow => Icon::new(gpui_kit_assets::IconName::Workflow),
            Self::Team => Icon::new(gpui_kit_assets::IconName::Users),
            Self::Budget => Icon::new(gpui_kit_assets::IconName::Wallet),
            Self::Server => Icon::new(gpui_kit_assets::IconName::Server),
            Self::Sandbox => Icon::new(gpui_kit_assets::IconName::Shield),
            Self::Memory => Icon::new(gpui_kit_assets::IconName::BookOpen),
            Self::Columns => Icon::new(gpui_kit_assets::IconName::Kanban),
            Self::Archived => Icon::new(gpui_kit_assets::IconName::Archive),
        }
    }
}

impl KartaroApp {
    /// The pages of Settings now. Archived projects needs an archived project. The settings dialog of a
    /// project has only its eight pages (G-102, G-159, G-163).
    pub(in crate::app) fn settings_pages(&self) -> Vec<SettingsPage> {
        use SettingsPage::*;
        if self.project_edit_key.is_some() {
            return vec![Project, Workflow, Team, Budget, Server, Sandbox, Memory, Columns];
        }
        let mut pages =
            vec![General, Appearance, Notifications, Integrations, Agents, Prompts, Terminals, Storage, Log, Sidebar];
        if !self.archived_projects.is_empty() {
            pages.push(Archived);
        }
        pages
    }

    pub(in crate::app) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let pages = self.settings_pages();
        let page = if pages.contains(&self.settings_page) { self.settings_page } else { SettingsPage::General };
        let content = match page {
            SettingsPage::General => self.render_general_page(cx),
            SettingsPage::Appearance => self.render_appearance_page(cx),
            SettingsPage::Notifications => self.render_notifications_page(cx),
            SettingsPage::Integrations => self.render_integrations_page(cx),
            SettingsPage::Agents => self.render_agents_page(cx),
            SettingsPage::Prompts => self.render_prompts_page(cx),
            SettingsPage::Terminals => self.render_terminals_page(cx),
            SettingsPage::Storage => self.render_storage_page(cx),
            SettingsPage::Log => self.render_log_page(cx),
            SettingsPage::Sidebar => self.render_sidebar_page(cx),
            SettingsPage::Project => self.render_project_page(cx),
            SettingsPage::Workflow => self.render_workflow_page(cx),
            SettingsPage::Team => self.render_team_page(cx),
            SettingsPage::Budget => self.render_budget_page(cx),
            SettingsPage::Server => self.render_server_page(cx),
            SettingsPage::Sandbox => self.render_sandbox_page(cx),
            SettingsPage::Memory => self.render_memory_page(cx),
            SettingsPage::Columns => self.render_columns_page(cx),
            SettingsPage::Archived => self.render_archived_page(cx),
        };
        let (border, muted, muted_fg, radius) = {
            let t = cx.theme();
            (t.border, t.muted, t.muted_foreground, t.radius)
        };
        let accent = theme::hex(theme::ACCENT);
        let mut nav = v_flex()
            .id("settings-nav")
            .w(px(NAV_W))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .gap_0p5()
            .pr_3()
            .border_r_1()
            .border_color(border);
        for (i, p) in pages.into_iter().enumerate() {
            let active = p == page;
            nav = nav.child(
                h_flex()
                    .id(("settings-page", i))
                    .flex_none()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(radius)
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |d| d.bg(accent.opacity(0.14)).font_weight(gpui::FontWeight::MEDIUM))
                    .when(!active, |d| d.hover(move |d| d.bg(muted)))
                    .child(p.icon().small().text_color(if active { accent } else { muted_fg }))
                    .child(p.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.settings_page == SettingsPage::Budget {
                            this.save_limits(window, cx);
                        }
                        this.settings_page = p;
                        if p == SettingsPage::Integrations {
                            this.reload_integrations();
                            this.check_git_logins(cx);
                        }
                        if p == SettingsPage::Storage {
                            this.refresh_storage(cx);
                        }
                        if p == SettingsPage::Log {
                            this.watch_log(cx);
                        }
                        cx.notify();
                    })),
            );
        }
        h_flex()
            // The focus after "Keep editing", so `Esc` works.
            .track_focus(&self.discard_focus)
            .h(px(BODY_H))
            .items_start()
            .child(nav)
            .child(
                v_flex()
                    .id("settings-page-body")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .pl_5()
                    .pr_1()
                    .pb_4()
                    .gap_5()
                    .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(page.label()))
                    .child(content),
            )
            .into_any_element()
    }

    /// `true` when a text of the open Settings dialog is not saved (G-171). The limits of the page Budget
    /// save when the user leaves the field.
    pub(in crate::app) fn settings_has_changes(&self, cx: &gpui::App) -> bool {
        if !self.settings_open {
            return false;
        }
        let gui = &self.config.gui;
        let edited = differs(&self.my_tasks_input, &gui.my_tasks_query, cx)
            || differs(&self.terminal_font_input, &gui.terminal_font_size().to_string(), cx)
            || differs(&self.terminal_idle_input, &gui.terminal_idle().as_secs().to_string(), cx)
            || differs(&self.code_font_input, &gui.code_font_size().to_string(), cx)
            || differs(&self.alert_command_input, &self.config.alerts.command, cx)
            || differs(&self.telegram_token_input, "", cx)
            || differs(&self.slack_webhook_input, "", cx)
            || differs(&self.slack_token_input, "", cx)
            || differs(&self.ntfy_server_input, &self.config.integrations.ntfy.server, cx)
            || differs(&self.ntfy_topic_input, "", cx)
            || differs(&self.ntfy_token_input, "", cx)
            || differs(&self.alert_delay_input, &self.config.alerts.delay_minutes.to_string(), cx);
        edited || self.agents_have_changes(cx) || self.prompts_have_changes(cx) || self.project_has_changes(cx)
    }

    /// The texts of the pages of a project.
    fn project_has_changes(&self, cx: &gpui::App) -> bool {
        let Some(p) = self.project_edit_key.as_ref().and(self.edited_project()) else { return false };
        differs(&self.project_name_input, &p.name, cx)
            || differs(&self.wip_limit_input, &p.wip_limit.to_string(), cx)
            || differs(&self.check_command_input, &p.check_command, cx)
            || differs(&self.check_timeout_input, &p.check_timeout_s.to_string(), cx)
            || differs(&self.setup_command_input, &p.setup_command, cx)
            || differs(&self.setup_timeout_input, &p.setup_timeout_s.to_string(), cx)
            || self.instructions_input.read(cx).value().trim() != p.instructions.trim()
            || self.workflow_has_changes(cx)
            || self.server_has_changes(cx)
            || self.memory_has_changes(cx)
            || self.team_has_changes(cx)
            || self.sandbox_has_changes(cx)
    }

    /// Reads the list of archived projects of the Settings dialog. `open_settings_dialog` and the
    /// reload (while the dialog is open) call it. Thus a render of the dialog reads no SQL.
    pub(in crate::app) fn reload_settings_lists(&mut self) {
        self.archived_projects =
            self.svc.list_archived_projects().or_log("read.list_archived_projects").unwrap_or_default();
        self.reload_workflow();
        self.reload_memory();
        self.reload_team();
        self.reload_integrations();
    }

    /// Closes the dialog after a save. When a Settings page opened the dialog, Settings opens
    /// again at that page (G-94).
    pub(in crate::app) fn close_dialog_to_settings(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let back = std::mem::take(&mut self.settings_return);
        window.close_dialog(cx);
        if back {
            self.open_settings_dialog(window, cx);
        }
    }
}

/// `true` when the field does not show the saved text. A save removes the spaces at the ends.
fn differs(input: &Entity<InputState>, saved: &str, cx: &gpui::App) -> bool {
    input.read(cx).value().trim() != saved.trim()
}

/// The pages of the Settings dialog in one column with a gap between the groups.
fn page(groups: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    v_flex().gap_5().children(groups).into_any_element()
}

/// A group of a page: an icon and a title, then the content in a rounded box (G-78).
fn settings_group(
    icon: Icon,
    title: impl Into<gpui::SharedString>,
    content: impl IntoElement,
    cx: &gpui::App,
) -> AnyElement {
    let theme = cx.theme();
    let accent = theme::hex(theme::ACCENT);
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(accent.opacity(0.14))
                        .child(icon.xsmall().text_color(accent)),
                )
                .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title.into())),
        )
        .child(
            div()
                .px_3()
                .py_1()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.5))
                .child(content),
        )
        .into_any_element()
}

/// The rows of a group with a line between two rows.
fn rows(items: impl IntoIterator<Item = AnyElement>, cx: &gpui::App) -> AnyElement {
    let border = cx.theme().border;
    let mut list = v_flex();
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            list = list.child(div().h(px(1.)).bg(border));
        }
        list = list.child(item);
    }
    list.into_any_element()
}

/// One setting: the label and a hint on the left, the control on the right.
fn setting_row(
    label: impl Into<SharedString>,
    hint: Option<&'static str>,
    control: impl IntoElement,
    cx: &gpui::App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_4()
        .py_2()
        .items_center()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_sm().child(label.into()))
                .when_some(hint, |d, hint| d.child(div().text_xs().text_color(muted).child(hint))),
        )
        .child(h_flex().flex_none().gap_2().items_center().child(control))
        .into_any_element()
}

/// One setting with a wide control below the label and a hint below the control.
fn setting_block(
    label: &'static str,
    hint: Option<&'static str>,
    control: impl IntoElement,
    cx: &gpui::App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .gap_1p5()
        .py_2()
        .child(div().text_sm().child(label))
        .child(control)
        .when_some(hint, |d, hint| d.child(div().text_xs().text_color(muted).child(hint)))
        .into_any_element()
}

/// A button of a group of choices: primary when it is the current choice.
fn choice(id: impl Into<ElementId>, label: impl Into<SharedString>, picked: bool) -> Button {
    Button::new(id).label(label).small().when(picked, |b| b.primary()).when(!picked, |b| b.outline())
}

/// A muted line of text in a group.
fn hint(text: impl Into<SharedString>, cx: &gpui::App) -> AnyElement {
    div().py_2().text_xs().text_color(cx.theme().muted_foreground).child(text.into()).into_any_element()
}
