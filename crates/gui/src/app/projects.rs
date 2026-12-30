//! The organization of many projects (G-93): pins, groups, the project search and the full delete
//! of a project. The pins and the groups are in `config.toml` (`gui.pinned`, `[[gui.groups]]`).
//! Doc: docs/gui/layout/views.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};

use kartaro_core::config::GuiConfig;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, Project};

use super::KartaroApp;
use super::dialogs::{CONFIRM_W, DialogSpec};
use super::palette::Cmd;

const DIALOG_W: f32 = 420.;

/// A section of the projects in the switcher.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Section {
    Pinned,
    Group(String),
    /// The projects with no group (PROJECTS).
    Ungrouped,
}

pub(super) struct ProjectConfirm {
    change: ProjectChange,
    heading: String,
    note: String,
}

/// A change of a project that needs a confirmation.
#[derive(Clone)]
enum ProjectChange {
    Archive(String),
    /// The key of the project and the remote.
    Unlink(String, String),
}

/// The project that the delete dialog deletes.
pub(super) struct DeleteProject {
    key: String,
    name: String,
    tasks: usize,
}

/// The sections of the switcher with the projects that match `query` (lower case).
fn sections<'a>(projects: &'a [Project], gui: &GuiConfig, query: &str) -> Vec<(Section, Vec<&'a Project>)> {
    let found =
        |p: &Project| query.is_empty() || p.name.to_lowercase().contains(query) || p.key.to_lowercase().contains(query);
    let pick = |keep: &dyn Fn(&Project) -> bool| -> Vec<&'a Project> {
        projects.iter().filter(|p| keep(p) && found(p)).collect()
    };
    let mut sections = vec![(Section::Pinned, pick(&|p| gui.is_pinned(&p.key)))];
    for g in &gui.groups {
        let members = pick(&|p| !gui.is_pinned(&p.key) && g.projects.contains(&p.key));
        sections.push((Section::Group(g.name.clone()), members));
    }
    sections.push((Section::Ungrouped, pick(&|p| !gui.is_pinned(&p.key) && gui.group_of(&p.key).is_none())));
    sections
}

impl KartaroApp {
    /// The text of the search of the switcher, in lower case. Empty = no search.
    pub(super) fn project_query(&self, cx: &gpui::App) -> String {
        self.project_search.read(cx).value().trim().to_lowercase()
    }

    /// The projects of the switcher in display order: PINNED, each group, then PROJECTS.
    /// A search hides projects. A section with no project is in the list.
    pub(super) fn project_sections(&self, cx: &gpui::App) -> Vec<(Section, Vec<&Project>)> {
        sections(&self.projects, &self.config.gui, &self.project_query(cx))
    }

    /// The projects in the order of the switcher with no search. The number keys use it (G-159).
    pub(super) fn numbered_projects(&self) -> Vec<i64> {
        sections(&self.projects, &self.config.gui, "").into_iter().flat_map(|(_, list)| list).map(|p| p.id).collect()
    }

    /// Opens the first project that the search of the switcher finds.
    pub(super) fn open_first_found(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.project_sections(cx).into_iter().flat_map(|(_, list)| list).next().map(|p| p.id);
        if let Some(id) = first {
            self.run_cmd(Cmd::Project(id), window, cx);
        }
    }

    /// Puts the project `key` in `section`. A move to a group or to PROJECTS also unpins it.
    // decisions (G-21)
    pub(super) fn place_project(&mut self, key: &str, section: &Section, cx: &mut Context<Self>) {
        let gui = &mut self.config.gui;
        match section {
            Section::Pinned => {
                if !gui.is_pinned(key) {
                    gui.toggle_pin(key);
                }
            }
            Section::Group(name) => {
                gui.pinned.retain(|k| k != key);
                gui.set_group(key, Some(name));
            }
            Section::Ungrouped => {
                gui.pinned.retain(|k| k != key);
                gui.set_group(key, None);
            }
        }
        self.config_changed(cx);
    }

    pub(super) fn toggle_pin(&mut self, key: &str, cx: &mut Context<Self>) {
        self.config.gui.toggle_pin(key);
        self.config_changed(cx);
    }

    pub(super) fn toggle_group(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.config.gui.groups.iter_mut().find(|g| g.name == name) {
            g.collapsed = !g.collapsed;
        }
        self.config_changed(cx);
    }

    pub(super) fn move_group(&mut self, name: &str, delta: i32, cx: &mut Context<Self>) {
        self.config.gui.move_group(name, delta);
        self.config_changed(cx);
    }

    pub(super) fn ask_remove_group(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let heading = format!("Delete the group \u{201c}{name}\u{201d}?");
        let name = name.to_string();
        let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.config.gui.remove_group(&name);
            this.config_changed(cx);
        };
        self.ask_delete(heading, "Its projects stay. You cannot undo this.", "Delete", run, window, cx);
    }

    fn config_changed(&mut self, cx: &mut Context<Self>) {
        self.save_config(cx);
        cx.notify();
    }

    /// Opens the dialog of a group name. `old` is the group to rename; `None` adds a group.
    /// `project` goes in the new group after the save.
    pub(super) fn open_group_dialog(
        &mut self,
        old: Option<String>,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = old.clone().unwrap_or_default();
        self.group_name_input.update(cx, |s, cx| s.set_value(name, window, cx));
        self.group_edit = Some((old, project));
        let spec = DialogSpec {
            width: DIALOG_W,
            title: |app, _, _| {
                let text = if matches!(app.group_edit, Some((Some(_), _))) { "Rename group" } else { "New group" };
                div().child(text).into_any_element()
            },
            body: |app, _, cx| app.render_group_dialog(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.group_name_input.update(cx, |s, cx| s.focus(window, cx));
    }

    fn render_group_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_sm().child("Name"))
            .child(Input::new(&self.group_name_input))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("group-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("group-save")
                            .label("Save")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.save_group(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Saves the group of the dialog in `config.toml`. An error goes to the toast.
    pub(super) fn save_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((old, project)) = self.group_edit.clone() else { return };
        let name = self.group_name_input.read(cx).value().trim().to_string();
        if let Err(e) = self.config.gui.save_group(old.as_deref(), &name) {
            self.error(e.to_string(), cx);
            return;
        }
        if let Some(key) = project {
            self.config.gui.pinned.retain(|k| *k != key);
            self.config.gui.set_group(&key, Some(&name));
        }
        self.group_edit = None;
        self.close_dialog_to_settings(window, cx);
        self.config_changed(cx);
    }

    /// Archives the project `key`. With open work, a dialog shows the list first (P-d20261230-8).
    pub(super) fn confirm_archive(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.svc.archive_pending(key).or_log("read.archive_pending") else { return };
        let change = ProjectChange::Archive(key.to_string());
        if pending.is_empty() {
            return self.apply_project_change(change, window, cx);
        }
        let note = format!("These agents and questions stop:\n{}", pending.join("\n"));
        self.open_project_confirm(change, "Archive the project with open work?".into(), note, window, cx);
    }

    /// Asks before the project `key` loses the repository `remote` (P-d20261230-9).
    pub(super) fn confirm_unlink(&mut self, key: &str, remote: &str, window: &mut Window, cx: &mut Context<Self>) {
        let change = ProjectChange::Unlink(key.to_string(), remote.to_string());
        let note = "Agents in its folder do not use this project any more.".to_string();
        self.open_project_confirm(change, format!("Unlink {remote}?"), note, window, cx);
    }

    fn open_project_confirm(
        &mut self,
        change: ProjectChange,
        heading: String,
        note: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_confirm = Some(ProjectConfirm { change, heading, note });
        let spec = DialogSpec {
            width: CONFIRM_W,
            title: |_, _, _| Self::title_part("Confirm"),
            body: |app, _, cx| app.render_project_confirm(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_project_confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = &self.project_confirm else { return div().into_any_element() };
        let button = match c.change {
            ProjectChange::Archive(_) => "Archive",
            ProjectChange::Unlink(..) => "Unlink",
        };
        v_flex()
            .gap_4()
            .py_2()
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child(c.heading.clone()))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(c.note.clone()))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("project-confirm-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(Button::new("project-confirm-ok").label(button).danger().small().on_click(cx.listener(
                        |this, _, window, cx| {
                            let Some(c) = this.project_confirm.take() else { return };
                            window.close_dialog(cx);
                            this.apply_project_change(c.change, window, cx);
                        },
                    ))),
            )
            .into_any_element()
    }

    fn apply_project_change(&mut self, change: ProjectChange, window: &mut Window, cx: &mut Context<Self>) {
        match change {
            ProjectChange::Archive(key) => {
                if self.write(cx, |svc| svc.archive_project(&key, true)) {
                    window.close_dialog(cx);
                }
            }
            ProjectChange::Unlink(key, remote) => {
                self.write(cx, |svc| svc.unlink_repo(&key, &remote));
            }
        }
        cx.notify();
    }

    /// Opens the dialog that deletes the project `key` with its tasks (G-93).
    pub(super) fn open_delete_project(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.projects.iter().chain(&self.archived_projects).find(|p| p.key == key) else { return };
        let tasks = self.svc.count_tasks(Some(p.id), "").or_log("read.count_tasks").unwrap_or_default();
        self.delete_project = Some(DeleteProject { key: p.key.clone(), name: p.name.clone(), tasks });
        self.delete_key_input.update(cx, |s, cx| s.set_value("", window, cx));
        let spec = DialogSpec {
            width: DIALOG_W,
            title: |_, _, _| div().child("Delete project").into_any_element(),
            body: |app, _, cx| app.render_delete_project(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.delete_key_input.update(cx, |s, cx| s.focus(window, cx));
    }

    /// `true` when the typed text is the key of the project of the delete dialog.
    fn delete_key_typed(&self, cx: &gpui::App) -> bool {
        let Some(d) = &self.delete_project else { return false };
        self.delete_key_input.read(cx).value().trim() == d.key
    }

    fn render_delete_project(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.delete_project else { return div().into_any_element() };
        let tasks = match d.tasks {
            0 => "The project has no tasks.".to_string(),
            1 => "1 task, its comments and its files go away.".to_string(),
            n => format!("{n} tasks, their comments and their files go away."),
        };
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child(format!("Delete project {}?", d.name)))
            .child(div().text_sm().text_color(muted).child(format!("{tasks} This cannot be undone.")))
            .child(div().text_sm().child(format!("Type {} to confirm.", d.key)))
            .child(Input::new(&self.delete_key_input))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("delete-project-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(
                        Button::new("delete-project-confirm")
                            .label("Delete project")
                            .danger()
                            .small()
                            .disabled(!self.delete_key_typed(cx))
                            .on_click(cx.listener(|this, _, window, cx| this.delete_project_now(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Deletes the project of the dialog with its tasks, when the typed key is correct.
    pub(super) fn delete_project_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.delete_key_typed(cx) {
            return;
        }
        let Some(key) = self.delete_project.as_ref().map(|d| d.key.clone()) else { return };
        if self.write(cx, |svc| svc.delete_project(&Actor::Human, &key, true)) {
            self.delete_project = None;
            self.config.gui.forget_project(&key);
            self.save_config(cx);
            window.close_dialog(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_keys_use_the_pins_then_the_groups() {
        let mut svc = kartaro_core::Service::open_in_memory().unwrap();
        for key in ["api", "web", "app", "ops"] {
            svc.create_project(key, key).unwrap();
        }
        let projects = svc.list_projects().unwrap();
        let mut gui = GuiConfig::default();
        gui.toggle_pin("ops");
        gui.save_group(None, "Work").unwrap();
        gui.set_group("web", Some("Work"));
        let keys = |query: &str| {
            let list = sections(&projects, &gui, query).into_iter().flat_map(|(_, list)| list);
            list.map(|p| p.key.clone()).collect::<Vec<_>>()
        };
        assert_eq!(keys(""), ["ops", "web", "api", "app"]);
        assert_eq!(keys("ap"), ["api", "app"]);
    }
}
