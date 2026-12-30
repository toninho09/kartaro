//! kartaro-gui: the native board window (GPUI).
//! Doc: docs/architecture/crates.md

mod app;
mod notify;
mod platform;
mod socket;
mod sound;
mod terminal;
mod theme;
// platform-check: allow. Screenshots are for development only.
#[cfg(all(feature = "screenshot", target_os = "linux"))]
mod x11_shot;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::{
    App, Bounds, Context, FontWeight, Pixels, Window, WindowBounds, WindowId, WindowOptions, div, point, prelude::*,
    px, size,
};
use gpui_component::{ActiveTheme, Root, TitleBar, v_flex};
use kartaro_core::Service;
use kartaro_core::config::{self, Config, GuiConfig, ThemeChoice};
use kartaro_core::db;

use platform::menubar;

/// Options for `run`.
#[derive(Default)]
pub struct RunOptions {
    /// Print the time to the first frame.
    pub started: Option<Instant>,
    /// Save a PNG of the window to this path, then quit. Needs the `screenshot` feature.
    pub screenshot: Option<PathBuf>,
    /// Open the panel of this task (for example `api#3`) before the screenshot.
    pub open: Option<String>,
    /// Select these task IDs before the screenshot (for example `api#1,api#2`).
    pub select: Vec<String>,
    /// Group the board before the screenshot: `priority`, `owner` or `tag`.
    pub group: Option<String>,
    /// Put this text in the filter box before the screenshot.
    pub filter: Option<String>,
    /// Open the activity panel before the screenshot.
    pub activity: bool,
    /// Show the board of this project key.
    pub project: Option<String>,
    /// Use this theme for this run only. The GUI does not save it.
    pub theme: Option<ThemeChoice>,
    /// Scroll the first column for 3 s after the first frame, then print the frame intervals.
    pub bench_scroll: bool,
    /// Print the time of each change of the database and of the reload that follows.
    pub bench_poll: bool,
}

/// The start of the process, when `--timing` is on.
static START: OnceLock<Instant> = OnceLock::new();

/// Prints the time from the start of the process. It prints only when `--timing` is on.
pub fn mark(label: &str) {
    if let Some(started) = START.get() {
        eprintln!("kartaro: {label} after {} ms", started.elapsed().as_millis());
    }
}

/// The window that shows why the board cannot open (G-d20261230-12). A start from the desktop has no
/// terminal for the error.
pub fn run_error(message: String) {
    gpui_platform::application().with_assets(theme::Assets).run(move |cx: &mut App| {
        gpui_component::init(cx);
        theme::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(560.), px(240.)), cx);
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title("Kartaro");
            let view = cx.new(|_| StartError(message));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

struct StartError(String);

impl Render for StartError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(div().font_weight(FontWeight::MEDIUM).child("Kartaro cannot open the board"))
            .child(div().text_sm().child(self.0.clone()))
    }
}

/// Opens the board window and runs until the user quits.
// decisions (P-01)
pub fn run(svc: Service, opts: RunOptions) {
    // A second GUI shows the window of the first GUI and quits (G-65). The lock file decides,
    // also when the first GUI is busy and does not reply to `show` in time.
    // A screenshot process takes no lock and does not send `show`: it only saves a PNG (G-74).
    if opts.screenshot.is_none() && !socket::lock_instance() {
        let _ = socket::show_first();
        return;
    }
    if let Some(started) = opts.started {
        let _ = START.set(started);
    }
    let application = gpui_platform::application().with_assets(theme::Assets);
    mark("application");
    // A click on the Dock icon shows the window again (G-15).
    application.on_reopen(menubar::show);
    application.run(move |cx: &mut App| {
        gpui_component::init(cx);
        mark("gpui_component::init");
        theme::init(cx);
        mark("theme::init");
        cx.bind_keys(app::bindings());
        // The config loads one time. `KartaroApp::new` shows an error of the config.
        let loaded = config::load(&db::home_dir());
        let default = Config::default();
        app::set_terminal_prefs(&loaded.as_ref().unwrap_or(&default).gui, cx);
        let bounds = remembered_bounds(&loaded.as_ref().unwrap_or(&default).gui, cx)
            .unwrap_or_else(|| Bounds::centered(None, size(px(1400.), px(860.)), cx));
        let screenshot = opts.screenshot.is_some();
        let opened = cx.open_window(board_options(bounds), move |window, cx| {
            let view =
                cx.new(|cx| app::KartaroApp::new(svc, loaded.map_err(|e| e.to_string()), opts, None, window, cx));
            app::windows::register_main(&view, window.window_handle(), cx);
            // The task bar and the window switcher show the title.
            window.set_window_title("Kartaro");
            // Save the window bounds and the last view at quit (G-39).
            cx.on_app_quit(move |cx| {
                // The main window of this moment: it is not always the first one (G-158).
                let Some(main) = app::windows::main_board(cx) else { return std::future::ready(()) };
                if !screenshot {
                    // `window.bounds()` is not the inverse of the open on Windows: the window moved up each time.
                    let bounds = main.window.update(cx, |_, window, _| window.window_bounds().get_bounds()).ok();
                    let _ = main.app.update(cx, |app, _| app.save_window_state(bounds));
                }
                // Stop the processes of the terminals (G-87).
                let threads = main.app.update(cx, |app, cx| app.shutdown_terminals(cx)).unwrap_or_default();
                terminal::shutdown_all(threads);
                std::future::ready(())
            })
            .detach();
            // The close button hides the board window. The app stays active and the item in
            // the menu bar stays, so the user opens the window again (G-15). On Linux it quits (G-95).
            window.on_window_should_close(cx, app::windows::should_close);
            cx.new(|cx| Root::new(view, window, cx))
        });
        // Without the board window there is nothing to show, and the process must not stay.
        cx.spawn(async move |_| {
            if let Err(e) = opened.await {
                kartaro_core::journal::error("window.open", "", format!("{e:#}"));
                eprintln!("kartaro: cannot open the window: {e:#}");
                std::process::exit(1);
            }
        })
        .detach();
        mark("open_window");
        // The app quits when the main window closes. The small window (G-17) and an extra window (G-158) close alone.
        cx.on_window_closed(|cx, id: WindowId| {
            if cx.has_global::<menubar::MenuBar>() {
                let bar = cx.global_mut::<menubar::MenuBar>();
                if bar.popup.is_some_and(|p| p.window_id() == id) {
                    bar.popup = None;
                }
            }
            if app::windows::is_main(id, cx) {
                return cx.quit();
            }
            app::windows::window_closed(id, cx);
        })
        .detach();
        cx.activate(true);
    });
}

/// The options of a board window.
fn board_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(900.), px(560.))),
        app_id: Some("kartaro".into()),
        ..TitleBar::window_options()
    }
}

/// The window bounds of the last run, when all four values exist and the bounds cross a
/// display. `None` gives the default bounds.
fn remembered_bounds(gui: &GuiConfig, cx: &App) -> Option<Bounds<Pixels>> {
    let bounds =
        Bounds::new(point(px(gui.window_x?), px(gui.window_y?)), size(px(gui.window_width?), px(gui.window_height?)));
    if f32::from(bounds.size.width) < 200. || f32::from(bounds.size.height) < 200. {
        return None;
    }
    on_display(bounds, cx)
}

/// `bounds` when they cross a display.
fn on_display(bounds: Bounds<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
    cx.displays().iter().any(|display| display.bounds().intersects(&bounds)).then_some(bounds)
}
