//! The git state of the folder in the "New project" dialog, and its first commit (G-173). The rules are
//! in `kartaro_core::first_commit`.
//! Doc: docs/gui/settings/dialogs.md

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use kartaro_core::first_commit::{self, Alert, AlertReason, FolderState, LARGE_FILE_BYTES, Preview};

use super::KartaroApp;
use crate::theme::{self, px};

/// The list of the first commit draws at most this number of files.
const MAX_ROWS: usize = 200;

/// The git state of the folder of the dialog.
#[derive(Default)]
pub(super) struct FolderGit {
    /// A result of an older number is of another folder or of a closed dialog.
    seq: u64,
    /// `None`: not read, or git cannot read the folder.
    state: Option<FolderState>,
    /// `Some`: the dialog shows the files and asks to confirm them.
    preview: Option<Preview>,
    busy: Option<Busy>,
    error: Option<SharedString>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Reading,
    Committing,
}

/// The end of the read for "Initialize repository".
enum Listed {
    /// The folder got commits from outside.
    Ready,
    Files(Preview),
}

/// The end of "Create first commit".
enum Committed {
    Done,
    /// The files are not the confirmed files.
    Changed(Preview),
    Failed(String),
}

impl FolderGit {
    /// Removes the warning, the list and the error. A result that is on its way is then too late.
    pub(super) fn reset(&mut self) {
        *self = Self { seq: self.seq + 1, ..Self::default() };
    }

    /// `true` during `git init` and the commit: the project and its folder cannot change.
    pub(super) fn committing(&self) -> bool {
        self.busy == Some(Busy::Committing)
    }

    /// `true` when the form cannot create the project now.
    pub(super) fn blocks_create(&self) -> bool {
        self.committing() || self.preview.is_some()
    }

    /// `true` when the form shows the warning and "Initialize repository".
    fn warns(&self) -> bool {
        match self.state {
            Some(state) => state != FolderState::Ready,
            None => self.error.is_some(),
        }
    }

    fn start(&mut self, busy: Busy) -> u64 {
        self.busy = Some(busy);
        self.error = None;
        self.seq
    }

    fn read_done(&mut self, result: Result<FolderState, String>) {
        self.busy = None;
        match result {
            Ok(state) => self.state = Some(state),
            Err(e) => self.error = Some(e.into()),
        }
    }

    /// Gives `true` when the folder has no file to confirm, so the commit starts at once.
    fn listed(&mut self, result: Result<Listed, String>) -> bool {
        self.busy = None;
        match result {
            Ok(Listed::Ready) => self.state = Some(FolderState::Ready),
            Ok(Listed::Files(preview)) if preview.files.is_empty() => return true,
            Ok(Listed::Files(preview)) => self.preview = Some(preview),
            Err(e) => self.error = Some(e.into()),
        }
        false
    }

    fn committed(&mut self, result: Committed) {
        self.busy = None;
        match result {
            Committed::Done => {
                self.state = Some(FolderState::Ready);
                self.preview = None;
            }
            Committed::Changed(preview) => {
                self.preview = Some(preview);
                self.error = Some("The files changed. Look at the list again and confirm it.".into());
            }
            Committed::Failed(e) => {
                self.preview = None;
                self.error = Some(e.into());
            }
        }
    }
}

fn list(dir: &Path) -> Result<Listed, String> {
    let text = |e: kartaro_core::Error| e.to_string();
    if first_commit::folder_state(dir).map_err(text)? == FolderState::Ready {
        return Ok(Listed::Ready);
    }
    first_commit::preview(dir).map(Listed::Files).map_err(text)
}

fn commit(dir: &Path, files: &[String]) -> Committed {
    let Err(e) = first_commit::start(dir, files) else { return Committed::Done };
    match first_commit::preview(dir) {
        Ok(preview) if preview.files != files => Committed::Changed(preview),
        _ => Committed::Failed(e.to_string()),
    }
}

fn warning_text(state: Option<FolderState>) -> &'static str {
    match state {
        Some(FolderState::NoCommits) => {
            "This repository has no commits: the agents work in the folder, one at a time, with no diff, merge or revert."
        }
        _ => "This folder has no git: the agents work in it, one at a time, with no diff, merge or revert.",
    }
}

fn alert_text(alert: &Alert) -> String {
    match alert.reason {
        AlertReason::Secret => format!("{}: possible secret", alert.path),
        AlertReason::Large => format!("{}: larger than {} MB", alert.path, LARGE_FILE_BYTES / (1024 * 1024)),
        AlertReason::Generated { files: 1 } => format!("{}/: generated folder, 1 file", alert.path),
        AlertReason::Generated { files } => format!("{}/: generated folder, {files} files", alert.path),
    }
}

fn count_text(files: usize) -> String {
    match files {
        1 => "The first commit gets 1 file".into(),
        n => format!("The first commit gets {n} files"),
    }
}

/// The line below the list when it does not show all the files.
fn hidden_text(files: usize) -> Option<String> {
    let hidden = files.checked_sub(MAX_ROWS).filter(|n| *n > 0)?;
    Some(format!("and {hidden} more"))
}

impl KartaroApp {
    /// Reads the git state of the folder that the user selected.
    pub(super) fn read_folder_git(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.folder_git.reset();
        let seq = self.folder_git.start(Busy::Reading);
        let work =
            cx.background_executor().spawn(async move { first_commit::folder_state(&dir).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.folder_git.seq == seq {
                    this.folder_git.read_done(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// "Initialize repository": lists the files. With no file, it makes the commit at once.
    fn list_first_commit(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.project_folder.clone() else { return };
        if self.folder_git.busy.is_some() {
            return;
        }
        let seq = self.folder_git.start(Busy::Reading);
        let work = cx.background_executor().spawn(async move { list(&dir) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.folder_git.seq == seq {
                    if this.folder_git.listed(result) {
                        this.make_first_commit(Vec::new(), cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Makes the commit of the confirmed files. A close of the dialog does not stop it.
    fn make_first_commit(&mut self, files: Vec<String>, cx: &mut Context<Self>) {
        let Some(dir) = self.project_folder.clone() else { return };
        if self.folder_git.busy.is_some() {
            return;
        }
        let seq = self.folder_git.start(Busy::Committing);
        // The quit asks while git works.
        self.git_work += 1;
        let work = cx.background_executor().spawn(async move { commit(&dir, &files) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.git_work -= 1;
                if this.folder_git.seq == seq {
                    this.folder_git.committed(result);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The warning, the button and the error below the folder field.
    pub(super) fn render_folder_git(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let git = &self.folder_git;
        if self.project_folder.is_none() || !git.warns() {
            return None;
        }
        let danger = theme::text_color(cx.theme().danger, cx);
        let warning = theme::text_color(theme::question_color(), cx);
        Some(
            v_flex()
                .gap_1p5()
                .items_start()
                .child(div().text_xs().text_color(warning).child(warning_text(git.state)))
                .child(
                    Button::new("project-init")
                        .label("Initialize repository")
                        .outline()
                        .small()
                        .loading(git.busy.is_some())
                        .disabled(git.busy.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.list_first_commit(cx))),
                )
                .children(git.error.clone().map(|e| div().text_xs().text_color(danger).child(e)))
                .into_any_element(),
        )
    }

    /// The files of the first commit, with the alerts on top. It takes the place of the form.
    pub(super) fn render_first_commit(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let git = &self.folder_git;
        let preview = git.preview.as_ref()?;
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let danger = theme::text_color(cx.theme().danger, cx);
        let warning = theme::text_color(theme::question_color(), cx);
        let busy = git.committing();
        let box_of = |id: &'static str, height: f32| {
            v_flex().id(id).max_h(px(height)).min_h_0().overflow_y_scroll().p_2().border_1().rounded_md().text_xs()
        };
        let alerts =
            (!preview.alerts.is_empty()).then(|| {
                v_flex()
                    .gap_1()
                    .child(div().text_sm().text_color(warning).child(format!("Check these ({})", preview.alerts.len())))
                    .child(
                        box_of("first-commit-alerts", 120.)
                            .border_color(warning)
                            .children(preview.alerts.iter().map(|a| div().flex_none().child(alert_text(a)))),
                    )
                    .child(div().text_xs().text_color(muted).child(
                        "To leave one out, go back, add it to .gitignore and try again. You can also commit them.",
                    ))
            });
        let files = v_flex()
            .gap_1()
            .child(div().text_sm().child(count_text(preview.files.len())))
            .child(div().text_xs().text_color(muted).truncate().child(preview.root.display().to_string()))
            .child(
                box_of("first-commit-files", 220.)
                    .border_color(border)
                    .children(preview.files.iter().take(MAX_ROWS).map(|f| div().flex_none().child(f.clone()))),
            )
            .children(hidden_text(preview.files.len()).map(|t| div().text_xs().text_color(muted).child(t)));
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .child(Button::new("first-commit-back").label("Back").ghost().small().disabled(busy).on_click(cx.listener(
                |this, _, _, cx| {
                    this.folder_git.preview = None;
                    this.folder_git.error = None;
                    cx.notify();
                },
            )))
            .child(
                Button::new("first-commit-create")
                    .label("Create first commit")
                    .primary()
                    .small()
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _window: &mut Window, cx| {
                        let Some(preview) = &this.folder_git.preview else { return };
                        let files = preview.files.clone();
                        this.make_first_commit(files, cx);
                    })),
            );
        Some(
            v_flex()
                .gap_4()
                .children(alerts)
                .child(files)
                .children(git.error.clone().map(|e| div().text_sm().text_color(danger).child(e)))
                .child(buttons)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(files: &[&str]) -> Preview {
        Preview { root: "/p".into(), files: files.iter().map(|f| f.to_string()).collect(), alerts: Vec::new() }
    }

    #[test]
    fn the_warning_shows_only_when_the_folder_is_not_ready() {
        let mut git = FolderGit::default();
        assert!(!git.warns());
        git.read_done(Ok(FolderState::Ready));
        assert!(!git.warns());
        git.read_done(Ok(FolderState::NoRepository));
        assert!(git.warns());
        git.reset();
        assert!(!git.warns());
        git.read_done(Err("git is not installed".into()));
        assert!(git.warns());
    }

    #[test]
    fn a_reset_makes_an_older_result_too_late() {
        let mut git = FolderGit::default();
        let seq = git.start(Busy::Committing);
        assert!(git.committing() && git.blocks_create());
        git.reset();
        assert!(git.seq != seq && !git.blocks_create());
    }

    #[test]
    fn files_need_a_confirmation_and_an_empty_folder_does_not() {
        let mut git = FolderGit::default();
        assert!(git.listed(Ok(Listed::Files(preview(&[])))));
        assert!(git.preview.is_none());
        assert!(!git.listed(Ok(Listed::Files(preview(&["a"])))));
        assert!(git.blocks_create());
        git.committed(Committed::Changed(preview(&["a", "b"])));
        assert_eq!(git.preview.as_ref().map(|p| p.files.len()), Some(2));
        assert!(git.error.is_some());
        git.committed(Committed::Failed("no name".into()));
        assert!(git.preview.is_none() && !git.blocks_create());
        git.committed(Committed::Done);
        assert!(!git.warns());
    }

    #[test]
    fn the_texts() {
        let alert = |reason| alert_text(&Alert { path: "x".into(), reason });
        assert_eq!(alert(AlertReason::Secret), "x: possible secret");
        assert_eq!(alert(AlertReason::Large), "x: larger than 10 MB");
        assert_eq!(alert(AlertReason::Generated { files: 3 }), "x/: generated folder, 3 files");
        assert_eq!(hidden_text(MAX_ROWS), None);
        assert_eq!(hidden_text(MAX_ROWS + 5).as_deref(), Some("and 5 more"));
        assert_eq!(count_text(1), "The first commit gets 1 file");
    }
}
