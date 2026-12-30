//! The page "Git server" of the project settings (P-90, G-163).
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Actor;
use kartaro_core::forge::{Client, Delivery, ForgeKind, ForgeSettings, OnOpen, OnProblem};

use super::{choice, differs, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme;

/// The fields of the page.
pub(in crate::app) struct ServerForm {
    saved: ForgeSettings,
    host: Entity<InputState>,
    path: Entity<InputState>,
    remote: Entity<InputState>,
    branch: Entity<InputState>,
    testing: bool,
    test: Option<Result<String, String>>,
    /// The number of the last test. An older result is not shown.
    seq: u64,
}

impl ServerForm {
    pub(in crate::app) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let mut input = |text: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(text));
        Self {
            saved: ForgeSettings::default(),
            host: input("git.example.com or git.example.com:8443"),
            path: input("group/project"),
            remote: input("origin"),
            branch: input("kartaro/{key}-{number}"),
            testing: false,
            test: None,
            seq: 0,
        }
    }
}

/// A button: its label, if it is the saved value, and its change.
type Choice = (&'static str, bool, fn(&mut ForgeSettings));

impl KartaroApp {
    pub(in crate::app) fn refresh_server_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.project_edit_key.clone() else { return };
        match self.svc.forge(&key) {
            Ok(saved) => self.server_form.saved = saved,
            Err(e) => return self.error(e.to_string(), cx),
        }
        let form = &mut self.server_form;
        form.seq += 1;
        (form.testing, form.test) = (false, None);
        let s = form.saved.clone();
        for (input, text) in
            [(&form.host, s.host), (&form.path, s.path), (&form.remote, s.remote), (&form.branch, s.branch_template)]
        {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
        }
    }

    /// `true` when a text of the page is not saved.
    pub(super) fn server_has_changes(&self, cx: &gpui::App) -> bool {
        let (form, s) = (&self.server_form, &self.server_form.saved);
        differs(&form.host, &s.host, cx)
            || differs(&form.path, &s.path, cx)
            || differs(&form.remote, &s.remote, cx)
            || differs(&form.branch, &s.branch_template, cx)
    }

    /// Saves the page with one change. The text fields go too, so a choice uses the text that the user sees.
    /// `false` when the save fails.
    fn save_server(
        &mut self,
        change: impl FnOnce(&mut ForgeSettings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = self.project_edit_key.clone() else { return false };
        let form = &self.server_form;
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let mut new = form.saved.clone();
        (new.host, new.path) = (text(&form.host), text(&form.path));
        (new.remote, new.branch_template) = (text(&form.remote), text(&form.branch));
        new.kind = new.kind.or_else(|| ForgeKind::of_host(&new.host));
        change(&mut new);
        let changed = new != form.saved;
        let saved = self.write(cx, |svc| svc.set_forge(&Actor::Human, &key, new));
        if saved {
            self.refresh_server_inputs(window, cx);
            self.reload_requests();
            if changed {
                self.notice("Saved", cx);
            }
        }
        cx.notify();
        saved
    }

    fn test_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_server(|_| {}, window, cx) {
            return;
        }
        let form = &mut self.server_form;
        form.seq += 1;
        (form.testing, form.test) = (true, None);
        let (seq, settings) = (form.seq, form.saved.clone());
        let work = cx.background_executor().spawn(async move { Client::new(&settings)?.test() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let form = &mut this.server_form;
                if form.seq != seq {
                    return;
                }
                form.testing = false;
                form.test = Some(match result {
                    Ok(c) if c.can_push => Ok(format!("Connected as {} to {}.", c.user, c.path)),
                    Ok(c) => Err(format!("Connected as {}, but this user cannot push to {}.", c.user, c.path)),
                    Err(e) => Err(e.to_string()),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_server_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.server_form;
        let s = &form.saved;
        let pick = |id: &'static str, options: Vec<Choice>, cx: &mut Context<Self>| {
            h_flex().gap_1p5().children(options.into_iter().enumerate().map(|(i, (label, on, set))| {
                choice((id, i), label, on)
                    .on_click(cx.listener(move |this, _, window, cx| _ = this.save_server(set, window, cx)))
            }))
        };
        let kind = pick(
            "server-kind",
            vec![
                ("GitHub", s.kind == Some(ForgeKind::GitHub), |s| s.kind = Some(ForgeKind::GitHub)),
                ("GitLab", s.kind == Some(ForgeKind::GitLab), |s| s.kind = Some(ForgeKind::GitLab)),
            ],
            cx,
        );
        let field = |label: &'static str, input: &Entity<InputState>, cx: &mut Context<Self>| {
            div().flex_1().child(setting_block(label, None, Input::new(input).small(), cx))
        };
        let result = match &form.test {
            _ if form.testing => Some((cx.theme().muted_foreground, "Connecting…".to_string())),
            Some(Ok(text)) => Some((theme::text_color(theme::hex(theme::GREEN), cx), text.clone())),
            Some(Err(e)) => Some((cx.theme().danger, e.clone())),
            None => None,
        };
        let buttons = h_flex()
            .py_2()
            .gap_2()
            .child(
                Button::new("server-save")
                    .label("Save")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| _ = this.save_server(|_| {}, window, cx))),
            )
            .child(
                Button::new("server-test")
                    .label("Save and test the connection")
                    .outline()
                    .small()
                    .disabled(form.testing)
                    .on_click(cx.listener(|this, _, window, cx| this.test_server(window, cx))),
            )
            .children(result.map(|(color, text)| div().flex_1().min_w_0().text_xs().text_color(color).child(text)))
            .into_any_element();
        let login = "Kartaro uses the login of the official CLI: `gh auth login` or `glab auth login --hostname <host>`. \
                     It saves no token.";
        let server = [
            hint(login, cx),
            setting_row("Kind", None, kind, cx),
            h_flex()
                .gap_4()
                .child(field("Host", &form.host, cx))
                .child(field("Path of the repository", &form.path, cx))
                .into_any_element(),
            buttons,
        ];

        let on_server = s.delivery == Delivery::Request;
        let short = s.short_name();
        let delivery = pick(
            "server-delivery",
            vec![
                ("Local merge", !on_server, |s| s.delivery = Delivery::Local),
                ("Pull or merge request", on_server, |s| s.delivery = Delivery::Request),
            ],
            cx,
        );
        let mut merge = vec![setting_block(
            "Approved code",
            Some("With a request, only you push, also in an automatic project. The merge queue is not used."),
            delivery,
            cx,
        )];
        if on_server {
            let on_open = pick(
                "server-open",
                vec![
                    ("Stays in Review", s.on_open == OnOpen::Review, |s| s.on_open = OnOpen::Review),
                    ("Goes to Done", s.on_open == OnOpen::Done, |s| s.on_open = OnOpen::Done),
                ],
                cx,
            );
            let on_problem = pick(
                "server-problem",
                vec![
                    ("Tell me", s.on_problem == OnProblem::Ask, |s| s.on_problem = OnProblem::Ask),
                    ("Send to the agent", s.on_problem == OnProblem::Agent, |s| s.on_problem = OnProblem::Agent),
                ],
                cx,
            );
            let switch = |id: &'static str, on: bool, set: fn(&mut ForgeSettings, bool), cx: &mut Context<Self>| {
                Switch::new(id).checked(on).on_click(cx.listener(move |this, on: &bool, window, cx| {
                    let on = *on;
                    this.save_server(|s| set(s, on), window, cx);
                }))
            };
            merge.push(setting_block(
                "The card after you open the request",
                Some("In both cases, the cards that wait for it start after the merge."),
                on_open,
                cx,
            ));
            merge.push(setting_block(
                "The CI fails, or a person asks for changes",
                Some("The agent gets only the comments of the people who can push. You push its new commits."),
                on_problem,
                cx,
            ));
            merge.push(
                v_flex()
                    .child(h_flex().gap_4().child(field("Git remote", &form.remote, cx)).child(field(
                        "Branch on the server",
                        &form.branch,
                        cx,
                    )))
                    .child(hint("The branch name can have {key} and must have {number}. Save changes above.", cx))
                    .into_any_element(),
            );
            merge.push(setting_row(
                format!("Open each {short} as a draft"),
                None,
                switch("server-draft", s.draft, |s, on| s.draft = on, cx),
                cx,
            ));
            if s.kind == Some(ForgeKind::GitLab) {
                merge.push(setting_row(
                    "Squash the commits",
                    None,
                    switch("server-squash", s.squash, |s, on| s.squash = on, cx),
                    cx,
                ));
                merge.push(setting_row(
                    "Delete the branch after the merge",
                    None,
                    switch("server-delete", s.delete_branch, |s, on| s.delete_branch = on, cx),
                    cx,
                ));
            }
        }
        page([
            settings_group(Icon::new(Lucide::Server), "Server", rows(server, cx), cx),
            settings_group(Icon::new(Lucide::GitPullRequest), "Merge", rows(merge, cx), cx),
        ])
    }
}
