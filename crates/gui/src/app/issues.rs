//! The dialog "Import issues" (P-91, G-165).
//! Doc: docs/gui/settings/dialogs.md

use std::collections::{BTreeMap, HashMap};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Actor;
use kartaro_core::forge::{Client, ForgeSettings, Issue, IssuePage, IssueQuery};
use kartaro_core::journal::OrLog;

use super::KartaroApp;
use super::dialogs::{DialogSpec, PendingDiscard};
use super::merge::count;
use super::widgets::tooltip_text;
use crate::theme::px;

const ISSUES_W: f32 = 760.;
const LIST_H: f32 = 300.;
const PREVIEW_H: f32 = 140.;

/// The state of the dialog.
pub(super) struct IssuesForm {
    key: String,
    settings: ForgeSettings,
    /// Search, label, assignee and milestone.
    filters: [Entity<InputState>; 4],
    page: usize,
    /// `None` while the server works.
    list: Option<Result<IssuePage, String>>,
    /// The issues that have a card, with the card.
    imported: HashMap<i64, String>,
    /// The selected issues of all the pages.
    picked: BTreeMap<i64, Issue>,
    shown: Option<Issue>,
    /// The number of the last request. An older result is not shown.
    seq: u64,
}

impl KartaroApp {
    /// `true` when the project has a known git server. It can run git, so do not call it in a render.
    pub(super) fn has_git_server(&self, key: &str) -> bool {
        self.svc.forge(key).or_log("read.forge").is_some_and(|s| s.is_known())
    }

    pub(super) fn open_issues(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let settings = match self.svc.forge(key) {
            Ok(settings) => settings,
            Err(e) => return self.error(e.to_string(), cx),
        };
        if !settings.is_known() {
            return self.error(format!("Select the git server of {key} first: project settings → Git server."), cx);
        }
        if !self.prepare_dialog(PendingDiscard::Issues(key.to_string()), window, cx) {
            return;
        }
        let filters = ["Search", "Label", "Assignee", "Milestone"]
            .map(|text| cx.new(|cx| InputState::new(window, cx).placeholder(text)));
        for input in &filters {
            cx.subscribe(input, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.load_issues(1, cx);
                }
            })
            .detach();
        }
        let spec = DialogSpec {
            width: ISSUES_W,
            title: |app, _, _| {
                let path = app.issues_form.as_ref().map(|f| f.settings.path.clone()).unwrap_or_default();
                div().child(SharedString::from(format!("Import issues of {path}"))).into_any_element()
            },
            body: |app, _, cx| app.render_issues(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.issues_form = Some(IssuesForm {
            key: key.to_string(),
            settings,
            filters,
            page: 1,
            list: None,
            imported: HashMap::new(),
            picked: BTreeMap::new(),
            shown: None,
            seq: self.dialog_seq << 16,
        });
        self.load_issues(1, cx);
    }

    fn load_issues(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(form) = &mut self.issues_form else { return };
        form.seq += 1;
        form.page = page;
        form.list = None;
        form.imported = self
            .svc
            .imported_issues(&form.key, &form.settings.host, &form.settings.path)
            .or_log("read.imported_issues")
            .unwrap_or_default();
        let [search, label, assignee, milestone] =
            form.filters.each_ref().map(|f| f.read(cx).value().trim().to_string());
        let query = IssueQuery { search, label, assignee, milestone, page };
        let (seq, settings) = (form.seq, form.settings.clone());
        let work = cx.background_executor().spawn(async move { Client::new(&settings)?.issues(&query) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.issues_form.as_mut().filter(|f| f.seq == seq) {
                    form.list = Some(result.map_err(|e: kartaro_core::Error| e.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Makes one card from each selected issue. An issue that fails stays selected.
    fn import_issues(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.issues_form else { return };
        let (key, settings) = (form.key.clone(), form.settings.clone());
        let issues: Vec<Issue> = form.picked.values().cloned().collect();
        let (mut made, mut cut) = (0, 0);
        for issue in issues {
            match self.try_write(cx, |svc| svc.import_issue(&Actor::Human, &key, &settings, &issue)) {
                Ok(done) => {
                    made += 1;
                    cut += usize::from(done.cut);
                    if let Some(form) = &mut self.issues_form {
                        form.picked.remove(&issue.number);
                        form.imported.insert(issue.number, done.task.reference);
                    }
                }
                Err(e) => return self.error(e.to_string(), cx),
            }
        }
        let cut =
            if cut > 0 { format!(" {} cut: the text was too long.", count(cut, "description")) } else { String::new() };
        self.notice(format!("Created {} in Backlog.{cut}", count(made, "card")), cx);
        window.close_dialog(cx);
    }

    fn render_issues(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.issues_form else { return div().into_any_element() };
        let (muted, border, hover, danger) = {
            let t = cx.theme();
            (t.muted_foreground, t.border, t.muted.opacity(0.5), t.danger)
        };
        let filters =
            h_flex().gap_2().children(form.filters.iter().map(|f| div().flex_1().child(Input::new(f).small()))).child(
                Button::new("issues-search")
                    .icon(Lucide::Search)
                    .label("Search")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.load_issues(1, cx))),
            );
        let note = |text: String, color| div().p_3().text_sm().text_color(color).child(text).into_any_element();
        let mut more = false;
        let error = match &form.list {
            Some(Err(e)) => Some(load_error(&form.settings, e, danger)),
            _ => None,
        };
        let rows: Vec<AnyElement> = match &form.list {
            None => vec![note("Reading the issues…".into(), muted)],
            Some(Err(_)) => Vec::new(),
            Some(Ok(page)) if page.issues.is_empty() => vec![note("No open issue.".into(), muted)],
            Some(Ok(page)) => {
                more = page.more;
                page.issues.iter().map(|i| self.issue_row(form, i, border, hover, muted, cx)).collect()
            }
        };
        let list = v_flex()
            .id("issues-list")
            .h(px(LIST_H))
            .overflow_y_scroll()
            .border_1()
            .border_color(border)
            .rounded(cx.theme().radius)
            .children(rows);
        let preview = v_flex().id("issue-preview").h(px(PREVIEW_H)).overflow_y_scroll().gap_1().text_sm().child(
            match &form.shown {
                None => div().text_color(muted).child("Click an issue to read its text."),
                Some(i) if i.body.trim().is_empty() => {
                    div().text_color(muted).child(format!("#{} has no text.", i.number))
                }
                Some(i) => div().child(i.body.clone()),
            },
        );
        let page = form.page;
        let loading = form.list.is_none();
        let step = |id: &'static str, label: &'static str, to: usize, off: bool| {
            Button::new(id)
                .label(label)
                .ghost()
                .small()
                .disabled(off || loading)
                .on_click(cx.listener(move |this, _, _, cx| this.load_issues(to, cx)))
        };
        let picked = form.picked.len();
        let footer = h_flex()
            .gap_2()
            .child(step("issues-previous", "Previous", page.saturating_sub(1).max(1), page <= 1))
            .child(div().text_xs().text_color(muted).child(format!("Page {page}")))
            .child(step("issues-next", "Next", page + 1, !more))
            .child(div().flex_1())
            .child(
                Button::new("issues-cancel")
                    .label("Cancel")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
            )
            .child(
                Button::new("issues-import")
                    .label(if picked == 0 {
                        "Import".to_string()
                    } else {
                        format!("Import {}", count(picked, "issue"))
                    })
                    .primary()
                    .small()
                    .disabled(picked == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.import_issues(window, cx))),
            );
        v_flex()
            .gap_3()
            .py_1()
            .child(filters)
            .map(|d| match error {
                Some(error) => d.child(error),
                None => d.child(list).child(preview),
            })
            .child(div().text_xs().text_color(muted).child(
                "Each issue makes a card in Backlog. The card is a copy: a later change of the issue does not change it.",
            ))
            .child(footer)
            .into_any_element()
    }

    fn issue_row(
        &self,
        form: &IssuesForm,
        issue: &Issue,
        border: gpui::Hsla,
        hover: gpui::Hsla,
        muted: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let number = issue.number;
        let card = form.imported.get(&number).cloned();
        let (pick, show) = (issue.clone(), issue.clone());
        let shown = form.shown.as_ref().is_some_and(|i| i.number == number);
        h_flex()
            .id(("issue", number as u64))
            .flex_none()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_b_1()
            .border_color(border)
            .cursor_pointer()
            .when(shown, |d| d.bg(hover))
            .hover(move |d| d.bg(hover))
            .child(
                Checkbox::new(("issue-pick", number as u64))
                    .checked(card.is_some() || form.picked.contains_key(&number))
                    .disabled(card.is_some())
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(form) = &mut this.issues_form {
                            if *on {
                                form.picked.insert(number, pick.clone());
                            } else {
                                form.picked.remove(&number);
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(div().flex_none().text_xs().text_color(muted).child(format!("#{number}")))
            .child(div().flex_1().min_w_0().truncate().text_sm().child(issue.title.clone()))
            .child(
                div().flex_none().max_w(px(220.)).truncate().text_xs().text_color(muted).child(issue.labels.join(", ")),
            )
            .children(card.map(|c| div().flex_none().text_xs().text_color(muted).child(format!("in {c}"))))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.issues_form {
                    form.shown = Some(show.clone());
                    cx.notify();
                }
            }))
            .into_any_element()
    }
}

/// A short text for a failed read. The tooltip has the text of the server.
fn load_error(settings: &ForgeSettings, error: &str, color: gpui::Hsla) -> AnyElement {
    let login = settings.kind.map(|k| format!(" and `{}`", k.login_command())).unwrap_or_default();
    div()
        .id("issues-error")
        .p_3()
        .text_sm()
        .text_color(color)
        .tooltip(tooltip_text(error.to_string()))
        .child(format!("Kartaro cannot read {}. Check the repository path{login}.", settings.path))
        .into_any_element()
}
