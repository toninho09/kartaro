//! The body of the "Settings" dialog: appearance, the waiting statuses and the settings of the current project.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonGroup, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::Input;
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, h_flex, v_flex};
use kartaro_core::config::ThemeChoice;
use kartaro_core::{Actor, Status};

use super::{KartaroApp, section_label};
use crate::theme;

impl KartaroApp {
    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut group = ButtonGroup::new("theme").outline().small();
        for (i, choice) in ThemeChoice::ALL.into_iter().enumerate() {
            let icon: Icon = match choice {
                ThemeChoice::Light => IconName::Sun.into(),
                ThemeChoice::Dark => IconName::Moon.into(),
                ThemeChoice::System => gpui_kit_assets::IconName::Monitor.into(),
            };
            group = group
                .child(Button::new(("theme", i)).icon(icon).label(theme::label(choice)).selected(self.theme == choice));
        }
        let group = group.on_click(cx.listener(|this, clicked: &Vec<usize>, window, cx| {
            if let Some(choice) = clicked.first().and_then(|i| ThemeChoice::ALL.get(*i)) {
                this.set_theme(*choice, window, cx);
            }
        }));

        let mut waiting = ButtonGroup::new("waiting-statuses").outline().small().multiple(true);
        for (i, status) in Status::ALL.into_iter().enumerate() {
            waiting = waiting.child(
                Button::new(("waiting", i))
                    .label(status.label())
                    .selected(self.config.gui.waiting_statuses.contains(&status)),
            );
        }
        let waiting =
            waiting.on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| this.set_waiting_statuses(clicked, cx)));

        let project = self.project().map(|p| {
            let key = p.key.clone();
            let archive_key = p.key.clone();
            let archived = p.archived;
            let mut repos = v_flex().gap_1();
            if p.repos.is_empty() {
                repos = repos.child(div().text_sm().text_color(cx.theme().muted_foreground).child("No repository"));
            }
            for r in &p.repos {
                repos = repos.child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall())
                        .child(div().truncate().child(r.clone())),
                );
            }
            v_flex()
                .gap_3()
                .child(section_label("Project", cx))
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child("Name"))
                        .child(
                            h_flex().gap_2().child(div().flex_1().child(Input::new(&self.project_name_input))).child(
                                Button::new("rename-project")
                                    .label("Save")
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| this.save_project_name(cx))),
                            ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Task IDs keep the key {}.", p.key)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex().flex_1().child(div().text_sm().child("Agents can finish")).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Agents can move tasks to Done and Closed."),
                            ),
                        )
                        .child(Switch::new("agents-finish").checked(p.agents_can_finish).on_click(cx.listener(
                            move |this, value: &bool, _, cx| {
                                let (key, value) = (key.clone(), *value);
                                this.write(cx, |svc| svc.set_agents_can_finish(&key, value));
                            },
                        ))),
                )
                .child(div().text_sm().child("Repositories"))
                .child(repos)
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("link-repo")
                                .icon(IconName::Folder)
                                .label("Link repository folder…")
                                .outline()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.pick_repo_folder(cx))),
                        )
                        .child(
                            Button::new("archive-project")
                                .label(if archived { "Unarchive" } else { "Archive" })
                                .outline()
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let key = archive_key.clone();
                                    if this.write(cx, |svc| svc.archive_project(&key, !archived)) && !archived {
                                        window.close_dialog(cx);
                                    }
                                })),
                        ),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("delete-project")
                            .icon(IconName::Delete)
                            .label(if self.confirm_delete_project {
                                "Click again to delete project"
                            } else {
                                "Delete project"
                            })
                            .danger()
                            .when(!self.confirm_delete_project, |b| b.ghost())
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.delete_project(window, cx))),
                    ),
                )
        });
        let columns = self.project().map(|p| {
            let key = p.key.clone();
            let list = self.config.gui.columns_for(&key);
            let mut section = v_flex().gap_2().child(section_label("Columns", cx)).child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "The visible columns in their order. A hidden column shows as a thin strip on the board; a click on the strip shows it again.",
                ),
            );
            for status in Status::ALL {
                let position = list.iter().position(|s| *s == status);
                let mut row = h_flex().gap_2().items_center().child(
                    Checkbox::new(("column", status.index()))
                        .checked(position.is_some())
                        .label(status.label())
                        .on_click(cx.listener({
                            let key = key.clone();
                            let list = list.clone();
                            move |this, value: &bool, _, cx| {
                                let mut next = list.clone();
                                if *value {
                                    if !next.contains(&status) {
                                        let pos =
                                            next.iter().position(|s| s.index() > status.index()).unwrap_or(next.len());
                                        next.insert(pos, status);
                                    }
                                } else {
                                    next.retain(|s| *s != status);
                                }
                                this.save_columns(&key, next, cx);
                            }
                        })),
                );
                row = row.child(div().flex_1());
                if let Some(pos) = position {
                    row = row
                        .child(
                            Button::new(("column-up", status.index()))
                                .icon(IconName::ArrowUp)
                                .ghost()
                                .xsmall()
                                .disabled(pos == 0)
                                .on_click(cx.listener({
                                    let key = key.clone();
                                    let list = list.clone();
                                    move |this, _, _, cx| {
                                        if pos > 0 {
                                            let mut next = list.clone();
                                            next.swap(pos, pos - 1);
                                            this.save_columns(&key, next, cx);
                                        }
                                    }
                                })),
                        )
                        .child(
                            Button::new(("column-down", status.index()))
                                .icon(IconName::ArrowDown)
                                .ghost()
                                .xsmall()
                                .disabled(pos + 1 == list.len())
                                .on_click(cx.listener({
                                    let key = key.clone();
                                    let list = list.clone();
                                    move |this, _, _, cx| {
                                        if pos + 1 < list.len() {
                                            let mut next = list.clone();
                                            next.swap(pos, pos + 1);
                                            this.save_columns(&key, next, cx);
                                        }
                                    }
                                })),
                        );
                }
                section = section.child(row);
            }
            section.into_any_element()
        });
        let archived_projects = self.svc.list_archived_projects().unwrap_or_default();
        let archived_section = (!archived_projects.is_empty()).then(|| {
            v_flex().gap_2().child(section_label("Archived projects", cx)).children(archived_projects.into_iter().map(
                |p| {
                    let key = p.key.clone();
                    let id = p.id as u64;
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().text_sm().truncate().child(format!("{} ({})", p.name, p.key)))
                        .child(Button::new(("unarchive", id)).label("Unarchive").outline().small().on_click(
                            cx.listener(move |this, _, _, cx| {
                                let key = key.clone();
                                this.write(cx, |svc| svc.archive_project(&key, false));
                            }),
                        ))
                },
            ))
        });
        v_flex()
            .gap_6()
            .pb_2()
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("Appearance", cx))
                    .child(div().text_sm().child("Theme"))
                    .child(group),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("Waiting for me", cx))
                    .child(div().text_sm().child("Statuses that wait for you"))
                    .child(waiting)
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                        "The menu bar count, the Dock badge, the notifications and \"Waiting for me\" use this list.",
                    )),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("My tasks", cx))
                    .child(div().text_sm().child("Query for \"My tasks\""))
                    .child(
                        h_flex().gap_2().child(div().flex_1().child(Input::new(&self.my_tasks_input))).child(
                            Button::new("save-my-tasks")
                                .label("Save")
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.save_my_tasks_query(cx))),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Uses the search syntax. An empty query hides the view."),
                    ),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("Quick add", cx))
                    .child(div().text_sm().child("Global shortcut"))
                    .child(
                        h_flex().gap_2().child(div().flex_1().child(Input::new(&self.quick_add_input))).child(
                            Button::new("save-quick-add")
                                .label("Save")
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.save_quick_add(cx))),
                        ),
                    )
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                        "Opens a small window that adds a card to Backlog. Use a modifier and a key, for example cmd-shift-k. Empty turns it off.",
                    )),
            )
            .children(project)
            .children(columns)
            .children(archived_section)
            .into_any_element()
    }

    pub(super) fn save_project_name(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let name = self.project_name_input.read(cx).value().trim().to_string();
        self.write(cx, |svc| svc.rename_project(&key, &name));
    }

    pub(super) fn delete_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_delete_project {
            self.confirm_delete_project = true;
            return cx.notify();
        }
        self.confirm_delete_project = false;
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        if self.write(cx, |svc| svc.delete_project(&Actor::Human, &key, false)) {
            window.close_dialog(cx);
        }
    }
}
