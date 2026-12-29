//! The code panel of the task dialog: the diff of a code round and its line notes (G-80).
//!
//! The panel shows the round that an agent sent (M-21). The `Diff` view of gpui-component parses
//! the patch, shows the unified or the split mode and colors the syntax. The patch loads when the
//! round or the commit changes, never in render (G-67).
//! Doc: docs/gui/task-dialog/activity.md

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, ElementId, Entity, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::diff::{
    Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffParseOptions, DiffSide, DiffState,
};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{
    Actor, CodePatches, CodeRound, HUMAN, LineNote, LineRef, MAX_NOTE_LINES, RoundCheck, Severity, Side, TaskDetail,
    TaskUpdate, age, now,
};

use super::board::pill;
use super::detail::segment;
use super::{KartaroApp, avatar, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The width of the file list.
const FILES_W: f32 = 220.;
/// The space between the wide task dialog and the window edges.
pub(super) const DIALOG_MARGIN: f32 = 24.;
/// The widest task dialog with the code panel.
const MAX_DIALOG_W: f32 = 1500.;

/// The part of a round that the panel shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    All,
    /// The changes since the last round (P-58).
    Since,
    Commit(usize),
}

/// The state of the code panel of the open task.
pub(super) struct CodeView {
    task_id: i64,
    /// The newest round when the panel loaded. A new round shows when it changes.
    newest: i64,
    /// The round that shows.
    round_id: i64,
    part: Part,
    /// The files of the patch that shows.
    paths: HashSet<String>,
    patches: CodePatches,
    state: Entity<DiffState>,
    /// The parse error of the patch, if any.
    error: Option<String>,
    /// The line that gets a new note. The note text is in `KartaroApp::code_note`.
    adding: Option<LineRef>,
    /// The index in `CodeRound::files` of the image that shows large, when any (G-83).
    image: Option<usize>,
}

/// What one annotation of the diff shows.
#[derive(Clone)]
enum Note {
    /// `lines` is the range of a note on many lines, for example `10-14`.
    Saved {
        author: String,
        author_kind: String,
        body: String,
        created_at: i64,
        lines: Option<String>,
        /// Who resolved the note.
        resolved: Option<String>,
        /// The severity of a point of a review (P-c139). `None` for a note of a human and for an old note.
        severity: Option<Severity>,
    },
    Editor,
}

impl KartaroApp {
    /// Loads the code panel for the task in `self.detail`. It keeps the panel when the task and
    /// its newest round do not change, so the note in edit, the mode and the scroll stay.
    pub(super) fn sync_code(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.detail.clone() else {
            self.code = None;
            return;
        };
        let Some(newest) = d.rounds.last().map(|r| r.id) else {
            self.code = None;
            return;
        };
        let has_note = self.has_note_text(cx);
        if let Some(code) = &mut self.code
            && code.task_id == d.task.id
        {
            if code.newest != newest {
                code.newest = newest;
                // A note in edit belongs to the round that shows. The round stays, so the text stays.
                if !has_note {
                    self.show_code(newest, Part::All, cx);
                }
            }
            return;
        }
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx));
        self.code = Some(CodeView {
            task_id: d.task.id,
            newest,
            round_id: 0,
            part: Part::All,
            paths: HashSet::new(),
            patches: CodePatches::default(),
            state,
            error: None,
            adding: None,
            image: None,
        });
        self.show_code(newest, Part::All, cx);
    }

    /// Shows a part of the round `round_id`, unless a line note has a text that is not saved.
    fn show_code(&mut self, round_id: i64, part: Part, cx: &mut Context<Self>) {
        if self.has_note_text(cx) {
            return self.error("Add or cancel the line note first", cx);
        }
        let Some(code) = &self.code else { return };
        if code.round_id != round_id {
            match self.svc.code_patches(round_id) {
                Ok(p) => {
                    if let Some(code) = &mut self.code {
                        code.patches = p;
                    }
                }
                Err(e) => return self.error(e.to_string(), cx),
            }
        }
        let Some(code) = &mut self.code else { return };
        code.round_id = round_id;
        code.part = part;
        code.adding = None;
        code.image = None;
        let text = match part {
            Part::Commit(i) => code.patches.commits.get(i).cloned().unwrap_or_default(),
            Part::Since => code.patches.since.clone().unwrap_or_default(),
            Part::All => code.patches.combined.clone().unwrap_or_else(|| code.patches.commits.concat()),
        };
        let (files, error) = match DiffFile::parse_with(&text, DiffParseOptions::new().truncated_hunks(true)) {
            Ok(files) => (files, None),
            Err(e) => (Vec::new(), Some(format!("cannot read the patch: {}", e.message()))),
        };
        code.error = error;
        code.paths = files.iter().map(|f| f.path().to_string()).collect();
        let viewed: Vec<&String> =
            code.paths.iter().filter(|p| self.viewed.contains(&(round_id, (*p).clone()))).collect();
        code.state.update(cx, |s, cx| {
            s.set_files(files, cx);
            for path in viewed {
                s.set_file_collapsed(path, true, cx);
            }
        });
        cx.notify();
    }

    /// The width of the dialog `seq`: wide when it is the task dialog and it shows the code panel.
    pub(super) fn dialog_width(&self, seq: u64, width: f32, window: &Window, cx: &App) -> f32 {
        if seq != self.code_seq || !self.panel_visible(cx) {
            return width;
        }
        (f32::from(window.viewport_size().width) / theme::zoom() - 2. * DIALOG_MARGIN).clamp(width, MAX_DIALOG_W)
    }

    /// `true` when the task dialog shows the right panel: the code or a terminal of the task (G-90).
    pub(super) fn panel_visible(&self, cx: &App) -> bool {
        !self.code_hidden && (self.code.is_some() || self.task_has_terminals(cx))
    }

    /// The "Code" button of the task dialog title. It shows or hides the right panel. A task with
    /// terminals and no code shows "Terminal" (G-90).
    pub(super) fn code_toggle(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.detail.as_ref()?;
        let round = self.code.as_ref().and_then(|code| d.rounds.iter().find(|r| r.id == code.round_id));
        let (icon, label) = match round {
            Some(round) => (gpui_kit_assets::IconName::Code, format!("+{} −{}", round.added, round.removed)),
            None if self.task_has_terminals(cx) => (gpui_kit_assets::IconName::SquareTerminal, "Terminal".to_string()),
            None => return None,
        };
        let button = Button::new("code-toggle")
            .icon(Icon::new(icon))
            .label(label)
            .xsmall()
            .tooltip(if self.code_hidden { "Show the panel" } else { "Hide the panel" })
            .when(self.code_hidden, |b| b.ghost())
            .when(!self.code_hidden, |b| b.outline())
            .on_click(cx.listener(|this, _, _, cx| {
                this.code_hidden = !this.code_hidden;
                this.sync_terminal_visible(cx);
                cx.notify();
            }));
        Some(button.into_any_element())
    }

    /// The code panel: the round menu, the commits, the mode, the file list and the diff.
    pub(super) fn render_code(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(code), Some(d)) = (&self.code, self.detail.clone()) else { return div().into_any_element() };
        let Some(round) = d.rounds.iter().find(|r| r.id == code.round_id).cloned() else {
            return div().into_any_element();
        };
        let state = code.state.clone();
        let split = state.read(cx).mode() == DiffMode::Split;
        let part = code.part;
        let error = code.error.clone();
        let header = self.code_header(&d, &round, part, split, cx);
        let files = (!self.code_files_hidden).then(|| self.file_list(&round, cx));
        let image = code
            .image
            .and_then(|i| round.files.get(i))
            .and_then(|f| f.image.as_ref().map(|file| (f.path.clone(), file.clone())));

        // The notes: the saved notes of the round and the note in edit.
        let all = part == Part::All;
        let mut notes: HashMap<ElementId, Note> = HashMap::new();
        let mut annotations = Vec::new();
        let mut add = |id: ElementId, at: &LineRef, note: Note| {
            let side = if at.side == Side::Old { DiffSide::Original } else { DiffSide::Modified };
            let pos = DiffLinePosition::new(at.path.clone(), side, at.line as usize);
            annotations.push(DiffAnnotation::line(id.clone(), pos));
            notes.insert(id, note);
        };
        if all {
            for c in &d.comment_list {
                if let Some(at) = c.note.as_ref().filter(|n| n.round_id == round.id) {
                    let note = Note::Saved {
                        author: c.author.clone(),
                        author_kind: c.author_kind.clone(),
                        body: c.body.clone(),
                        created_at: c.created_at,
                        lines: at.is_range().then(|| at.lines()),
                        resolved: c.resolved.as_ref().map(|(by, _)| by.clone()),
                        severity: c.severity,
                    };
                    add(ElementId::NamedInteger("note".into(), c.id as u64), at, note);
                }
            }
            if let Some(at) = &code.adding {
                add(ElementId::Name("note-editor".into()), at, Note::Editor);
            }
        }
        let notes = Rc::new(notes);
        let weak = cx.entity().downgrade();
        let note_input = self.code_note.clone();
        let render_note = move |a: &DiffAnnotation, _: &mut Window, cx: &mut App| -> AnyElement {
            match notes.get(a.id()) {
                Some(note @ Note::Saved { .. }) => note_card(a.id(), note, weak.clone(), cx),
                Some(Note::Editor) => note_editor(&note_input, weak.clone(), cx),
                None => div().into_any_element(),
            }
        };
        let weak = cx.entity().downgrade();
        let mut diff =
            Diff::new(&state).size_full().annotations(annotations).render_annotation(render_note).render_header_suffix(
                {
                    let weak = weak.clone();
                    let round_id = round.id;
                    move |file: &DiffFile, _, cx: &mut App| {
                        let path = file.path().to_string();
                        let viewed =
                            weak.upgrade().is_some_and(|app| app.read(cx).viewed.contains(&(round_id, path.clone())));
                        let weak = weak.clone();
                        Checkbox::new(SharedString::from(format!("viewed-{path}")))
                            .label("Viewed")
                            .checked(viewed)
                            .small()
                            .on_click(move |_, _, cx| {
                                let path = path.clone();
                                let _ = weak.update(cx, |this, cx| this.toggle_viewed(round_id, path, cx));
                            })
                    }
                },
            );
        if all {
            // The `+` of a line gives that line. The `+` at the end of a selection gives the
            // selected lines (G-82).
            diff = diff.on_add_annotation(move |range, window, cx| {
                let range = range.clone();
                let _ = weak.update(cx, |this, cx| this.start_note(range, window, cx));
            });
        }
        let body = match (error, image) {
            (Some(e), _) => div()
                .p_4()
                .text_sm()
                .text_color(crate::theme::text_color(cx.theme().danger, cx))
                .child(e)
                .into_any_element(),
            (None, Some((path, file))) => self.code_image_view(&path, &file, cx),
            (None, None) if part == Part::Since && code.paths.is_empty() => {
                let text = "No changes since the last round.";
                div().p_4().text_sm().text_color(cx.theme().muted_foreground).child(text).into_any_element()
            }
            (None, None) => diff.into_any_element(),
        };
        let _ = window;
        v_flex()
            .size_full()
            .min_w_0()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(files)
                    .child(div().flex_1().min_w_0().h_full().child(body)),
            )
            .into_any_element()
    }

    /// A click on a file of the list. An image file shows large in the place of the diff (G-83).
    /// A file of the diff scrolls the diff to it. A file that does not show does nothing.
    fn open_code_file(&mut self, i: usize, shown: bool, image: bool, path: &str, cx: &mut Context<Self>) {
        let Some(code) = &mut self.code else { return };
        if image {
            code.image = Some(i);
        } else if shown {
            code.image = None;
            code.state.update(cx, |s, cx| s.scroll_to_file(path, cx));
        }
        cx.notify();
    }

    /// Shows the image `path` of the round that shows large. Returns `false` when the round has no
    /// such image.
    pub(super) fn show_code_image(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let round = self.code.as_ref().map(|c| c.round_id);
        let file = self
            .detail
            .as_ref()
            .and_then(|d| d.rounds.iter().find(|r| Some(r.id) == round))
            .and_then(|r| r.files.iter().position(|f| f.path == path && f.image.is_some()));
        let Some(i) = file else { return false };
        self.open_code_file(i, true, true, path, cx);
        true
    }

    /// Closes the large image of the code panel. Returns `true` when an image was open.
    pub(super) fn close_code_image(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.code.as_mut().is_some_and(|c| c.image.take().is_some());
        if open {
            cx.notify();
        }
        open
    }

    /// The large view of an image file of the round, in the place of the diff. `path` is the path in
    /// the repository, `file` the copy in `files/`. The image fits the area and does not scroll (G-83).
    fn code_image_view(&self, path: &str, file: &str, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let theme = cx.theme();
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        Button::new("back-to-diff")
                            .icon(Icon::new(gpui_kit_assets::IconName::ArrowLeft))
                            .label("Back to the diff")
                            .xsmall()
                            .ghost()
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| this.close_code_image(cx));
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(path.to_string()),
                    )
                    .child(div().flex_none().text_xs().text_color(theme.muted_foreground).child("Esc")),
            )
            .child(
                // The image fits the area, with no scroll: a tall image shows whole, in the center.
                div()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .child(gpui::img(std::path::PathBuf::from(file)).size_full().object_fit(gpui::ObjectFit::Contain)),
            )
            .into_any_element()
    }

    /// The header of the code panel: the round menu, the commit chips, the mode and the counts.
    fn code_header(
        &self,
        d: &TaskDetail,
        round: &CodeRound,
        part: Part,
        split: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (now, rounds) = (now(), &d.rounds);
        let label = |r: &CodeRound| format!("Round {} · {} · {} ago", r.round, r.author, age(r.created_at, now));
        let weak = cx.entity().downgrade();
        let current = round.id;
        let items: Vec<(i64, String)> = rounds.iter().rev().map(|r| (r.id, label(r))).collect();
        let round_menu = Button::new("code-round")
            .child(
                h_flex()
                    .gap_1()
                    .child(Icon::new(gpui_kit_assets::IconName::GitBranch).xsmall())
                    .child(label(round))
                    .when(rounds.len() > 1, |d| d.child(Icon::new(IconName::ChevronDown).xsmall())),
            )
            .ghost()
            .small()
            .dropdown_menu(move |mut menu, _, _| {
                for (id, text) in &items {
                    let (id, weak) = (*id, weak.clone());
                    menu =
                        menu.item(PopupMenuItem::new(text.clone()).checked(id == current).on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.show_code(id, Part::All, cx));
                        }));
                }
                menu
            });
        let source = match (&round.branch, &round.base) {
            (Some(b), Some(base)) => format!("{b} → {base}"),
            _ => format!("{} commit{}", round.commits.len(), if round.commits.len() == 1 { "" } else { "s" }),
        };

        let mut chips = h_flex().gap_1().flex_wrap();
        if round.commits.len() > 1 || round.since {
            chips = chips.child(part_chip("commit-all".into(), "All".into(), Part::All, part, current, cx));
        }
        if round.since {
            let text = format!("Since round {}", round.round - 1);
            chips = chips.child(part_chip("commit-since".into(), text.into(), Part::Since, part, current, cx));
        }
        if round.commits.len() > 1 {
            for (i, c) in round.commits.iter().enumerate() {
                let short: String = c.sha.chars().take(7).collect();
                let text = format!("{short} {}", c.subject);
                let id = ElementId::NamedInteger("commit".into(), i as u64);
                chips = chips.child(part_chip(id, text.into(), Part::Commit(i), part, current, cx));
            }
        } else if let Some(c) = round.commits.first() {
            let short: String = c.sha.chars().take(7).collect();
            chips = chips.child(
                h_flex()
                    .gap_1()
                    .text_xs()
                    .child(div().font_family(cx.theme().mono_font_family.clone()).child(short))
                    .child(div().text_color(cx.theme().muted_foreground).truncate().child(c.subject.clone())),
            );
        }

        let hidden = self.code_files_hidden;
        let files_button = Button::new("code-files")
            .icon(IconName::PanelLeft)
            .ghost()
            .xsmall()
            .tooltip(if hidden { "Show the files" } else { "Hide the files" })
            .on_click(cx.listener(|this, _, _, cx| {
                this.code_files_hidden = !this.code_files_hidden;
                cx.notify();
            }));
        let mode = h_flex()
            .p_0p5()
            .gap_0p5()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted)
            .child(segment("code-unified", "Unified", !split, cx).on_click(cx.listener(|this, _, _, cx| {
                this.set_code_mode(DiffMode::Unified, cx);
            })))
            .child(segment("code-split", "Split", split, cx).on_click(cx.listener(|this, _, _, cx| {
                this.set_code_mode(DiffMode::Split, cx);
            })));
        let hint = (part != Part::All).then(|| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Select All to add line notes")
                .into_any_element()
        });
        v_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    // A narrow panel puts the last controls on a second line.
                    .flex_wrap()
                    // It is at the start of the row, so a narrow panel does not cut it (G-122).
                    .child(files_button)
                    .child(round_menu)
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(source))
                    .children(round.check_secs.map(|secs| {
                        // The check of the project passed before the move to review (P-29).
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(crate::theme::text_color(crate::theme::hex(crate::theme::GREEN), cx))
                            .child(Icon::new(gpui_kit_assets::IconName::CircleCheck).xsmall())
                            .child(format!("check passed ({secs} s)"))
                    }))
                    .children(round.check.as_ref().map(|c| check_state(c, cx)))
                    .child(div().flex_1())
                    .children(self.open_notes(d, cx))
                    .child(stat(round.added, round.removed, cx))
                    .child(mode),
            )
            .child(h_flex().gap_2().child(div().flex_1().min_w_0().child(chips)).children(hint))
            .into_any_element()
    }

    /// The menu of the line notes that nobody resolved, of all the rounds (P-58). A click shows the note.
    fn open_notes(&self, d: &TaskDetail, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notes: Vec<(i64, String, String)> = d
            .comment_list
            .iter()
            .filter(|c| c.open_note())
            .filter_map(|c| {
                let at = c.note.as_ref()?;
                let text: String = c.body.lines().next().unwrap_or_default().chars().take(60).collect();
                Some((
                    at.round_id,
                    at.path.clone(),
                    format!("Round {} · {}:{} · {text}", at.round, at.path, at.lines()),
                ))
            })
            .collect();
        if notes.is_empty() {
            return None;
        }
        let weak = cx.entity().downgrade();
        let label = format!("{} open note{}", notes.len(), if notes.len() == 1 { "" } else { "s" });
        let button = Button::new("open-notes").label(label).ghost().xsmall().dropdown_menu(move |menu, _, _| {
            let mut menu = menu.scrollable(true).max_h(px(320.));
            for (round_id, path, text) in notes.clone() {
                let weak = weak.clone();
                menu = menu.item(PopupMenuItem::new(text).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.show_code(round_id, Part::All, cx);
                        if let Some(code) = this.code.as_ref().filter(|c| c.round_id == round_id) {
                            code.state.update(cx, |s, cx| s.scroll_to_file(&path, cx));
                        }
                    });
                }));
            }
            menu
        });
        Some(button.into_any_element())
    }

    /// Resolves a line note, or opens it again.
    fn resolve_note(&mut self, id: i64, resolved: bool, cx: &mut Context<Self>) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        self.write(cx, |svc| svc.resolve_note(&Actor::Human, &reference, id, resolved));
    }

    /// Saves a line note in the memory of the project (P-65).
    fn remember_note(&mut self, body: &str, cx: &mut Context<Self>) {
        let Some(key) = self.detail.as_ref().map(|d| d.task.project.clone()) else { return };
        let text = kartaro_core::review_note(body);
        if self.write(cx, |svc| svc.add_note(&Actor::Human, &key, &text)) {
            self.notice("Saved to the memory of the project", cx);
        }
    }

    /// The file list: each file with its counts and its "viewed" mark. A click scrolls to it.
    fn file_list(&self, round: &CodeRound, cx: &mut Context<Self>) -> AnyElement {
        let Some(code) = &self.code else { return div().into_any_element() };
        // The counts are for the whole round.
        let since = code.part == Part::Since;
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().list_hover;
        let viewed_count = round.files.iter().filter(|f| self.viewed.contains(&(round.id, f.path.clone()))).count();
        let mut list = v_flex().gap_px().p_1();
        let weak = cx.entity().downgrade();
        for (i, f) in round.files.iter().enumerate().filter(|(_, f)| !since || code.paths.contains(&f.path)) {
            let viewed = self.viewed.contains(&(round.id, f.path.clone()));
            let (dir, name) = match f.path.rsplit_once('/') {
                Some((d, n)) => (format!("{d}/"), n.to_string()),
                None => (String::new(), f.path.clone()),
            };
            let path = f.path.clone();
            let shown = f.shown;
            let image = f.image.clone();
            let w = weak.clone();
            let open = image.is_some();
            let row = h_flex()
                .id(("code-file", i))
                .items_start()
                .gap_1p5()
                .px_2()
                .py_1()
                .rounded(cx.theme().radius)
                .text_xs()
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .when(!shown && !open, |d| d.opacity(0.55))
                .tooltip(tooltip_text(if shown {
                    f.path.clone()
                } else {
                    format!("{} — not shown (binary, large, lock file or past the size limit)", f.path)
                }))
                .on_click(move |_, _, cx| {
                    let path = path.clone();
                    let _ = w.update(cx, |this, cx| this.open_code_file(i, shown, open, &path, cx));
                })
                .child(
                    (if viewed {
                        Icon::new(IconName::CircleCheck)
                    } else if open {
                        gpui_kit_assets::IconName::Image.into()
                    } else {
                        Icon::new(IconName::File)
                    })
                    .xsmall()
                    .text_color(if viewed {
                        theme::status_color(kartaro_core::Status::Done, cx)
                    } else {
                        muted
                    }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                        .when(!dir.is_empty(), |d| d.child(div().truncate().text_color(muted).child(dir)))
                        .when_some(image, |d, path| d.child(thumbnail(&path, cx))),
                )
                .child(if since {
                    div().into_any_element()
                } else if shown {
                    stat(f.added, f.removed, cx).into_any_element()
                } else if open {
                    div().text_color(muted).child("image").into_any_element()
                } else {
                    div().text_color(muted).child("not shown").into_any_element()
                });
            list = list.child(row);
        }
        v_flex()
            .flex_none()
            .w(px(FILES_W))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(format!("Files · {viewed_count}/{} viewed", round.files.len())),
            )
            .child(div().flex_1().min_h_0().overflow_y_scrollbar().child(list))
            .into_any_element()
    }

    fn set_code_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if let Some(code) = &self.code {
            code.state.update(cx, |s, cx| s.set_mode(mode, cx));
        }
        cx.notify();
    }

    fn toggle_viewed(&mut self, round_id: i64, path: String, cx: &mut Context<Self>) {
        let key = (round_id, path);
        if !self.viewed.remove(&key) {
            // A viewed file folds to its header, as on a code review site.
            if let Some(code) = &self.code {
                code.state.update(cx, |s, cx| s.set_file_collapsed(&key.1, true, cx));
            }
            self.viewed.insert(key);
        } else if let Some(code) = &self.code {
            code.state.update(cx, |s, cx| s.set_file_collapsed(&key.1, false, cx));
        }
        cx.notify();
    }

    /// Opens the note editor under the last line of `range`. The lines of the range stay
    /// selected while the editor is open, and the note quotes all of them (G-82).
    fn start_note(&mut self, range: DiffLineRange, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = &self.code else { return };
        let (state, round_id) = (code.state.clone(), code.round_id);
        // The diff clips the range to the lines of the patch and puts its ends in order.
        let (range, text) = state.update(cx, |s, cx| {
            s.set_selected_lines(Some(range), cx);
            (s.selected_lines(), s.selected_text(cx))
        });
        let Some(range) = range else { return };
        let text = text.trim_end_matches(['\n', '\r']).to_string();
        if text.lines().count() > MAX_NOTE_LINES {
            state.update(cx, |s, cx| s.set_selected_lines(None, cx));
            return self.error(format!("Select at most {MAX_NOTE_LINES} lines for one note."), cx);
        }
        let side = |s: DiffSide| if s == DiffSide::Original { Side::Old } else { Side::New };
        let at = LineRef {
            round_id,
            round: 0,
            path: range.path().to_string(),
            start: range.start() as u32,
            start_side: side(range.side()),
            line: range.end() as u32,
            side: side(range.end_side()),
            code: text,
        };
        // A note with text moves to the new lines.
        let keep = self.has_note_text(cx);
        if let Some(code) = &mut self.code {
            code.adding = Some(at);
        }
        self.code_note.update(cx, |s, cx| {
            if !keep {
                s.set_value("", window, cx);
            }
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// Saves the text of the note editor as a line note comment of the task (G-81).
    /// The editor stays open with its text when the write fails.
    fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.code_note.read(cx).value().trim().to_string();
        let Some(at) = self.code.as_ref().and_then(|c| c.adding.clone()) else { return };
        if !body.is_empty() {
            let up = TaskUpdate { notes: vec![LineNote { at, body }], ..Default::default() };
            if !self.update_selected(up, cx) {
                return;
            }
        }
        self.cancel_note(window, cx);
    }

    fn cancel_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(code) = &mut self.code {
            code.adding = None;
            code.state.update(cx, |s, cx| s.set_selected_lines(None, cx));
        }
        self.code_note.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// `true` when the note editor is open with text.
    pub(super) fn has_note_text(&self, cx: &gpui::App) -> bool {
        self.code.as_ref().is_some_and(|c| c.adding.is_some()) && !self.code_note.read(cx).value().trim().is_empty()
    }
}

/// The thumbnail of an image file of the list, as the thumbnails of the attachments (P-19, G-83).
fn thumbnail(path: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex_none()
        .mt_1()
        .size(px(72.))
        .overflow_hidden()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .child(gpui::img(std::path::PathBuf::from(path)).size_full().object_fit(gpui::ObjectFit::Contain))
        .into_any_element()
}

/// A chip of the code header that shows `part` of the round. `current` is the part that shows now.
fn part_chip(
    id: ElementId,
    text: SharedString,
    part: Part,
    current: Part,
    round_id: i64,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let selected = part == current;
    let theme = cx.theme();
    let accent = theme.primary;
    let hover = theme.list_hover;
    div()
        .id(id)
        .max_w(px(260.))
        .px_2()
        .h(px(22.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .text_xs()
        .cursor_pointer()
        .when(selected, |d| d.bg(accent.opacity(0.12)).border_color(accent.opacity(0.5)).text_color(accent))
        .when(!selected, |d| d.border_color(theme.border).hover(move |d| d.bg(hover)))
        .child(div().truncate().child(text))
        .on_click(cx.listener(move |this, _, _, cx| this.show_code(round_id, part, cx)))
        .into_any_element()
}

/// The icon of a check that did not pass (P-d20261229-2).
pub(super) fn check_icon(check: &RoundCheck, cx: &App) -> Icon {
    let (icon, color) = match check {
        RoundCheck::Pending => (gpui_kit_assets::IconName::Clock, cx.theme().muted_foreground),
        RoundCheck::Failed(_) | RoundCheck::Error(_) => {
            (gpui_kit_assets::IconName::CircleX, crate::theme::text_color(crate::theme::hex(crate::theme::RED), cx))
        }
    };
    Icon::new(icon).xsmall().text_color(color)
}

/// The icon and the text of a check that did not pass, for example `check pending`.
pub(super) fn check_state(check: &RoundCheck, cx: &App) -> gpui::Div {
    h_flex()
        .gap_1()
        .min_w_0()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(check_icon(check, cx))
        .child(div().min_w_0().truncate().child(check.text()))
}

/// `+12 −3` in green and red.
pub(super) fn stat(added: u32, removed: u32, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .flex_none()
        .gap_1()
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .child(div().text_color(theme.green).child(format!("+{added}")))
        .child(div().text_color(theme.red).child(format!("−{removed}")))
}

/// A line note under its code line: the avatar, the author, the severity of a review point (P-c140),
/// the age and the text. A resolved note is pale. The human resolves it or opens it again (P-58).
fn note_card(id: &ElementId, note: &Note, app: gpui::WeakEntity<KartaroApp>, cx: &App) -> AnyElement {
    let (
        Note::Saved { author, author_kind, body, created_at, lines, resolved, severity },
        ElementId::NamedInteger(_, comment),
    ) = (note, id)
    else {
        return div().into_any_element();
    };
    let (comment, open) = (*comment as i64, resolved.is_none());
    let theme = cx.theme();
    let name = if author_kind == HUMAN { HUMAN } else { author };
    let label = if author_kind == HUMAN { "You".to_string() } else { author.to_string() };
    let (remember, text) = (app.clone(), body.to_string());
    let remember = Button::new(("remember-note", comment as u64)).label("Save to memory").ghost().xsmall().on_click(
        move |_, _, cx| {
            let _ = remember.update(cx, |this, cx| this.remember_note(&text, cx));
        },
    );
    let button = Button::new(("resolve-note", comment as u64))
        .label(if open { "Resolve" } else { "Reopen" })
        .ghost()
        .xsmall()
        .on_click(move |_, _, cx| {
            let _ = app.update(cx, |this, cx| this.resolve_note(comment, open, cx));
        });
    h_flex()
        .when(!open, |d| d.opacity(0.65))
        .items_start()
        .gap_2()
        .mx_3()
        .my_1p5()
        .p_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .shadow(theme::card_shadow(cx))
        .font_family(theme.font_family.clone())
        .child(avatar(name, 20., cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .when_some(*severity, |d, severity| {
                            let (text, color) = theme::severity_mark(severity);
                            d.child(pill(text.into(), color, cx))
                        })
                        .when_some(lines.as_ref(), |d, lines| {
                            d.child(div().text_color(theme.muted_foreground).child(format!("· lines {lines}")))
                        })
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(format!("· {} ago", age(*created_at, now()))),
                        )
                        .when_some(resolved.as_ref(), |d, by| {
                            let by = if by == HUMAN { "you" } else { by };
                            d.child(div().text_color(theme.green).child(format!("· resolved by {by}")))
                        })
                        .child(div().flex_1())
                        .child(remember)
                        .child(button),
                )
                .child(div().text_sm().whitespace_normal().child(body.to_string())),
        )
        .into_any_element()
}

/// The editor of a new line note: a text box and the "Add note" and "Cancel" buttons.
fn note_editor(input: &Entity<TextareaState>, app: gpui::WeakEntity<KartaroApp>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (add_app, cancel_app) = (app.clone(), app);
    v_flex()
        .gap_2()
        .mx_3()
        .my_1p5()
        .p_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.primary.opacity(0.6))
        .bg(theme.popover)
        .shadow(theme::card_shadow(cx))
        .font_family(theme.font_family.clone())
        .child(Textarea::new(input))
        .child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(Button::new("cancel-note").label("Cancel").ghost().xsmall().on_click(move |_, window, cx| {
                    let _ = cancel_app.update(cx, |this, cx| this.cancel_note(window, cx));
                }))
                .child(Button::new("add-note").label("Add note").primary().xsmall().on_click(move |_, window, cx| {
                    let _ = add_app.update(cx, |this, cx| this.add_note(window, cx));
                })),
        )
        .into_any_element()
}
