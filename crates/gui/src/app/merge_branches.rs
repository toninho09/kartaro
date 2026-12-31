//! "Merge branches…": the dialog that makes a card whose agent merges one branch into another.
//! Doc: docs/gui/task-dialog/other.md

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, Concurrency, RuleKind, merge};

use super::dialogs::{DialogSpec, PendingDiscard};
use super::merge::option_menu;
use super::{KartaroApp, section_label};

const MERGE_BRANCHES_W: f32 = 520.;

/// The state of the dialog.
pub(super) struct MergeBranchesForm {
    /// Each open of the dialog has its own mark, thus an old result does not go in a new form.
    mark: Arc<()>,
    project: String,
    /// `None` while git reads the branches.
    branches: Option<Vec<String>>,
    source: String,
    target: String,
    delete_source: bool,
    /// `true` when the workflow starts an agent for a new card.
    starts: bool,
    error: Option<SharedString>,
}

/// The first source and target: the open branch goes into the base branch.
fn first_choice(branches: &[String], base: &str, current: Option<String>) -> (String, String) {
    let target = merge::default_target(branches, base, current.clone());
    let source = current.filter(|c| *c != target && branches.contains(c));
    let source = source.or_else(|| branches.iter().find(|b| **b != target).cloned()).unwrap_or_default();
    (source, target)
}

impl KartaroApp {
    /// Opens the dialog for the current project. The command is in the menu of the header button: a third button
    /// takes space that a narrow window does not have.
    pub(super) fn open_merge_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project().map(|p| p.key.clone()) else { return };
        let Ok(Some(repo)) = self.svc.repo_path(&project) else {
            return self.need_repo(&project, window, cx);
        };
        let Some(wf) = self.svc.workflow(&project).or_log("read.workflow") else { return };
        if wf.concurrency != Concurrency::Worktree {
            return self.error("Select \"Worktrees\" first: project settings → Workflow → Limits.", cx);
        }
        if !self.prepare_dialog(PendingDiscard::OpenDialog(Self::open_merge_branches), window, cx) {
            return;
        }
        let spec = DialogSpec {
            width: MERGE_BRANCHES_W,
            title: |app, _, _| {
                let project = app.merge_branches_form.as_ref().map(|f| f.project.clone()).unwrap_or_default();
                div().child(format!("Merge branches: {project}")).into_any_element()
            },
            body: |app, _, cx| app.render_merge_branches(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let mark = Arc::new(());
        self.merge_branches_form = Some(MergeBranchesForm {
            mark: mark.clone(),
            project,
            branches: None,
            source: String::new(),
            target: String::new(),
            delete_source: false,
            starts: wf.rule(RuleKind::Work).enabled,
            error: None,
        });
        let work = cx.background_executor().spawn(async move { (merge::targets(&repo), merge::current_branch(&repo)) });
        cx.spawn(async move |this, cx| {
            let (branches, current) = work.await;
            let _ = this.update(cx, |this, cx| {
                let form = this.merge_branches_form.as_mut().filter(|f| Arc::ptr_eq(&f.mark, &mark));
                let Some(form) = form else { return };
                (form.source, form.target) = first_choice(&branches, &wf.base_branch, current);
                form.branches = Some(branches);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn create_merge_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.merge_branches_form else { return };
        let (project, source, target) = (form.project.clone(), form.source.clone(), form.target.clone());
        let delete = form.delete_source;
        match self.try_write(cx, |svc| svc.create_merge_card(&Actor::Human, &project, &source, &target, delete)) {
            Ok(task) => {
                self.notice(format!("{} merges {source} into {target}", task.reference), cx);
                window.close_dialog(cx);
            }
            Err(e) => {
                if let Some(form) = &mut self.merge_branches_form {
                    form.error = Some(e.to_string().into());
                }
            }
        }
        cx.notify();
    }

    fn render_merge_branches(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.merge_branches_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let Some(branches) = &form.branches else {
            return div().py_1().text_sm().text_color(muted).child("Reading the branches…").into_any_element();
        };
        if branches.len() < 2 {
            let text = "The repository has no two local branches to merge.";
            return div().py_1().text_sm().text_color(muted).child(text).into_any_element();
        }
        let options: Vec<_> = branches.iter().map(|b| (b.clone(), b.clone())).collect();
        let source = option_menu(
            "merge-branches-source",
            Lucide::GitBranch,
            form.source.clone(),
            options.clone(),
            form.source.clone(),
            |this, branch, _, cx| this.change_merge_branches(|f| f.source = branch, cx),
            cx,
        );
        let target = option_menu(
            "merge-branches-target",
            Lucide::GitBranch,
            form.target.clone(),
            options,
            form.target.clone(),
            |this, branch, _, cx| this.change_merge_branches(|f| f.target = branch, cx),
            cx,
        );
        let delete = Checkbox::new("merge-branches-delete")
            .label("Delete the source branch after the merge")
            .checked(form.delete_source)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.change_merge_branches(|f| f.delete_source = on, cx);
            }));
        let start = if form.starts {
            "The workflow starts the agent."
        } else {
            "The stage \"Author\" is off: start the agent from the card."
        };
        let note = format!(
            "The agent merges in the branch of the card, resolves the conflicts and runs the tests. The target \
             changes only after the approval of the card. {start}"
        );
        v_flex()
            .gap_4()
            .py_1()
            .child(
                v_flex().gap_1p5().child(section_label("Merge", cx)).child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(source)
                        .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
                        .child(target),
                ),
            )
            .child(delete)
            .child(div().text_xs().text_color(muted).child(note))
            .children(form.error.clone().map(|e| div().text_sm().text_color(danger).child(e)))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("merge-branches-cancel")
                            .label("Cancel")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("merge-branches-create")
                            .label("Create card")
                            .icon(Lucide::GitMerge)
                            .primary()
                            .small()
                            .disabled(form.source == form.target)
                            .on_click(cx.listener(|this, _, window, cx| this.create_merge_card(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Changes a field. The error of the old choice goes away.
    fn change_merge_branches(&mut self, change: impl FnOnce(&mut MergeBranchesForm), cx: &mut Context<Self>) {
        if let Some(form) = &mut self.merge_branches_form {
            change(form);
            form.error = None;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_open_branch_goes_into_the_base() {
        let branches = ["dev", "feat", "main"].map(String::from);
        let choice = |base: &str, current: &str| {
            let (source, target) = first_choice(&branches, base, Some(current.into()));
            format!("{source} > {target}")
        };
        assert_eq!(choice("main", "feat"), "feat > main");
        assert_eq!(choice("main", "main"), "dev > main");
        assert_eq!(choice("main", "kartaro/api-1"), "dev > main");
        // With no base branch, the open branch is the base.
        assert_eq!(choice("", "main"), "dev > main");
        assert_eq!(first_choice(&branches[..1], "", None), (String::new(), "dev".into()));
    }
}
