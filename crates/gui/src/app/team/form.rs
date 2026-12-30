//! The form of a member (P-136) and its archive.
//! Doc: docs/gui/agents/team.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, AgentChoice, MemberDraft, MemberUses, RuleKind};

use crate::app::settings::{hint, setting_block, settings_group};
use crate::app::{AgentMenu, AgentPicker, KartaroApp};
use crate::theme;

/// The uses of a kind that the dialog "Archive" names. It counts the other ones.
const USES_SHOWN: usize = 8;

pub(super) struct MemberForm {
    /// The open form: `Some(None)` is a new member.
    pub(super) editing: Option<Option<i64>>,
    /// The values of the form when it opened, to find a text that is not saved.
    start: MemberDraft,
    name: Entity<InputState>,
    use_for: Entity<InputState>,
    picker: Entity<AgentPicker>,
    /// The reserve agent (P-145).
    reserve_picker: Entity<AgentPicker>,
    guideline: Entity<TextareaState>,
    /// The error of the last save.
    error: Option<String>,
}

impl MemberForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let input = |placeholder, window: &mut Window, cx: &mut Context<KartaroApp>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        Self {
            editing: None,
            start: MemberDraft::default(),
            name: input("For example: Ana", window, cx),
            use_for: input("For example: changes in the database", window, cx),
            picker: AgentPicker::new(AgentMenu::Agents, window, cx),
            reserve_picker: AgentPicker::new(AgentMenu::OrEmpty("None: use the one of the project"), window, cx),
            guideline: cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(4, 12).placeholder("How this member works, and what to avoid.")
            }),
            error: None,
        }
    }

    /// `true` when the open form has a change that is not saved.
    pub(super) fn has_changes(&self, cx: &gpui::App) -> bool {
        self.editing.is_some() && self.draft(cx) != self.start
    }

    fn draft(&self, cx: &gpui::App) -> MemberDraft {
        MemberDraft {
            name: self.name.read(cx).value().trim().to_string(),
            use_for: self.use_for.read(cx).value().trim().to_string(),
            choice: self.picker.read(cx).choice.clone(),
            reserve: self.reserve_picker.read(cx).choice.clone(),
            guideline: self.guideline.read(cx).value().trim().to_string(),
        }
    }
}

/// `a, b and 3 more`.
fn names(items: &[String]) -> String {
    let shown = items.iter().take(USES_SHOWN).cloned().collect::<Vec<_>>().join(", ");
    match items.len().saturating_sub(USES_SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// What the dialog "Archive" says about the uses of a member. `routes` has the tag or priority of each
/// rule of "Agents by card".
fn uses_text(uses: &MemberUses, routes: &[String]) -> String {
    let rules: Vec<String> = uses
        .rules
        .iter()
        .map(|kind| match kind {
            RuleKind::Work => "Work".into(),
            RuleKind::Review => "Reviewer".into(),
            RuleKind::Changes => "Changes".into(),
        })
        .collect();
    let schedules: Vec<String> = uses.schedules.iter().map(|(_, name)| name.clone()).collect();
    let kinds = [
        ("Cards", &uses.cards[..]),
        ("Workflow rules", &rules),
        ("Agents by card (the rule is removed)", routes),
        ("Reviewers", &uses.reviewers),
        ("Schedules", &schedules),
    ];
    let lines: Vec<String> = kinds
        .iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(label, items)| format!("{label}: {}.", names(items)))
        .collect();
    let notes = "Its notes and its history stay, and you can restore it.";
    let running = match uses.running.as_slice() {
        [] => String::new(),
        cards => format!("An agent of this member runs now on {}. It continues until its end.\n", names(cards)),
    };
    if lines.is_empty() && running.is_empty() {
        format!("Nothing uses this member. {notes}")
    } else if lines.is_empty() {
        format!("{running}{notes}")
    } else {
        // The list of the cards also has the cards where the member is only a reviewer.
        let reviews = if uses.cards.is_empty() {
            ""
        } else {
            "A card that has the member as reviewer ignores the member until you restore it.\n"
        };
        format!("{running}These uses go back to the default agent:\n{}\n{reviews}{notes}", lines.join("\n"))
    }
}

impl KartaroApp {
    /// Opens the form of the member `id`, or of a new member.
    pub(in crate::app) fn edit_member(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let member = id.and_then(|id| self.team.members.iter().find(|m| m.id == id));
        let start = match member {
            Some(m) => MemberDraft {
                name: m.name.clone(),
                use_for: m.use_for.clone(),
                choice: m.choice.clone(),
                reserve: m.reserve.clone(),
                guideline: m.guideline.clone(),
            },
            None => MemberDraft { choice: AgentChoice::of(self.config.default_agent()), ..Default::default() },
        };
        let form = &mut self.team.form;
        form.name.update(cx, |s, cx| {
            s.set_value(start.name.clone(), window, cx);
            s.focus(window, cx);
        });
        form.use_for.update(cx, |s, cx| s.set_value(start.use_for.clone(), window, cx));
        form.guideline.update(cx, |s, cx| s.set_value(start.guideline.clone(), window, cx));
        form.picker.update(cx, |p, cx| p.sync(&start.choice, None, Some(&key), cx));
        form.reserve_picker.update(cx, |p, cx| p.sync(&start.reserve, None, Some(&key), cx));
        form.start = start;
        form.editing = Some(id);
        form.error = None;
        cx.notify();
    }

    fn save_member(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let Some(id) = self.team.form.editing else { return };
        let draft = self.team.form.draft(cx);
        let saved = self.try_write(cx, |svc| match id {
            Some(id) => svc.update_member(&Actor::Human, id, draft),
            None => svc.create_member(&Actor::Human, &key, draft).map(drop),
        });
        match saved {
            Ok(()) => {
                self.team.form.editing = None;
            }
            Err(e) => self.team.form.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// Shows the uses of the member and archives it when the user confirms.
    pub(in crate::app) fn ask_archive_member(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(member) = self.team.members.iter().find(|m| m.id == id) else { return };
        let (heading, key) = (format!("Archive {}?", member.name), member.project.clone());
        let uses = match self.svc.member_uses(id) {
            Ok(uses) => uses,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let workflow = self.svc.workflow(&key).or_log("read.workflow").unwrap_or_default();
        let routes: Vec<String> = uses
            .routes
            .iter()
            .filter_map(|i| workflow.routes.get(*i))
            .map(|route| match (route.tag.is_empty(), route.priority) {
                (false, Some(p)) => format!("tag {} P{p}", route.tag),
                (false, None) => format!("tag {}", route.tag),
                (true, Some(p)) => format!("P{p}"),
                (true, None) => "all cards".into(),
            })
            .collect();
        let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.write(cx, |svc| svc.archive_member(&Actor::Human, id));
            cx.notify();
        };
        self.ask_delete(heading, uses_text(&uses, &routes), "Archive", run, window, cx);
    }

    pub(super) fn member_agent_text(&self, choice: &AgentChoice) -> String {
        let or = |value: &str, default: &str| if value.is_empty() { default.to_string() } else { value.to_string() };
        let model = or(&choice.model, "default model");
        let effort = match choice.effort.as_str() {
            "" => "default effort".to_string(),
            effort => format!("effort {effort}"),
        };
        format!("{} · {model} · {effort}", self.choice_label(choice))
    }

    pub(super) fn member_form(&self, new: bool, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.team.form;
        let save = Button::new("member-save").label(if new { "Create" } else { "Save" }).primary().small();
        let save = save.on_click(cx.listener(|this, _, _, cx| this.save_member(cx)));
        let cancel = Button::new("member-cancel").label("Cancel").outline().small();
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.team.form.editing = None;
            cx.notify();
        }));
        let error = form.error.clone().map(|error| {
            h_flex()
                .gap_2()
                .py_1()
                .text_xs()
                .child(Icon::new(IconName::TriangleAlert).xsmall().text_color(theme::question_color()))
                .child(div().flex_1().min_w_0().child(error))
        });
        let fields = v_flex()
            .child(setting_block("Name", None, Input::new(&form.name).small(), cx))
            .child(setting_block(
                "When to use",
                Some("The planner reads this to suggest the member for a card."),
                Input::new(&form.use_for).small(),
                cx,
            ))
            .child(setting_block("Agent", None, form.picker.clone(), cx))
            .child(setting_block(
                "Reserve agent",
                Some(
                    "Continues the work when the agent is at its usage limit. If it cannot start, the reserve agent of \
                     the project does.",
                ),
                form.reserve_picker.clone(),
                cx,
            ))
            .child(setting_block(
                "Guideline",
                Some("The member gets this text when a conversation starts."),
                Textarea::new(&form.guideline),
                cx,
            ))
            .child(hint("Changes apply to the next new conversations.", cx))
            .children(error)
            .child(h_flex().py_2().gap_2().justify_end().child(cancel).child(save));
        let title = if new { "New member" } else { "Edit member" };
        settings_group(Icon::new(Lucide::Users), title, fields, cx)
    }
}
