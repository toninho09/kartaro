//! More than one board window in one process (G-158). The main window owns the work of the process:
//! the dispatcher, the terminals, the pages of the plans, the socket, the tray icon and the notifications.
//! An extra window is a board with its own view, dialogs and Undo.
//! Doc: docs/gui/system/windows-notifications.md

use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{AnyWindowHandle, App, AsyncApp, Bounds, Context, Entity, Global, Pixels, WeakEntity, Window, point};
use gpui_component::Root;
use kartaro_core::config::Config;
use kartaro_core::conflicts::Conflicts;
use kartaro_core::{Service, db, journal};

use super::KartaroApp;
use super::alerts::Alerts;
use super::away::Away;
use super::floating::FloatingWindow;
use super::navigation::Place;
use crate::RunOptions;
use crate::terminal::TerminalSession;

/// The distance between a new window and the window that opens it.
const CASCADE: f32 = 40.;

/// A board window and its state.
#[derive(Clone)]
pub(crate) struct BoardWindow {
    pub window: AnyWindowHandle,
    pub app: WeakEntity<KartaroApp>,
}

/// What a new extra window needs.
pub(crate) struct Extra {
    pub(super) main: BoardWindow,
    /// The first view and its project.
    pub(super) place: Place,
}

/// All the board windows of the process.
struct Boards {
    main: BoardWindow,
    extras: Vec<BoardWindow>,
}

impl Global for Boards {}

/// The state that only the dispatcher of the main window calculates.
pub(super) struct Flow {
    run_waiting: HashMap<i64, String>,
    queue_order: Vec<i64>,
    next_cards: HashSet<i64>,
    quiet_runs: HashMap<i64, i64>,
    conflicts: Conflicts,
}

/// Registers the main window. The process has one.
pub(crate) fn register_main(app: &Entity<KartaroApp>, window: AnyWindowHandle, cx: &mut App) {
    cx.set_global(Boards { main: BoardWindow { window, app: app.downgrade() }, extras: Vec::new() });
}

/// `true` when `window` is the main window.
pub(crate) fn is_main(window: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Boards>().is_some_and(|b| b.main.window.window_id() == window)
}

/// The main window of this moment. It changes when the user closes it (`hand_over`).
pub(crate) fn main_board(cx: &App) -> Option<BoardWindow> {
    cx.try_global::<Boards>().map(|b| b.main.clone())
}

/// Runs `action` on the state of the main window. The loops of the process use it, because they live
/// longer than a window. `None` when the app has no main window.
pub(super) fn update_main<R>(
    cx: &mut AsyncApp,
    action: impl FnOnce(&mut KartaroApp, &mut Context<KartaroApp>) -> R,
) -> Option<R> {
    cx.update(|cx| main_board(cx)?.app.update(cx, action).ok())
}

/// cmd-q and "Quit Kartaro". With running terminals (G-87) or a text that is not saved (G-171), the main
/// window asks first. Call it after all updates (`defer`), because it updates each board window.
pub(crate) fn quit(cx: &mut App) {
    let Some(boards) = cx.try_global::<Boards>() else { return cx.quit() };
    let main = boards.main.clone();
    let all: Vec<BoardWindow> = boards.extras.iter().chain([&main]).cloned().collect();
    for board in all {
        let _ = board.window.update(cx, |_, window, cx| {
            let _ = board.app.update(cx, |app, cx| app.save_open_limits(window, cx));
        });
    }
    if !main.app.upgrade().is_some_and(|app| app.read(cx).asks_before_quit(cx)) {
        return cx.quit();
    }
    crate::menubar::show(cx);
    let _ = main.window.update(cx, |_, window, cx| main.app.update(cx, |app, cx| app.ask_quit(window, cx)));
}

/// The close button of the title bar.
pub(super) fn close(window: &mut Window, cx: &mut App) {
    if should_close(window, cx) {
        window.remove_window();
    }
}

/// The answer to a request to close a board window. An extra window closes alone.
pub(crate) fn should_close(window: &mut Window, cx: &mut App) -> bool {
    let id = window.window_handle().window_id();
    if is_main(id, cx) {
        cx.defer(crate::menubar::close_main);
        return false;
    }
    let board = cx.try_global::<Boards>().and_then(|b| b.extras.iter().find(|b| b.window.window_id() == id));
    board.cloned().is_none_or(|b| b.app.update(cx, |app, cx| app.can_leave(window, cx)).unwrap_or(true))
}

/// Forgets a closed extra window.
pub(crate) fn window_closed(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Boards>() {
        cx.global_mut::<Boards>().extras.retain(|b| b.window.window_id() != id);
    }
}

/// What the close button of the main window did.
#[allow(dead_code, reason = "macOS hides the main window")]
pub(crate) enum HandOver {
    /// No other window is open.
    Alone,
    /// The window has work that must end first. It stays open.
    Busy,
    /// This window is the main window now. The old one is closed.
    To(BoardWindow),
}

/// Closes the main window and makes the newest extra window the main one. The terminals and the agents
/// continue to work.
#[allow(dead_code, reason = "macOS hides the main window")]
pub(crate) fn hand_over(cx: &mut App) -> HandOver {
    let Some(boards) = cx.try_global::<Boards>() else { return HandOver::Alone };
    let old = boards.main.clone();
    let Some(next) = boards.extras.iter().rfind(|b| b.app.upgrade().is_some()).cloned() else {
        return HandOver::Alone;
    };
    let work = old.window.update(cx, |_, window, cx| {
        old.app.update(cx, |app, cx| app.can_leave(window, cx).then(|| app.give_work())).ok().flatten()
    });
    let Ok(Some(work)) = work else { return HandOver::Busy };
    let boards = cx.global_mut::<Boards>();
    boards.main = next.clone();
    boards.extras.retain(|b| b.window != next.window);
    for app in extras(cx) {
        app.update(cx, |app, _| app.main = Some(next.clone()));
    }
    let _ = next.app.update(cx, |app, cx| app.take_work(work, cx));
    let _ = next.window.update(cx, |_, window, _| window.activate_window());
    let _ = old.window.update(cx, |_, window, _| window.remove_window());
    HandOver::To(next)
}

/// The state of the process that goes to the next main window.
struct Work {
    terminals: Vec<Entity<TerminalSession>>,
    plan_finishing: Vec<i64>,
    alerts: Alerts,
    stalled: Option<HashSet<i64>>,
    away: Away,
    floating: Option<(AnyWindowHandle, Entity<FloatingWindow>)>,
    floating_at: (Option<f32>, Option<f32>),
}

/// The open extra windows.
fn extras(cx: &App) -> Vec<Entity<KartaroApp>> {
    cx.try_global::<Boards>().map(|b| b.extras.iter().filter_map(|b| b.app.upgrade()).collect()).unwrap_or_default()
}

/// The config that a window takes from another window. The position of the floating window is
/// not in `config.toml` before the quit, so each window keeps its value.
fn shared_config(own: &Config, mut new: Config) -> Config {
    (new.gui.floating_x, new.gui.floating_y) = (own.gui.floating_x, own.gui.floating_y);
    new
}

/// The title of an extra window.
fn title_of(view: Option<&str>) -> String {
    view.map_or_else(|| "Kartaro".into(), |view| format!("{view} — Kartaro"))
}

impl KartaroApp {
    pub(super) fn is_extra(&self) -> bool {
        self.main.is_some()
    }

    /// The state of the main window, when this window is an extra one.
    pub(super) fn main_app(&self) -> Option<Entity<KartaroApp>> {
        self.main.as_ref()?.app.upgrade()
    }

    /// In an extra window: runs `action` in the main window after this update, shows that window and
    /// returns `true`. In the main window: returns `false`, and the caller does the work.
    pub(super) fn in_main(
        &self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut KartaroApp, &mut Window, &mut Context<KartaroApp>) + 'static,
    ) -> bool {
        let Some(main) = self.main.clone() else { return false };
        cx.defer(move |cx| {
            crate::menubar::show(cx);
            let _ = main.window.update(cx, |_, window, cx| {
                window.activate_window();
                main.app.update(cx, |app, cx| {
                    // The write of the extra window is not in the main window yet.
                    app.reload(cx);
                    action(app, window, cx);
                })
            });
        });
        true
    }

    /// Opens an extra window that shows `place`.
    pub(super) fn open_board_window(&mut self, place: Place, window: &Window, cx: &mut Context<Self>) {
        let svc = match Service::open(&db::default_db_path()) {
            Ok(svc) => svc,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let (config, theme, own) = (self.config.clone(), self.theme, window.bounds());
        let bounds: Bounds<Pixels> = Bounds::new(own.origin + point(gpui::px(CASCADE), gpui::px(CASCADE)), own.size);
        // The new window reads the state of the main window, so it opens after this update.
        cx.defer(move |cx| {
            let Some(main) = cx.try_global::<Boards>().map(|b| b.main.clone()) else { return };
            let opts = RunOptions { theme: Some(theme), ..Default::default() };
            let opened = cx.open_window(crate::board_options(bounds), move |window, cx| {
                let extra = Extra { main, place };
                let board = cx.new(|cx| KartaroApp::new(svc, Ok(config), opts, Some(extra), window, cx));
                window.on_window_should_close(cx, should_close);
                let boards = cx.global_mut::<Boards>();
                boards.extras.push(BoardWindow { window: window.window_handle(), app: board.downgrade() });
                cx.new(|cx| Root::new(board, window, cx))
            });
            cx.spawn(async move |_| {
                if let Err(e) = opened.await {
                    journal::error("window.open", "", format!("{e:#}"));
                }
            })
            .detach();
        });
    }

    /// `false` when the window must stay: it saves the result of a git command, its draft of a plan
    /// was not saved, or the user must answer the question about a text that is not saved (G-171).
    fn can_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.git_work > 0 {
            self.notice("Wait for the end of the merge or the revert, then close the window", cx);
            return false;
        }
        if !self.save_plan_page(cx) {
            return false;
        }
        self.save_open_limits(window, cx);
        if std::mem::take(&mut self.leaving) || !self.has_unsaved_text(cx) {
            return true;
        }
        self.ask_leave(window, cx);
        false
    }

    /// `true` when this window has a text that goes away with it.
    fn has_unsaved_text(&self, cx: &App) -> bool {
        self.has_unsaved_changes(cx)
            || self.memory_has_changes(cx)
            || self.team_has_changes(cx)
            || self.has_message_text(cx)
    }

    /// `true` when a board window has a text that is not saved.
    pub(super) fn any_unsaved_text(&self, cx: &App) -> bool {
        self.has_unsaved_text(cx) || extras(cx).iter().any(|app| app.read(cx).has_unsaved_text(cx))
    }

    fn ask_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second click on the close button while the question is open.
        if self.quit_asked.upgrade().is_some() {
            return;
        }
        let open = std::rc::Rc::new(());
        self.quit_asked = std::rc::Rc::downgrade(&open);
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            drop(open);
            this.leaving = true;
            // `close` updates this state again.
            window.defer(cx, close);
        };
        self.ask_delete("Close the window?", "It has text that is not saved.", "Close", run, window, cx);
    }

    fn give_work(&mut self) -> Work {
        Work {
            terminals: std::mem::take(&mut self.terminals),
            plan_finishing: std::mem::take(&mut self.plan_finishing),
            alerts: std::mem::take(&mut self.alerts),
            stalled: self.stalled.take(),
            away: std::mem::take(&mut self.away),
            floating: self.floating.take(),
            floating_at: (self.config.gui.floating_x, self.config.gui.floating_y),
        }
    }

    /// Makes this window the main one.
    fn take_work(&mut self, work: Work, cx: &mut Context<Self>) {
        self.main = None;
        for session in &work.terminals {
            self.watch_terminal(session, cx);
        }
        self.terminals = work.terminals;
        self.plan_finishing = work.plan_finishing;
        self.alerts = work.alerts;
        self.stalled = work.stalled;
        self.away = work.away;
        (self.config.gui.floating_x, self.config.gui.floating_y) = work.floating_at;
        if let Some((_, view)) = &work.floating {
            let app = cx.weak_entity();
            view.update(cx, |view, _| view.set_app(app));
        }
        self.floating = work.floating;
        self.sync_terminal_visible(cx);
        // The reload reads this state again, so it runs after the window is the main one.
        self.reload(cx);
        cx.notify();
    }

    /// Sets the title of the window. An extra window shows its project.
    pub(super) fn sync_window_title(&mut self, window: &mut Window) {
        let title = title_of(self.project().filter(|_| self.is_extra()).map(|p| p.name.as_str()));
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    /// Gives the config of this window to the other windows. Without this, the next save of
    /// another window writes its old values.
    pub(super) fn share_config(&self, cx: &mut Context<Self>) {
        let own = cx.entity_id();
        let mut others = extras(cx);
        others.extend(self.main_app());
        others.retain(|app| app.entity_id() != own);
        if others.is_empty() {
            return;
        }
        let config = self.config.clone();
        cx.defer(move |cx| {
            for app in others {
                app.update(cx, |app, cx| app.take_config(config.clone(), cx));
            }
            cx.refresh_windows();
        });
    }

    fn take_config(&mut self, config: Config, cx: &mut Context<Self>) {
        // A saved filter can have a new index, so the view is found again by its name.
        let place = self.place();
        if config.gui.theme != self.config.gui.theme {
            self.theme = config.gui.theme;
        }
        let zoomed = config.gui.zoom() != self.config.gui.zoom();
        self.config = shared_config(&self.config, config);
        if zoomed {
            self.reset_lanes();
        }
        self.restore_place(&place, cx);
    }

    pub(super) fn flow(&self) -> Flow {
        Flow {
            run_waiting: self.run_waiting.clone(),
            queue_order: self.queue_order.clone(),
            next_cards: self.next_cards.clone(),
            quiet_runs: self.quiet_runs.clone(),
            conflicts: self.conflicts.clone(),
        }
    }

    pub(super) fn take_flow(&mut self, flow: Flow) {
        self.run_waiting = flow.run_waiting;
        self.queue_order = flow.queue_order;
        self.next_cards = flow.next_cards;
        self.quiet_runs = flow.quiet_runs;
        self.conflicts = flow.conflicts;
    }

    /// Gives the result of the dispatcher to the extra windows.
    pub(super) fn share_flow(&self, cx: &mut Context<Self>) {
        for app in extras(cx) {
            let flow = self.flow();
            cx.defer(move |cx| {
                app.update(cx, |app, cx| {
                    app.take_flow(flow);
                    app.reload_agents();
                    cx.notify();
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_config_keeps_the_position_of_the_floating_window() {
        let (mut own, mut new) = (Config::default(), Config::default());
        own.gui.floating_x = Some(10.);
        new.gui.floating_x = Some(99.);
        new.gui.my_tasks_query = "tag:x".into();
        let config = shared_config(&own, new);
        assert_eq!(config.gui.floating_x, Some(10.));
        assert_eq!(config.gui.my_tasks_query, "tag:x");
    }

    #[test]
    fn the_title_has_the_project() {
        assert_eq!(title_of(Some("API")), "API — Kartaro");
        assert_eq!(title_of(None), "Kartaro");
    }
}
