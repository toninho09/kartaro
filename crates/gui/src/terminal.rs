//! The terminals in the Kartaro window (G-87). `alacritty_terminal` runs the PTY and keeps the
//! grid. This module draws the grid and sends the keys, the text and the mouse to the PTY.

use std::cell::Cell;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty::{self, Pty, Shell};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use gpui::prelude::*;
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Font,
    FontStyle, FontWeight, Hsla, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    ScrollEvent, SharedString, Task, TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, point, px, size,
};
use gpui_component::ActiveTheme;

/// The line height, as a factor of the font size.
const LINE_FACTOR: f32 = 1.35;
/// The space between the grid and the edge of the view.
const PAD: f32 = 8.;

/// Sends the events of the terminal to the GUI thread.
#[derive(Clone)]
struct Listener(async_channel::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.try_send(event);
    }
}

/// The grid size in cells.
#[derive(Clone, Copy, PartialEq, Eq)]
struct GridSize {
    cols: u16,
    lines: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines as usize
    }

    fn screen_lines(&self) -> usize {
        self.lines as usize
    }

    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// The geometry of the last paint: the grid origin and the cell size.
#[derive(Clone, Copy, Default)]
struct Layout {
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    font_size: Pixels,
}

/// The thread of the PTY. Its end drops the PTY, which sends SIGHUP to the process, or closes its console on Windows.
type LoopThread = JoinHandle<(EventLoop<Pty, Listener>, State)>;

/// The settings of the terminals (G-94): the font size and the time without output after which
/// a terminal is idle (G-88). The app sets this global at start and after each change.
#[derive(Clone, Copy)]
pub struct TerminalPrefs {
    pub font_size: f32,
    pub idle: Duration,
}

impl gpui::Global for TerminalPrefs {}

impl TerminalPrefs {
    /// The current settings, or the defaults when the app did not set them.
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or(Self { font_size: 13., idle: Duration::from_secs(5) })
    }
}

/// The events of a terminal for the app.
pub enum TerminalEvent {
    /// The state changed: working or idle, new output, bell, program title or end. The app
    /// updates the sidebar and the badge (G-88).
    Changed,
}

/// One terminal: a PTY, its process and its grid.
pub struct TerminalSession {
    pub id: u64,
    pub title: SharedString,
    /// The exit code. `None` while the process runs.
    pub exit_code: Option<i32>,
    /// The task of a "Run agent" in Kartaro (G-87). `None` for a free shell.
    pub reference: Option<String>,
    /// The project key of a "Run agent" in Kartaro, for a task or a project (G-91). `None` for
    /// a free shell.
    pub project: Option<String>,
    /// The plan that the agent makes in this terminal (P-35).
    pub plan: Option<i64>,
    /// The saved conversation of "Run agent" that runs here (P-45).
    pub conversation: Option<i64>,
    /// The run of the workflow in this terminal.
    pub run: Option<i64>,
    /// The title that the program sets (OSC 0 or 2).
    pub program_title: Option<String>,
    /// The program rang the bell. Input of the user or a click on the item clears it (G-88).
    pub bell: bool,
    /// The main area shows this terminal. Output of a visible terminal is not unseen.
    visible: bool,
    /// The time of the last output, and of the last output that the user saw.
    last_output: Option<Instant>,
    seen_output: Option<Instant>,
    /// Sends `Changed` when the terminal becomes idle.
    idle_timer: Option<Task<()>>,
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    thread: Option<LoopThread>,
    focus: FocusHandle,
    size: Rc<Cell<GridSize>>,
    layout: Rc<Cell<Layout>>,
    /// The part of a wheel move that is less than one line.
    scroll_rest: f32,
    /// The text of an IME composition, for example a dead key.
    marked: Option<String>,
    _events: Task<()>,
}

impl EventEmitter<TerminalEvent> for TerminalSession {}

/// The grid size before the first paint.
const START_SIZE: GridSize = GridSize { cols: 80, lines: 24 };

/// A started PTY and its thread, before the GUI makes the view.
pub struct Started {
    id: u64,
    title: String,
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    thread: LoopThread,
    events: async_channel::Receiver<Event>,
}

/// Starts `program` (or the login shell of the user when `None`) in `cwd`.
pub fn start(id: u64, title: String, cwd: &Path, program: Option<(String, Vec<String>)>) -> std::io::Result<Started> {
    let options = tty::Options {
        shell: program.map(|(p, args)| Shell::new(crate::platform::pty_program(p), args)),
        working_directory: Some(cwd.to_path_buf()),
        env: [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..crate::platform::pty_base()
    };
    let pty = tty::new(&options, window_size(START_SIZE, Layout::default()), id)?;
    let (tx, events) = async_channel::unbounded();
    let listener = Listener(tx);
    let term = Arc::new(FairMutex::new(Term::new(TermConfig::default(), &START_SIZE, listener.clone())));
    let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
    let sender = event_loop.channel();
    let thread = event_loop.spawn();
    Ok(Started { id, title, term, sender, thread, events })
}

impl TerminalSession {
    /// Makes the view of a started PTY.
    pub fn new(started: Started, cx: &mut Context<Self>) -> Self {
        let Started { id, title, term, sender, thread, events } = started;
        let events = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.on_event(event, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            id,
            title: title.into(),
            exit_code: None,
            reference: None,
            project: None,
            plan: None,
            conversation: None,
            run: None,
            program_title: None,
            bell: false,
            visible: false,
            last_output: None,
            seen_output: None,
            idle_timer: None,
            term,
            sender,
            thread: Some(thread),
            focus: cx.focus_handle(),
            size: Rc::new(Cell::new(START_SIZE)),
            layout: Rc::new(Cell::new(Layout::default())),
            scroll_rest: 0.,
            marked: None,
            _events: events,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn running(&self) -> bool {
        self.exit_code.is_none()
    }

    /// `true` when the program wrote output in the last idle time of `TerminalPrefs` (G-88).
    pub fn working(&self, cx: &App) -> bool {
        let idle = TerminalPrefs::get(cx).idle;
        self.running() && self.last_output.is_some_and(|t| t.elapsed() < idle)
    }

    /// `true` when the terminal has output that the user did not see.
    pub fn unseen(&self) -> bool {
        self.last_output > self.seen_output
    }

    /// The app calls this when the main area shows the terminal or stops to show it. Showing
    /// the terminal marks its output as seen and clears the bell.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible && (self.unseen() || self.bell) {
            self.seen_output = self.last_output;
            self.bell = false;
            cx.emit(TerminalEvent::Changed);
        }
    }

    /// Stops the PTY thread. The end of the thread sends SIGHUP to the process. The returned
    /// thread waits for that end, so a process that does not stop does not block the GUI.
    pub fn shutdown(&mut self) -> Option<JoinHandle<()>> {
        let _ = self.sender.send(Msg::Shutdown);
        let thread = self.thread.take()?;
        Some(std::thread::spawn(move || {
            let _ = thread.join();
        }))
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Wakeup => self.output(cx),
            Event::MouseCursorDirty | Event::CursorBlinkingChange => cx.notify(),
            Event::Bell if !self.bell => {
                self.bell = true;
                cx.emit(TerminalEvent::Changed);
            }
            Event::Title(title) => self.set_program_title(Some(title), cx),
            Event::ResetTitle => self.set_program_title(None, cx),
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::ClipboardStore(_, text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Event::ChildExit(status) => self.exited(status.code().unwrap_or(-1), cx),
            Event::Exit => self.exited(-1, cx),
            _ => {}
        }
    }

    /// New output. The app hears only of a change of state: idle to working, or the first
    /// unseen output. A timer tells the app when the terminal becomes idle.
    fn output(&mut self, cx: &mut Context<Self>) {
        let (was_working, was_unseen) = (self.working(cx), self.unseen());
        self.last_output = Some(Instant::now());
        if self.visible {
            self.seen_output = self.last_output;
        }
        if !was_working {
            self.idle_timer = Some(cx.spawn(async move |this, cx| {
                loop {
                    let Ok((Some(last), idle)) =
                        this.read_with(cx, |s, cx| (s.last_output, TerminalPrefs::get(cx).idle))
                    else {
                        return;
                    };
                    let wait = idle.saturating_sub(last.elapsed());
                    if wait.is_zero() {
                        let _ = this.update(cx, |_, cx| cx.emit(TerminalEvent::Changed));
                        return;
                    }
                    cx.background_executor().timer(wait).await;
                }
            }));
        }
        if !was_working || was_unseen != self.unseen() {
            cx.emit(TerminalEvent::Changed);
        }
        cx.notify();
    }

    fn set_program_title(&mut self, title: Option<String>, cx: &mut Context<Self>) {
        if self.program_title != title {
            self.program_title = title;
            cx.emit(TerminalEvent::Changed);
        }
    }

    fn exited(&mut self, code: i32, cx: &mut Context<Self>) {
        if self.exit_code.is_none() {
            self.exit_code = Some(code);
            self.idle_timer = None;
            // Drop the PTY now. Its drop sends SIGHUP to the process ID, and the system can give
            // this ID to a different process later. The text of the terminal stays.
            drop(self.shutdown());
            cx.emit(TerminalEvent::Changed);
            cx.notify();
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    /// Sends input of the user. The view goes back to the bottom and the selection clears.
    fn input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.exit_code.is_some() {
            return;
        }
        if self.bell {
            self.bell = false;
            cx.emit(TerminalEvent::Changed);
        }
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        // Linux uses ctrl-shift-c and ctrl-shift-v, because ctrl-c is a key of the shell (G-95).
        if crate::platform::CTRL_SHIFT_CLIPBOARD && ks.modifiers.control && ks.modifiers.shift {
            match ks.key.to_ascii_lowercase().as_str() {
                "v" => {
                    self.paste(cx);
                    return cx.stop_propagation();
                }
                "c" => {
                    self.copy(cx);
                    return cx.stop_propagation();
                }
                _ => {}
            }
        }
        if ks.modifiers.platform {
            match ks.key.as_str() {
                "v" => self.paste(cx),
                "c" => self.copy(cx),
                // The other cmd keys are shortcuts of the app.
                _ => return,
            }
            return cx.stop_propagation();
        }
        let app_cursor = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        if let Some(bytes) = key_bytes(ks, app_cursor) {
            self.input(bytes, cx);
            cx.stop_propagation();
        }
        // Plain text goes to the input handler (`replace_text_in_range`), so the IME and the
        // dead keys work.
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else { return };
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.input(paste_bytes(&text, bracketed), cx);
    }

    /// Writes one line to the program as a paste, then Enter. Enter comes a moment later: a program
    /// can read an Enter in the same block as a part of the paste.
    pub fn send_line(&mut self, text: &str, cx: &mut Context<Self>) {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.input(paste_bytes(&line, bracketed), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update(cx, |this, cx| this.input(b"\r".to_vec(), cx));
        })
        .detach();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.term.lock().selection_to_string() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// The last line with text on the screen, for the "Agents" view (G-110).
    pub fn last_line(&self) -> Option<String> {
        let term = self.term.lock();
        let grid = term.grid();
        let (lines, cols) = (term.screen_lines() as i32, term.columns());
        (0..lines).rev().find_map(|line| {
            let row = &grid[Line(line)];
            let text: String = (0..cols).map(|c| row[Column(c)].c).collect();
            // A line of only frame characters says nothing.
            text.chars().any(char::is_alphanumeric).then(|| text.trim().to_string())
        })
    }

    /// The grid point and the cell side under a window position.
    fn grid_point(&self, position: gpui::Point<Pixels>) -> (GridPoint, Side) {
        let layout = self.layout.get();
        let size = self.size.get();
        let x = f32::from(position.x - layout.origin.x).max(0.);
        let y = f32::from(position.y - layout.origin.y).max(0.);
        let cell_w = f32::from(layout.cell.width).max(1.);
        let cell_h = f32::from(layout.cell.height).max(1.);
        let col = ((x / cell_w) as usize).min(size.cols.saturating_sub(1) as usize);
        let row = ((y / cell_h) as i32).min(size.lines as i32 - 1);
        let side = if x % cell_w < cell_w / 2. { Side::Left } else { Side::Right };
        let offset = self.term.lock().grid().display_offset() as i32;
        (GridPoint::new(Line(row - offset), Column(col)), side)
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let (point, side) = self.grid_point(event.position);
        let ty = match event.click_count {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        // A single click with no move gives an empty selection. The mouse up removes it.
        self.term.lock().selection = Some(Selection::new(ty, point, side));
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (point, side) = self.grid_point(event.position);
        if let Some(selection) = self.term.lock().selection.as_mut() {
            selection.update(point, side);
        }
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        // A click with no move gives an empty selection. Remove it.
        let mut term = self.term.lock();
        if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
            term.selection = None;
        }
        drop(term);
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_h = self.layout.get().cell.height;
        if f32::from(line_h) <= 0. {
            return;
        }
        self.scroll_rest += f32::from(event.delta.pixel_delta(line_h).y) / f32::from(line_h);
        let lines = self.scroll_rest.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_rest -= lines as f32;
        let (mode, offset) = {
            let term = self.term.lock();
            (*term.mode(), term.grid().display_offset() as i32)
        };
        let (point, _) = self.grid_point(event.position);
        match wheel_bytes(mode, lines, point.column.0, (point.line.0 + offset).max(0) as usize) {
            Some(bytes) => self.write(bytes),
            None => self.term.lock().scroll_display(Scroll::Delta(lines)),
        }
        cx.notify();
    }
}

impl EntityInputHandler for TerminalSession {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| 0..m.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.input(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_string());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // The IME window shows at the cursor.
        let layout = self.layout.get();
        let cursor = self.term.lock().grid().cursor.point;
        let origin = point(
            layout.origin.x + layout.cell.width * cursor.column.0 as f32,
            layout.origin.y + layout.cell.height * cursor.line.0 as f32,
        );
        Some(Bounds::new(origin, layout.cell))
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalSession {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let palette = Palette::new(cx);
        let font = Font { family: theme.mono_font_family.clone(), ..Font::default() };
        let background = theme.background;
        let focused = self.focus.is_focused(window);
        let (term, grid_size, layout, focus) =
            (self.term.clone(), self.size.clone(), self.layout.clone(), self.focus.clone());
        let sender = self.sender.clone();
        let entity = cx.entity();
        let marked = self.marked.clone();
        let paint_font = font.clone();
        let grid = canvas(
            move |bounds, window, cx| {
                // Fit the grid to the view and resize the PTY when the size changes.
                let font_size = px(TerminalPrefs::get(cx).font_size);
                let text = window.text_system();
                let font_id = text.resolve_font(&font);
                let cell_w = text.advance(font_id, font_size, 'm').map(|s| s.width).unwrap_or(px(8.));
                let cell = size(cell_w, (font_size * LINE_FACTOR).round());
                let inner = bounds.size.width - px(PAD * 2.);
                let cols = (f32::from(inner) / f32::from(cell.width)).floor().max(2.) as u16;
                let lines =
                    (f32::from(bounds.size.height - px(PAD * 2.)) / f32::from(cell.height)).floor().max(1.) as u16;
                let new_size = GridSize { cols, lines };
                let new_layout = Layout { origin: bounds.origin + point(px(PAD), px(PAD)), cell, font_size };
                layout.set(new_layout);
                if grid_size.get() != new_size {
                    grid_size.set(new_size);
                    term.lock().resize(new_size);
                    let _ = sender.send(Msg::Resize(window_size(new_size, new_layout)));
                }
                (term, new_layout)
            },
            move |bounds, (term, layout), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                paint_grid(&term.lock(), layout, &palette, &paint_font, focused, marked.as_deref(), window, cx);
            },
        )
        .size_full();
        div()
            .id(("terminal", self.id))
            .key_context("Terminal")
            .track_focus(&self.focus)
            .size_full()
            .bg(background)
            .cursor_text()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(grid)
    }
}

fn window_size(size: GridSize, layout: Layout) -> WindowSize {
    WindowSize {
        num_lines: size.lines,
        num_cols: size.cols,
        cell_width: f32::from(layout.cell.width) as u16,
        cell_height: f32::from(layout.cell.height) as u16,
    }
}

/// The colors of the terminal for the current theme.
struct Palette {
    ansi: [Hsla; 16],
    foreground: Hsla,
    background: Hsla,
    selection: Hsla,
    cursor: Hsla,
}

impl Palette {
    fn new(cx: &App) -> Self {
        let t = cx.theme();
        let (black, white, bright_black, bright_white) = if t.is_dark() {
            (rgb(0x3a3d45), rgb(0xd0d1d6), rgb(0x6b6f76), rgb(0xffffff))
        } else {
            (rgb(0x1f2023), rgb(0xc8c8d0), rgb(0x6b6f76), rgb(0xf4f4f6))
        };
        let base = [black, t.red, t.green, t.yellow, t.blue, t.magenta, t.cyan, white];
        let mut ansi = [black; 16];
        ansi[..8].copy_from_slice(&base);
        ansi[8..].copy_from_slice(&base);
        ansi[8] = bright_black;
        ansi[15] = bright_white;
        Self { ansi, foreground: t.foreground, background: t.background, selection: t.selection, cursor: t.caret }
    }

    fn color(&self, color: Color, colors: &Colors) -> Hsla {
        match color {
            Color::Spec(c) => rgb_of(c),
            Color::Indexed(i) => colors[i as usize].map(rgb_of).unwrap_or_else(|| self.indexed(i)),
            Color::Named(n) => {
                if let Some(c) = colors[n as usize] {
                    return rgb_of(c);
                }
                match n {
                    NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => self.foreground,
                    NamedColor::Background => self.background,
                    NamedColor::DimForeground => self.foreground.opacity(0.7),
                    n if (n as usize) < 16 => self.ansi[n as usize],
                    // The dim colors follow `DimBlack` in the same order as the base colors.
                    n => self.ansi[(n as usize - NamedColor::DimBlack as usize) % 8].opacity(0.7),
                }
            }
        }
    }

    /// The 256-color palette: 16 theme colors, a 6×6×6 cube and 24 grays.
    fn indexed(&self, i: u8) -> Hsla {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v as u32 * 40 };
                rgb(level(i / 36) << 16 | level((i / 6) % 6) << 8 | level(i % 6))
            }
            _ => {
                let v = 8 + (i as u32 - 232) * 10;
                rgb(v << 16 | v << 8 | v)
            }
        }
    }
}

fn rgb(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

fn rgb_of(c: Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32)
}

/// Draws the visible grid: the cell backgrounds, the selection, the text and the cursor.
#[allow(clippy::too_many_arguments)]
fn paint_grid(
    term: &Term<Listener>,
    layout: Layout,
    palette: &Palette,
    font: &Font,
    focused: bool,
    marked: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let lines = term.screen_lines();
    let cols = term.columns();
    let cell = layout.cell;
    let mut rows: Vec<(String, Vec<TextRun>)> = vec![(String::new(), Vec::new()); lines];
    for indexed in content.display_iter {
        let row = (indexed.point.line.0 + offset) as usize;
        let col = indexed.point.column.0;
        let Some((text, runs)) = rows.get_mut(row) else { continue };
        let flags = indexed.cell.flags;
        let mut fg = palette.color(indexed.cell.fg, content.colors);
        let mut bg = palette.color(indexed.cell.bg, content.colors);
        let mut has_bg = indexed.cell.bg != Color::Named(NamedColor::Background);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
            has_bg = true;
        }
        if flags.contains(Flags::DIM) {
            fg = fg.opacity(0.7);
        }
        if flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        let selected = content.selection.is_some_and(|s| s.contains(indexed.point));
        if selected {
            bg = palette.selection;
            has_bg = true;
        }
        if has_bg {
            let origin = layout.origin + point(cell.width * col as f32, cell.height * row as f32);
            window.paint_quad(fill(Bounds::new(origin, cell), bg));
        }
        // A wide char uses two cells. The spacer cell gets a space, so the next chars stay
        // in their columns.
        let c = if flags.contains(Flags::WIDE_CHAR_SPACER) || indexed.cell.c == '\0' { ' ' } else { indexed.cell.c };
        let start = text.len();
        text.push(c);
        let font = Font {
            weight: if flags.contains(Flags::BOLD) { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if flags.contains(Flags::ITALIC) { FontStyle::Italic } else { FontStyle::Normal },
            ..font.clone()
        };
        let underline = flags.intersects(Flags::ALL_UNDERLINES).then(|| gpui::UnderlineStyle {
            thickness: px(1.),
            color: Some(fg),
            wavy: flags.contains(Flags::UNDERCURL),
        });
        let strikethrough =
            flags.contains(Flags::STRIKEOUT).then(|| gpui::StrikethroughStyle { thickness: px(1.), color: Some(fg) });
        match runs.last_mut() {
            Some(last)
                if last.color == fg
                    && last.font == font
                    && last.underline == underline
                    && last.strikethrough == strikethrough =>
            {
                last.len += c.len_utf8()
            }
            _ => runs.push(TextRun {
                len: text.len() - start,
                font,
                color: fg,
                background_color: None,
                underline,
                strikethrough,
            }),
        }
    }
    let font_size = layout.font_size;
    for (row, (text, runs)) in rows.into_iter().enumerate() {
        let trimmed = text.trim_end_matches(' ').len();
        if trimmed == 0 {
            continue;
        }
        let runs = trim_runs(runs, trimmed);
        let line =
            window.text_system().shape_line(text[..trimmed].to_string().into(), font_size, &runs, Some(cell.width));
        let origin = layout.origin + point(px(0.), cell.height * row as f32);
        let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
    }
    // The cursor: a block when the view has the focus, else an outline.
    let cursor = content.cursor;
    let row = cursor.point.line.0 + offset;
    if cursor.shape != CursorShape::Hidden && row >= 0 && (row as usize) < lines && cursor.point.column.0 < cols {
        let origin = layout.origin + point(cell.width * cursor.point.column.0 as f32, cell.height * row as f32);
        let bounds = Bounds::new(origin, cell);
        if let Some(text) = marked {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: palette.foreground,
                background_color: None,
                underline: Some(gpui::UnderlineStyle { thickness: px(1.), color: Some(palette.cursor), wavy: false }),
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text.to_string().into(), font_size, &[run], Some(cell.width));
            window.paint_quad(fill(bounds, palette.background));
            let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
        } else if focused && cursor.shape == CursorShape::Block {
            window.paint_quad(fill(bounds, palette.cursor.opacity(0.6)));
        } else if focused && cursor.shape == CursorShape::Beam {
            window.paint_quad(fill(Bounds::new(origin, size(px(2.), cell.height)), palette.cursor));
        } else if focused && cursor.shape == CursorShape::Underline {
            let y = origin + point(px(0.), cell.height - px(2.));
            window.paint_quad(fill(Bounds::new(y, size(cell.width, px(2.))), palette.cursor));
        } else {
            window.paint_quad(gpui::outline(bounds, palette.cursor, gpui::BorderStyle::Solid));
        }
    }
}

/// Cuts the runs at `len` bytes.
fn trim_runs(runs: Vec<TextRun>, len: usize) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut used = 0;
    for mut run in runs {
        if used >= len {
            break;
        }
        run.len = run.len.min(len - used);
        used += run.len;
        out.push(run);
    }
    out
}

/// The bytes of a paste. With bracketed paste mode the program gets the text between markers.
fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        // The text must not end the paste early. One removal can join the parts of a new marker,
        // so no ESC stays in the text.
        let clean = text.replace('\x1b', "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// The bytes that a wheel move sends to the program, or `None` when the view scrolls its history.
/// `lines` is positive for a move up. `col` and `row` are the cell under the mouse, from 0.
fn wheel_bytes(mode: TermMode, lines: i32, col: usize, row: usize) -> Option<Vec<u8>> {
    let up = lines > 0;
    let one = if mode.intersects(TermMode::MOUSE_MODE) {
        // The program asks for the mouse (Claude Code in full screen, tmux, htop): button 64 or 65.
        let button = if up { 64 } else { 65 };
        if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{button};{};{}M", col + 1, row + 1).into_bytes()
        } else {
            // The old format has one byte for each value, thus at most 223.
            let byte = |n: usize| (n.min(222) + 33) as u8;
            vec![0x1b, b'[', b'M', button + 32, byte(col), byte(row)]
        }
    } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        // A full screen program with no mouse (less, vim) gets arrow keys.
        let start = if mode.contains(TermMode::APP_CURSOR) { b'O' } else { b'[' };
        vec![0x1b, start, if up { b'A' } else { b'B' }]
    } else {
        return None;
    };
    Some(one.repeat(lines.unsigned_abs() as usize))
}

/// The bytes that a key sends, or `None` for plain text (the input handler sends it) and for
/// keys that the terminal does not use.
pub(crate) fn key_bytes(ks: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    // The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
    let param = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let csi = |end: char| -> Vec<u8> {
        if param > 1 {
            format!("\x1b[1;{param}{end}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{end}").into_bytes()
        } else {
            format!("\x1b[{end}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if param > 1 { format!("\x1b[{n};{param}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let esc = |bytes: &[u8]| -> Vec<u8> { if m.alt { [b"\x1b", bytes].concat() } else { bytes.to_vec() } };
    let bytes = match ks.key.as_str() {
        "enter" => esc(b"\r"),
        "backspace" if m.control => esc(b"\x08"),
        "backspace" => esc(b"\x7f"),
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => esc(b"\t"),
        "escape" => esc(b"\x1b"),
        "space" if m.control => b"\x00".to_vec(),
        "space" if m.alt => b"\x1b ".to_vec(),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => b"\x1bOP".to_vec(),
        "f2" => b"\x1bOQ".to_vec(),
        "f3" => b"\x1bOR".to_vec(),
        "f4" => b"\x1bOS".to_vec(),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        key if m.control && key.chars().count() == 1 => {
            let c = key.chars().next()?.to_ascii_lowercase();
            let code = match c {
                'a'..='z' => c as u8 - b'a' + 1,
                '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' => 0x1f,
                _ => return None,
            };
            esc(&[code])
        }
        // Option is Meta: ESC and the key, not the special char of macOS (option-b gives "∫").
        key if m.alt && key.chars().count() == 1 => {
            let key = if m.shift { key.to_uppercase() } else { key.to_string() };
            esc(key.as_bytes())
        }
        _ => return None,
    };
    Some(bytes)
}

/// Stops all terminals at quit and waits for their ends, for at most one second.
pub fn shutdown_all(sessions: Vec<JoinHandle<()>>) {
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end && !sessions.iter().all(|t| t.is_finished()) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: &'static str, app_cursor: bool) -> Option<Vec<u8>> {
        key_bytes(&Keystroke::parse(key).unwrap(), app_cursor)
    }

    #[test]
    fn named_keys() {
        assert_eq!(bytes("enter", false).unwrap(), b"\r");
        assert_eq!(bytes("backspace", false).unwrap(), b"\x7f");
        assert_eq!(bytes("escape", false).unwrap(), b"\x1b");
        assert_eq!(bytes("shift-tab", false).unwrap(), b"\x1b[Z");
        assert_eq!(bytes("pageup", false).unwrap(), b"\x1b[5~");
        assert_eq!(bytes("f5", false).unwrap(), b"\x1b[15~");
    }

    #[test]
    fn arrows_follow_the_cursor_mode_and_the_modifiers() {
        assert_eq!(bytes("up", false).unwrap(), b"\x1b[A");
        assert_eq!(bytes("up", true).unwrap(), b"\x1bOA");
        assert_eq!(bytes("shift-right", false).unwrap(), b"\x1b[1;2C");
        assert_eq!(bytes("ctrl-left", true).unwrap(), b"\x1b[1;5D");
    }

    #[test]
    fn control_and_meta_keys() {
        assert_eq!(bytes("ctrl-c", false).unwrap(), [3]);
        assert_eq!(bytes("ctrl-d", false).unwrap(), [4]);
        assert_eq!(bytes("ctrl-[", false).unwrap(), [0x1b]);
        assert_eq!(bytes("alt-b", false).unwrap(), b"\x1bb");
        assert_eq!(bytes("alt-enter", false).unwrap(), b"\x1b\r");
    }

    #[test]
    fn plain_text_goes_to_the_input_handler() {
        assert_eq!(bytes("a", false), None);
        assert_eq!(bytes("shift-a", false), None);
        assert_eq!(bytes("cmd-v", false), None);
    }

    #[test]
    fn the_wheel_goes_to_the_program_that_asks_for_it() {
        let alt = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        let mouse = alt | TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(wheel_bytes(TermMode::ALTERNATE_SCROLL, 2, 0, 0), None);
        assert_eq!(wheel_bytes(alt, 2, 0, 0).unwrap(), b"\x1b[A\x1b[A");
        assert_eq!(wheel_bytes(alt | TermMode::APP_CURSOR, -1, 0, 0).unwrap(), b"\x1bOB");
        assert_eq!(wheel_bytes(mouse | TermMode::SGR_MOUSE, 1, 4, 9).unwrap(), b"\x1b[<64;5;10M");
        assert_eq!(wheel_bytes(mouse | TermMode::SGR_MOUSE, -2, 0, 0).unwrap(), b"\x1b[<65;1;1M\x1b[<65;1;1M");
        assert_eq!(wheel_bytes(mouse, 1, 0, 500).unwrap(), [0x1b, b'[', b'M', 96, 33, 255]);
    }

    #[test]
    fn paste_modes() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb");
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~x[201~y\x1b[201~");
        assert_eq!(paste_bytes("\x1b[201\x1b[201~~\r", true), b"\x1b[200~[201[201~~\r\x1b[201~");
    }

    #[test]
    fn cube_and_gray_colors() {
        let p =
            Palette { ansi: [rgb(0); 16], foreground: rgb(0), background: rgb(0), selection: rgb(0), cursor: rgb(0) };
        assert_eq!(p.indexed(16), rgb(0x000000));
        assert_eq!(p.indexed(231), rgb(0xffffff));
        assert_eq!(p.indexed(196), rgb(0xff0000));
        assert_eq!(p.indexed(232), rgb(0x080808));
    }
}
