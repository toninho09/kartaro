//! The "Settings" dialog (G-94): a list of pages on the left, one page on the right.
//! Each page is in its own file: `general` (General, Appearance, Notifications, Terminals),
//! `agents`, `budget`, `prompts`, `storage`, `log`, `project` (Project, Columns, Archived projects), `memory`, `workflow` (with the diagram in `workflow_flow`) and `lists` (Sidebar).

mod agents;
mod budget;
mod general;
mod lists;
mod log;
mod memory;
mod project;
mod prompts;
mod storage;
mod workflow;
mod workflow_flow;

use gpui::prelude::*;
use gpui::{AnyElement, Context, ElementId, SharedString, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use kartaro_core::journal::OrLog;

pub(in crate::app) use agents::{AgentRow, CommandInputs};
pub(in crate::app) use log::LogView;
pub(in crate::app) use storage::StorageView;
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
    Agents,
    Prompts,
    Terminals,
    Storage,
    Log,
    Sidebar,
    Project,
    Workflow,
    Budget,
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
            Self::Agents => "Agents",
            Self::Prompts => "Prompts",
            Self::Terminals => "Terminals",
            Self::Storage => "Storage",
            Self::Log => "Log",
            Self::Sidebar => "Sidebar",
            Self::Project => "Project",
            Self::Workflow => "Workflow",
            Self::Budget => "Budget",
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
            Self::Agents => IconName::Bot.into(),
            Self::Prompts => gpui_kit_assets::IconName::MessageSquare.into(),
            Self::Terminals => Icon::new(gpui_kit_assets::IconName::SquareTerminal),
            Self::Storage => Icon::new(gpui_kit_assets::IconName::Database),
            Self::Log => Icon::new(gpui_kit_assets::IconName::ScrollText),
            Self::Sidebar => IconName::PanelLeft.into(),
            Self::Project => IconName::Folder.into(),
            Self::Workflow => Icon::new(gpui_kit_assets::IconName::Workflow),
            Self::Budget => Icon::new(gpui_kit_assets::IconName::Wallet),
            Self::Memory => Icon::new(gpui_kit_assets::IconName::BookOpen),
            Self::Columns => Icon::new(gpui_kit_assets::IconName::Kanban),
            Self::Archived => Icon::new(gpui_kit_assets::IconName::Archive),
        }
    }
}

impl KartaroApp {
    /// The pages of Settings now. Project, Workflow, Budget, Memory and Columns need a project board. Archived projects
    /// needs an archived project. The settings dialog of a project has only its five pages (G-102).
    pub(in crate::app) fn settings_pages(&self) -> Vec<SettingsPage> {
        use SettingsPage::*;
        if self.project_edit_key.is_some() {
            return vec![Project, Workflow, Budget, Memory, Columns];
        }
        let mut pages = vec![General, Appearance, Notifications, Agents, Prompts, Terminals, Storage, Log, Sidebar];
        if !self.archived_projects.is_empty() {
            pages.push(Archived);
        }
        if self.project().is_some() {
            pages.extend([Project, Workflow, Budget, Memory, Columns]);
        }
        pages
    }

    pub(in crate::app) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let pages = self.settings_pages();
        let page = if pages.contains(&self.settings_page) { self.settings_page } else { SettingsPage::General };
        let content = match page {
            SettingsPage::General => self.render_general_page(cx),
            SettingsPage::Appearance => self.render_appearance_page(cx),
            SettingsPage::Notifications => self.render_notifications_page(cx),
            SettingsPage::Agents => self.render_agents_page(cx),
            SettingsPage::Prompts => self.render_prompts_page(cx),
            SettingsPage::Terminals => self.render_terminals_page(cx),
            SettingsPage::Storage => self.render_storage_page(cx),
            SettingsPage::Log => self.render_log_page(cx),
            SettingsPage::Sidebar => self.render_sidebar_page(cx),
            SettingsPage::Project => self.render_project_page(cx),
            SettingsPage::Workflow => self.render_workflow_page(cx),
            SettingsPage::Budget => self.render_budget_page(cx),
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
        // The dialog of one project has only the pages of that project, so it has no titles (G-133).
        let project = self.project().filter(|_| self.project_edit_key.is_none()).map(|p| p.name.clone());
        for (i, p) in pages.into_iter().enumerate() {
            let active = p == page;
            let title = match (&project, p) {
                (Some(_), SettingsPage::General) => Some("App".to_string()),
                (Some(name), SettingsPage::Project) => Some(format!("Project: {name}")),
                _ => None,
            };
            nav = nav.children(title.map(|title| {
                div()
                    .flex_none()
                    .px_2()
                    .when(i > 0, |d| d.pt_3())
                    .pb_1()
                    .truncate()
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(muted_fg)
                    .child(title)
            }));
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

    /// Reads the list of archived projects of the Settings dialog. `open_settings_dialog` and the
    /// reload (while the dialog is open) call it. Thus a render of the dialog reads no SQL.
    pub(in crate::app) fn reload_settings_lists(&mut self) {
        self.archived_projects =
            self.svc.list_archived_projects().or_log("read.list_archived_projects").unwrap_or_default();
        self.reload_workflow();
        self.reload_memory();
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

/// The pages of the Settings dialog in one column with a gap between the groups.
fn page(groups: impl IntoIterator<Item = AnyElement>) -> AnyElement {
    v_flex().gap_5().children(groups).into_any_element()
}

/// A group of a page: an icon and a title, then the content in a rounded box (G-78).
fn settings_group(icon: Icon, title: &'static str, content: impl IntoElement, cx: &gpui::App) -> AnyElement {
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
                .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title)),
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
