//! The page Log of Settings: the service log (A-29) with a filter, and the level that it records.
//! One log file gives each error a trace, also when it does not stop the caller.
//! Doc: docs/gui/settings/agents.md

use std::time::{Duration, SystemTime};

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, Hsla, Task, div, uniform_list};
use gpui_component::button::Button;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use kartaro_core::db;
use kartaro_core::journal::{self, Entry, Level};

use super::{SettingsPage, choice, hint, page, rows, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme;
use crate::theme::px;

/// The most lines that the page shows.
const LINES: usize = 1000;
/// The time between two looks at the file while the page is open.
const LOOK: Duration = Duration::from_secs(2);
/// The height of the list and of one line.
const LIST_H: f32 = 300.;
const LINE_H: f32 = 24.;

/// The data of the page. A background thread reads the file.
pub(in crate::app) struct LogView {
    /// The page shows this level and the more important ones.
    level: Level,
    /// The newest line is the first one.
    entries: Vec<Entry>,
    picked: Option<Entry>,
    error: Option<String>,
    search: Entity<InputState>,
    /// The loop that reads the file. A new loop stops the old one.
    look: Option<Task<()>>,
}

impl LogView {
    pub(in crate::app) fn new(search: Entity<InputState>) -> Self {
        Self { level: Level::Info, entries: Vec::new(), picked: None, error: None, search, look: None }
    }
}

fn name(level: Level) -> &'static str {
    match level {
        Level::Error => "Error",
        Level::Warn => "Warn",
        Level::Info => "Info",
        Level::Debug => "Debug",
    }
}

fn color(level: Level, cx: &gpui::App) -> Hsla {
    match level {
        Level::Error => cx.theme().danger,
        Level::Warn => theme::question_color(),
        Level::Info => theme::hex(theme::ACCENT),
        Level::Debug => cx.theme().muted_foreground,
    }
}

/// `2026-12-22 23:20:10` from the time of a line.
fn short_time(at: &str) -> String {
    at.get(..19).unwrap_or(at).replace('T', " ")
}

/// A line as text, for the clipboard.
fn full_text(e: &Entry) -> String {
    format!("{} {} {} {} {} {}\n{}", e.at, e.level.as_str(), e.source, e.pid, e.op, e.reference, e.text)
}

impl KartaroApp {
    /// Reads the log now and then each `LOOK`, while the page is open.
    pub(in crate::app) fn watch_log(&mut self, cx: &mut Context<Self>) {
        let (level, text) = (self.log.level, self.log.search.read(cx).value().to_string());
        self.log.look = Some(cx.spawn(async move |this, cx| {
            let mut seen: Option<(u64, Option<SystemTime>)> = None;
            loop {
                let text = text.clone();
                let read = cx.background_spawn(async move {
                    let home = db::home_dir();
                    let now = journal::path(&home).metadata().ok().map(|m| (m.len(), m.modified().ok()));
                    // The same file has the same lines.
                    let same = now.is_some() && now == seen;
                    (now, (!same).then(|| journal::read_last(&home, level, &text, LINES)))
                });
                let (now, result) = read.await;
                seen = now;
                let open = this.update(cx, |this, cx| {
                    match result {
                        Some(Ok(entries)) => {
                            this.log.entries = entries;
                            this.log.error = None;
                            cx.notify();
                        }
                        Some(Err(e)) => {
                            this.log.error = Some(e.to_string());
                            cx.notify();
                        }
                        None => {}
                    }
                    this.settings_open && this.settings_page == SettingsPage::Log
                });
                if !open.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        }));
    }

    fn render_log_line(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = self.log.entries.get(i)?;
        let picked = self.log.picked.as_ref() == Some(e);
        let (muted, muted_fg) = (cx.theme().muted, cx.theme().muted_foreground);
        let fixed = |w: f32| div().w(px(w)).flex_none().truncate();
        Some(
            h_flex()
                .id(("log-line", i))
                .h(px(LINE_H))
                .w_full()
                .gap_2()
                .px_2()
                .text_xs()
                .cursor_pointer()
                .when(picked, |d| d.bg(theme::hex(theme::ACCENT).opacity(0.14)))
                .hover(move |d| d.bg(muted))
                .child(fixed(120.).text_color(muted_fg).child(short_time(&e.at)))
                .child(fixed(40.).text_color(color(e.level, cx)).child(name(e.level)))
                .child(fixed(28.).text_color(muted_fg).child(e.source.clone()))
                .child(fixed(110.).child(e.op.clone()))
                .child(fixed(70.).text_color(muted_fg).child(e.reference.clone()))
                .child(div().flex_1().min_w_0().truncate().child(e.text.replace('\n', " ")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.log.picked = this.log.entries.get(i).cloned();
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    pub(super) fn render_log_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.log;
        let mut levels = h_flex().gap_1();
        for (i, level) in Level::ALL.into_iter().enumerate() {
            let button = choice(("log-show", i), name(level), view.level == level);
            levels = levels.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.log.level = level;
                this.watch_log(cx);
                cx.notify();
            })));
        }
        let filter = h_flex()
            .py_2()
            .gap_2()
            .child(levels)
            .child(div().flex_1().min_w_0().child(Input::new(&view.search).small()))
            .child(
                Button::new("log-file")
                    .label("Open file")
                    .small()
                    .outline()
                    .on_click(|_, _, cx| cx.open_with_system(&journal::path(&db::home_dir()))),
            );
        let list = match (&view.error, view.entries.is_empty()) {
            (Some(e), _) => hint(format!("Cannot read the log: {e}"), cx),
            (None, true) => hint("No line for this filter.", cx),
            _ => uniform_list(
                "log-lines",
                view.entries.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range.filter_map(|i| this.render_log_line(i, cx)).collect::<Vec<_>>()
                }),
            )
            .h_full()
            .into_any_element(),
        };
        let mut lines = v_flex().child(filter).child(div().h(px(LIST_H)).min_h_0().child(list));
        if let Some(e) = &view.picked {
            let copy = full_text(e);
            lines =
                lines.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .py_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(div().flex_1().min_w_0().text_xs().child(full_text(e)))
                        .child(
                            Button::new("log-copy").label("Copy").small().outline().on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                            }),
                        ),
                );
        }
        let mut record = h_flex().gap_1();
        for (i, level) in Level::ALL.into_iter().enumerate() {
            let button = choice(("log-record", i), name(level), self.config.log_level == level);
            record = record.child(button.on_click(cx.listener(move |this, _, _, cx| {
                this.config.log_level = level;
                this.save_config(cx);
                journal::set_level(level);
                cx.notify();
            })));
        }
        let record = rows(
            [
                setting_row(
                    "Record from",
                    Some("This level and the more important ones. Debug also has each read of an agent."),
                    record,
                    cx,
                ),
                hint("The agents that are connected now use a new level after they connect again.", cx),
            ],
            cx,
        );
        page([
            settings_group(Icon::new(gpui_kit_assets::IconName::ScrollText), "Service log", lines, cx),
            settings_group(Icon::new(gpui_kit_assets::IconName::Settings2), "Level", record, cx),
        ])
    }
}
