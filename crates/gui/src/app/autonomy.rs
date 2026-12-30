//! The choice of the autonomy of a project (P-84, G-152): in "New project" and on the page Workflow.
//! Doc: docs/business-rules/workflow/autonomy.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Autonomy, Workflow};

use super::KartaroApp;
use crate::theme;

pub(super) fn autonomy_name(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Off => "Off",
        Autonomy::Assisted => "Assisted",
        Autonomy::Automatic => "Automatic",
    }
}

fn autonomy_text(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Off => "No agent starts by itself. You can still run one on a card.",
        Autonomy::Assisted => "Agents write and review the code. You approve each card.",
        Autonomy::Automatic => "Agents write, review, approve and merge. Cards go to Done without you.",
    }
}

/// The three presets, one card for each: in a column, or in a row.
pub(super) fn autonomy_cards(
    current: Option<Autonomy>,
    column: bool,
    pick: fn(&mut KartaroApp, Autonomy, &mut Window, &mut Context<KartaroApp>),
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let accent = theme::hex(theme::ACCENT);
    let (border, muted, muted_fg, radius, background) = {
        let t = cx.theme();
        (t.border, t.muted, t.muted_foreground, t.radius_lg, t.background)
    };
    let cards = Autonomy::ALL.into_iter().enumerate().map(|(i, mode)| {
        let picked = current == Some(mode);
        let icon = match mode {
            Autonomy::Off => Lucide::User,
            Autonomy::Assisted => Lucide::Eye,
            Autonomy::Automatic => Lucide::Rocket,
        };
        let icon = Icon::new(icon).small().text_color(if picked { accent } else { muted_fg });
        let text = v_flex()
            .min_w_0()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(autonomy_name(mode)))
            .child(div().text_xs().text_color(muted_fg).child(autonomy_text(mode)));
        div()
            .id(("autonomy", i))
            .flex()
            .min_w_0()
            .map(|d| if column { d.gap_3().items_center().px_3().py_2() } else { d.flex_1().flex_col().gap_1().p_3() })
            .rounded(radius)
            .border_1()
            .cursor_pointer()
            .border_color(if picked { accent } else { border })
            .bg(if picked { accent.opacity(0.1) } else { background })
            .when(!picked, |d| d.hover(move |d| d.bg(muted)))
            .child(icon)
            .child(text)
            .on_click(cx.listener(move |this, _, window, cx| pick(this, mode, window, cx)))
    });
    let cards: Vec<_> = cards.collect();
    if column {
        v_flex().gap_2().children(cards).into_any_element()
    } else {
        h_flex().gap_2().items_stretch().children(cards).into_any_element()
    }
}

impl KartaroApp {
    /// The agents of `wf` that can stop to ask for a permission: the ones that Kartaro can permit, and the
    /// others.
    pub(super) fn asking_agents(&self, wf: &Workflow) -> (Vec<String>, Vec<String>) {
        let mut wf = wf.clone();
        for kind in kartaro_core::RuleKind::ALL {
            let choice = &mut wf.rule_mut(kind).choice;
            // A choice of a member has no agent until the core fills it (P-132).
            *choice = self.svc.expand_choice(choice.clone()).unwrap_or_else(|_| choice.clone());
        }
        self.config.asking_agents(&wf).into_iter().partition(|bin| self.config.can_skip_permissions(bin))
    }

    /// The names of agents, for example `Claude Code and Codex`.
    pub(super) fn agent_names(&self, bins: &[String]) -> String {
        bins.iter().map(|bin| self.agent_label(bin)).collect::<Vec<_>>().join(" and ")
    }

    /// Permits all the commands of `bins`, in all the projects (P-79).
    pub(super) fn skip_permissions_of(&mut self, bins: &[String], cx: &mut Context<Self>) {
        for bin in bins {
            self.config.set_skip_permissions(bin, true);
        }
        self.save_config(cx);
        cx.notify();
    }
}
