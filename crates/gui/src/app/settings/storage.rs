//! The page Storage of Settings (P-53): the space in use, the limit and the cleanup.
//! Doc: docs/gui/settings/agents.md

use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::button::Button;
use gpui_component::{Disableable, Icon, IconName, Sizable, h_flex};
use kartaro_core::config::{CLEANUP_DAYS, STORAGE_LIMITS_MB};
use kartaro_core::{Actor, Cleanup, Error, Service, StorageUse, db, size_text};

use super::{choice, hint, page, rows, setting_row, settings_group};
use crate::app::KartaroApp;

/// The time between two looks at the limit.
const LOOK: Duration = Duration::from_secs(24 * 3600);

/// The data of the page. A background thread reads it.
#[derive(Default)]
pub(in crate::app) struct StorageView {
    used: Option<StorageUse>,
    /// What the cleanup deletes now.
    preview: Option<Cleanup>,
    busy: bool,
}

fn bytes(size: u64) -> String {
    size_text(i64::try_from(size).unwrap_or(i64::MAX))
}

fn limit_text(mb: u64) -> String {
    match mb {
        0 => "No limit".into(),
        mb if mb % 1024 == 0 => format!("{} GB", mb / 1024),
        mb => format!("{mb} MB"),
    }
}

fn cleanup_text(c: &Cleanup) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!("{} archived card{} and {} file{} ({})", c.cards, s(c.cards), c.files, s(c.files), bytes(c.bytes))
}

impl KartaroApp {
    /// Warns when the data folder is larger than the limit, at the start and each day.
    pub(in crate::app) fn start_storage_check(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |_, cx| {
            loop {
                let used = cx.background_spawn(async {
                    Service::open(&db::default_db_path()).map(|svc| svc.storage_use(false).counted())
                });
                let used = used.await.unwrap_or(0);
                let shown = crate::app::windows::update_main(cx, |this, cx| {
                    let limit = this.config.storage_limit_mb;
                    if limit > 0 && used > limit * 1024 * 1024 {
                        let text = format!(
                            "Kartaro uses {}, more than the limit of {}. Clean up in Settings → Storage.",
                            bytes(used),
                            limit_text(limit)
                        );
                        this.notice(text, cx);
                    }
                });
                if shown.is_none() {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    /// Reads the space and the preview of the cleanup again.
    pub(in crate::app) fn refresh_storage(&mut self, cx: &mut Context<Self>) {
        self.storage.preview = None;
        let days = self.config.cleanup_days;
        let read = cx.background_spawn(async move {
            let svc = Service::open(&db::default_db_path())?;
            Ok::<_, Error>((svc.storage_use(true), svc.cleanup_preview(days)?))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                // The human selected another age during the read.
                if this.config.cleanup_days != days {
                    return;
                }
                match result {
                    Ok((used, preview)) => {
                        this.storage.used = Some(used);
                        this.storage.preview = Some(preview);
                        cx.notify();
                    }
                    Err(e) => this.error(e.to_string(), cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_clean_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = &self.storage.preview else { return };
        let note = format!("This deletes {}. You cannot undo this.", cleanup_text(preview));
        let run = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.clean_up(cx);
        self.ask_delete("Clean up old content?", note, "Delete", run, window, cx);
    }

    fn clean_up(&mut self, cx: &mut Context<Self>) {
        self.storage.busy = true;
        let days = self.config.cleanup_days;
        let work = cx.background_spawn(async move {
            let mut svc = Service::open(&db::default_db_path())?;
            let before = svc.storage_use(false).counted();
            let done = svc.clean_up(&Actor::Human, days)?;
            Ok::<_, Error>((done, before.saturating_sub(svc.storage_use(false).counted())))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.storage.busy = false;
                match result {
                    Ok((done, freed)) => {
                        let text = format!("Deleted {}. {} are free.", cleanup_text(&done), bytes(freed));
                        this.notice(text, cx);
                    }
                    Err(e) => this.error(format!("the cleanup failed: {e}"), cx),
                }
                this.refresh_storage(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_storage_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.storage;
        let size = |get: fn(&StorageUse) -> u64| {
            div().text_sm().child(view.used.as_ref().map_or("…".to_string(), |used| bytes(get(used))))
        };
        let space = rows(
            [
                setting_row("Database", Some("The cards, the comments and the diffs."), size(|u| u.database), cx),
                setting_row("Attachments and images", None, size(|u| u.files), cx),
                setting_row("Scripts and logs of the agents", None, size(|u| u.runs), cx),
                setting_row("Service log", None, size(|u| u.logs), cx),
                setting_row(
                    "Backups",
                    Some("Deleted cards stay in the backups for up to 7 days."),
                    size(|u| u.backups),
                    cx,
                ),
                setting_row("Total", None, size(StorageUse::counted), cx),
                setting_row(
                    "Worktrees",
                    Some("Not in the total. Kartaro removes a worktree when its card is finished."),
                    size(|u| u.worktrees),
                    cx,
                ),
            ],
            cx,
        );
        let mut limits = h_flex().gap_1();
        for (i, mb) in STORAGE_LIMITS_MB.into_iter().enumerate() {
            limits = limits.child(
                choice(("storage-limit", i), limit_text(mb), self.config.storage_limit_mb == mb).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.config.storage_limit_mb = mb;
                        this.save_config(cx);
                        cx.notify();
                    },
                )),
            );
        }
        let limit = setting_row(
            "Warn above",
            Some("Kartaro shows a message at the start and each day. It deletes nothing."),
            limits,
            cx,
        );
        let mut ages = h_flex().gap_1();
        for (i, days) in CLEANUP_DAYS.into_iter().enumerate() {
            let button = choice(("cleanup-days", i), format!("{days} days"), self.config.cleanup_days == days);
            ages = ages.child(button.disabled(view.busy).on_click(cx.listener(move |this, _, _, cx| {
                this.config.cleanup_days = days;
                this.save_config(cx);
                this.refresh_storage(cx);
            })));
        }
        let empty = view.preview.as_ref().is_none_or(|c| c.cards == 0 && c.files == 0);
        let label = if view.busy { "Cleaning up…" } else { "Clean up old content…" };
        let button = Button::new("clean-up").label(label).outline().small().disabled(view.busy || empty);
        let text = match &view.preview {
            None => "Looking for old content…".to_string(),
            Some(_) if empty => "There is nothing to delete.".to_string(),
            Some(c) => format!("Deletes {}. This cannot be undone.", cleanup_text(c)),
        };
        let cleanup = rows(
            [
                setting_row(
                    "Cards archived for more than",
                    Some("With their subtasks, comments and attachments, in all the projects."),
                    ages,
                    cx,
                ),
                setting_row(
                    text,
                    None,
                    button.on_click(cx.listener(|this, _, window, cx| this.ask_clean_up(window, cx))),
                    cx,
                ),
                hint(
                    "The cleanup also deletes the files that no card uses, and the scripts and logs of the agents that ended. The costs of the project stay.",
                    cx,
                ),
            ],
            cx,
        );
        page([
            settings_group(Icon::new(gpui_kit_assets::IconName::Archive), "Clean up", cleanup, cx),
            settings_group(Icon::new(gpui_kit_assets::IconName::Database), "Space in use", space, cx),
            settings_group(IconName::Bell.into(), "Limit", limit, cx),
        ])
    }
}
