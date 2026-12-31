//! The page Sandbox of a project (A-38). Only a human changes the sandbox of a project.
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::sandbox::SECRETS;
use kartaro_core::{Actor, SandboxChange, config, db, platform};

use super::{hint, page, rows, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme::px;

/// The list that a field adds a path or a program to.
#[derive(Clone, Copy)]
enum PathList {
    Writable,
    Hidden,
    Blocked,
}

pub(in crate::app) struct SandboxForm {
    write: Entity<InputState>,
    hide: Entity<InputState>,
    block: Entity<InputState>,
    /// The result of the test of this computer. `None`: the test runs.
    ready: Option<Result<(), String>>,
}

impl SandboxForm {
    pub(in crate::app) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let write = cx.new(|cx| InputState::new(window, cx).placeholder("~/folder"));
        let hide = cx.new(|cx| InputState::new(window, cx).placeholder("~/folder or file"));
        let block = cx.new(|cx| InputState::new(window, cx).placeholder("docker or /path/to/program"));
        for (input, list) in [(&write, PathList::Writable), (&hide, PathList::Hidden), (&block, PathList::Blocked)] {
            cx.subscribe_in(input, window, move |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.add_sandbox_path(list, window, cx),
                _ => {}
            })
            .detach();
        }
        Self { write, hide, block, ready: None }
    }
}

impl KartaroApp {
    /// Empties the fields and tests the computer again, when the settings of a project open. The test starts
    /// a process, so it does not run in the render.
    pub(in crate::app) fn refresh_sandbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project_edit_key.is_none() {
            return;
        }
        let form = &self.sandbox_form;
        for input in [form.write.clone(), form.hide.clone(), form.block.clone()] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.sandbox_form.ready = None;
        let test = cx.background_spawn(async { platform::sandbox_ready() });
        cx.spawn(async move |this, cx| {
            let ready = test.await;
            let _ = this.update(cx, |this, cx| {
                this.sandbox_form.ready = Some(ready);
                cx.notify();
            });
        })
        .detach();
    }

    /// `true` when a path in a field is not in its list.
    pub(super) fn sandbox_has_changes(&self, cx: &gpui::App) -> bool {
        let form = &self.sandbox_form;
        [&form.write, &form.hide, &form.block].iter().any(|i| !i.read(cx).value().trim().is_empty())
    }

    fn change_sandbox(&mut self, change: SandboxChange, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return false };
        self.write(cx, |svc| svc.set_sandbox(&Actor::Human, &key, &change))
    }

    fn add_sandbox_path(&mut self, list: PathList, window: &mut Window, cx: &mut Context<Self>) {
        let input = match list {
            PathList::Writable => self.sandbox_form.write.clone(),
            PathList::Hidden => self.sandbox_form.hide.clone(),
            PathList::Blocked => self.sandbox_form.block.clone(),
        };
        let path = input.read(cx).value().trim().to_string();
        if path.is_empty() {
            return;
        }
        let change = match list {
            PathList::Writable => SandboxChange { write: vec![path], ..Default::default() },
            PathList::Hidden => SandboxChange { hide: vec![path], ..Default::default() },
            PathList::Blocked => SandboxChange { block: vec![path], ..Default::default() },
        };
        if self.change_sandbox(change, cx) {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    /// `true` while an agent of the project `key` works.
    fn project_has_agents(&self, key: &str, cx: &gpui::App) -> bool {
        let prefix = format!("{key}#");
        self.svc.working_projects().or_log("read.working_projects").is_some_and(|keys| keys.iter().any(|k| k == key))
            || self
                .svc
                .agents_at_work()
                .or_log("read.agents_at_work")
                .is_some_and(|list| list.iter().any(|(_, reference)| reference.starts_with(&prefix)))
            || self.schedules.runs.iter().any(|r| r.project == key && r.state.active())
            || self.terminals.iter().map(|t| t.read(cx)).any(|t| t.running() && t.project.as_deref() == Some(key))
            || self.talks.iter().map(|t| t.read(cx)).any(|t| t.session.project == key && t.session.running)
    }

    // The human sets the isolation of the project and sees what it permits.
    pub(super) fn render_sandbox_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let (key, sandbox) = (p.key.clone(), p.sandbox.clone());
        let muted = cx.theme().muted_foreground;
        let (warning, danger) = (cx.theme().warning, cx.theme().danger);
        let notice = |text: String, color, cx: &gpui::App| {
            h_flex()
                .gap_2()
                .py_2()
                .items_start()
                .text_sm()
                .child(Icon::new(IconName::TriangleAlert).small().text_color(color))
                .child(div().flex_1().min_w_0().text_color(cx.theme().foreground).child(text))
                .into_any_element()
        };

        let ready = &self.sandbox_form.ready;
        // With no sandbox, the option can only go off: an agent does not start with it on.
        let switch = Switch::new("sandbox-on")
            .checked(sandbox.on)
            .disabled(!sandbox.on && !matches!(ready, Some(Ok(()))))
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.change_sandbox(SandboxChange { on: Some(*on), ..Default::default() }, cx);
            }));
        let mut main = vec![setting_row(
            "Run the agents in a sandbox",
            Some(
                "An agent writes only in its folders and does not see the secrets or the board. The network stays \
                 open. It reads the rest of your home, and it can change the other local branches.",
            ),
            switch,
            cx,
        )];
        if let Some(Err(why)) = ready {
            let effect = if sandbox.on { " The agents of this project do not start." } else { "" };
            main.push(notice(format!("The sandbox is not available: {why}.{effect}"), danger, cx));
        }
        let default = config::load(&db::home_dir()).or_log("read.config").map(|c| c.default_agent());
        let open_bus = default.filter(|_| sandbox.on).and_then(|agent| {
            self.svc.keyring_agents(&key, &agent).or_log("read.keyring_agents").filter(|list| !list.is_empty())
        });
        if let Some(agents) = open_bus {
            let text = format!(
                "This project uses {}. To log in, it gets the session D-Bus, so in the sandbox it can still run \
                 commands outside, for example with systemd.",
                agents.join(", ")
            );
            main.push(notice(text, warning, cx));
        }
        if self.project_has_agents(&key, cx) {
            main.push(hint("Agents of this project work now. A change applies only to their next start.", cx));
        }

        let mut writable = vec![hint(
            "The agents can always write in their run folder, the git folder, the state of their CLI and the caches.",
            cx,
        )];
        writable.extend(sandbox.writable.iter().enumerate().map(|(i, path)| {
            let change = SandboxChange { no_write: vec![path.clone()], ..Default::default() };
            self.path_row(("sandbox-writable", i), path.clone().into(), change, cx)
        }));
        writable.push(self.path_field(PathList::Writable, cx));

        let mut hidden: Vec<AnyElement> = SECRETS
            .iter()
            .enumerate()
            .map(|(i, secret)| {
                let path = format!("~/{secret}");
                let on = !sandbox.allowed.contains(&path);
                let name = path.clone();
                let switch = Switch::new(("sandbox-secret", i)).checked(on).on_click(cx.listener(
                    move |this, hide: &bool, _, cx| {
                        let list = vec![name.clone()];
                        let change = match hide {
                            true => SandboxChange { hide: list, ..Default::default() },
                            false => SandboxChange { unhide: list, ..Default::default() },
                        };
                        this.change_sandbox(change, cx);
                    },
                ));
                h_flex().py_1().text_sm().child(div().flex_1().child(path)).child(switch).into_any_element()
            })
            .collect();
        hidden.insert(
            0,
            div()
                .py_2()
                .text_xs()
                .text_color(muted)
                .child("The agents cannot read these paths. Set a default path to off to let them read it.")
                .into_any_element(),
        );
        hidden.extend(sandbox.hidden.iter().enumerate().map(|(i, path)| {
            let change = SandboxChange { unhide: vec![path.clone()], ..Default::default() };
            self.path_row(("sandbox-hidden", i), path.clone().into(), change, cx)
        }));
        hidden.push(self.path_field(PathList::Hidden, cx));

        let mut blocked = vec![hint(
            "The agents cannot run these programs. Give a name in PATH or a path. A copy of the program in another \
             folder still runs.",
            cx,
        )];
        blocked.extend(sandbox.blocked.iter().enumerate().map(|(i, program)| {
            let change = SandboxChange { unblock: vec![program.clone()], ..Default::default() };
            self.path_row(("sandbox-blocked", i), program.clone().into(), change, cx)
        }));
        blocked.push(self.path_field(PathList::Blocked, cx));

        page([
            settings_group(Icon::new(Lucide::Shield), "Sandbox", rows(main, cx), cx),
            settings_group(Icon::new(IconName::Folder), "Extra writable folders", rows(writable, cx), cx),
            settings_group(Icon::new(Lucide::EyeOff), "Hidden secrets", rows(hidden, cx), cx),
            settings_group(Icon::new(Lucide::Ban), "Blocked commands", rows(blocked, cx), cx),
        ])
    }

    /// A path of a list, with the button that removes it.
    fn path_row(
        &self,
        id: (&'static str, usize),
        path: SharedString,
        change: SandboxChange,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remove = Button::new(id).icon(IconName::Close).ghost().xsmall().tooltip("Remove").on_click(cx.listener(
            move |this, _, _, cx| {
                this.change_sandbox(change.clone(), cx);
            },
        ));
        h_flex().py_1().gap_2().text_sm().child(div().flex_1().min_w_0().child(path)).child(remove).into_any_element()
    }

    fn path_field(&self, list: PathList, cx: &mut Context<Self>) -> AnyElement {
        let (id, input) = match list {
            PathList::Writable => ("sandbox-add-writable", &self.sandbox_form.write),
            PathList::Hidden => ("sandbox-add-hidden", &self.sandbox_form.hide),
            PathList::Blocked => ("sandbox-add-blocked", &self.sandbox_form.block),
        };
        let add = Button::new(id)
            .label("Add")
            .outline()
            .small()
            .w(px(64.))
            .on_click(cx.listener(move |this, _, window, cx| this.add_sandbox_path(list, window, cx)));
        h_flex().py_2().gap_2().child(div().flex_1().child(Input::new(input))).child(add).into_any_element()
    }
}
