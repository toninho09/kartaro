//! The names of the members of the teams (P-138).

use std::collections::{HashMap, HashSet};

use gpui::prelude::*;
use gpui::{AnyElement, Div, SharedString, div};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{AgentChoice, Member, Task, Workflow};

use super::board::pill;
use super::{KartaroApp, tooltip_text};
use crate::theme;
use crate::theme::px;

/// A short warning with its icon.
pub(super) fn warning_line(text: String) -> Div {
    h_flex()
        .gap_2()
        .text_xs()
        .child(Icon::new(IconName::TriangleAlert).xsmall().text_color(theme::question_color()))
        .child(div().min_w_0().child(text))
}

impl KartaroApp {
    /// Reads the members of all the projects and the ones that review. The renders run no SQL (G-67).
    pub(super) fn reload_members(&mut self) {
        let Some(members) = self.svc.all_members().or_log("read.members") else { return };
        let projects: HashSet<&str> = members.iter().map(|m| m.project.as_str()).collect();
        let workflows: HashMap<&str, Workflow> = projects
            .into_iter()
            .filter_map(|key| Some((key, self.svc.workflow(key).or_log("read.workflow")?)))
            .collect();
        let reviews = |m: &&Member| workflows.get(m.project.as_str()).is_some_and(|wf| wf.reviews(m.id));
        self.reviewing = members.iter().filter(reviews).map(|m| m.id).collect();
        self.members = members;
    }

    /// A member, active or archived.
    pub(super) fn member_of(&self, id: i64) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    /// The member `id`, when it is not archived.
    pub(super) fn active_member(&self, id: Option<i64>) -> Option<&Member> {
        self.member_of(id?).filter(|m| m.archived_at.is_none())
    }

    /// The members that a picker of the project offers.
    pub(super) fn team_of(&self, project: &str) -> Vec<&Member> {
        self.members.iter().filter(|m| m.project == project && m.archived_at.is_none()).collect()
    }

    /// The name of an agent in the UI. `bin` is the CLI that works; with the reserve agent, it is not the CLI
    /// of the member. For example `Ana · Claude Code`.
    pub(super) fn agent_name(&self, bin: &str, member: Option<i64>) -> String {
        match member.and_then(|id| self.member_of(id)) {
            Some(member) => {
                let bin = if bin.is_empty() { &member.choice.agent } else { bin };
                format!("{} · {}", member.name, self.agent_label(bin))
            }
            None => self.agent_label(bin),
        }
    }

    /// The name of the member and the name of the CLI that works, for a place that shows them apart.
    pub(super) fn member_label(&self, bin: &str, member: Option<i64>) -> Option<(String, String)> {
        let member = self.member_of(member?)?;
        let bin = if bin.is_empty() { &member.choice.agent } else { bin };
        Some((member.name.clone(), self.agent_label(bin)))
    }

    /// The mark of the member of a card: the member of its run, else the member of the card. The tooltip has
    /// the CLI that works.
    pub(super) fn member_mark(&self, t: &Task, base: &str, cx: &gpui::App) -> Option<AnyElement> {
        let run = self.board_runs.get(&t.id).filter(|r| r.choice.member.is_some());
        let (bin, member) = match run {
            Some(run) => (run.choice.agent.as_str(), run.choice.member),
            None => ("", t.agent.as_ref().and_then(|choice| choice.member)),
        };
        let (name, cli) = self.member_label(bin, member)?;
        let tooltip = format!("{name} · {cli}");
        let chip = pill(name.into(), cx.theme().muted_foreground, cx).max_w(px(96.));
        let id = SharedString::from(format!("card-member-{base}"));
        Some(chip.id(id).tooltip(tooltip_text(tooltip)).into_any_element())
    }

    /// The choice with the preset of its member (P-132), from the members that the GUI has.
    pub(super) fn member_preset(&self, choice: &AgentChoice) -> AgentChoice {
        match choice.member.and_then(|id| self.member_of(id)) {
            Some(member) if choice.agent.is_empty() => AgentChoice { member: choice.member, ..member.choice.clone() },
            _ => choice.clone(),
        }
    }

    /// The warning for members that review and also do the work. `None`: no member does.
    pub(super) fn self_review_text(&self, members: &[i64]) -> Option<String> {
        let names: Vec<&str> = members.iter().filter_map(|id| self.member_of(*id)).map(|m| m.name.as_str()).collect();
        (!names.is_empty()).then(|| format!("{} can review their own work.", names.join(" and ")))
    }
}
