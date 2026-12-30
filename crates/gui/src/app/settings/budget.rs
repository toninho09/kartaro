//! The page Budget of the project settings (P-55, P-57, G-124).
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Workflow;

use super::{SettingsPage, hint, page, rows, settings_group};
use crate::app::KartaroApp;
use crate::theme::px;

/// A limit that the user types (P-55, P-57). An empty field is no limit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Limit {
    CardCost,
    CardTokens,
    DayCost,
    DayTokens,
    Minutes,
}

impl Limit {
    pub(super) const ALL: [Limit; 5] =
        [Limit::CardCost, Limit::CardTokens, Limit::DayCost, Limit::DayTokens, Limit::Minutes];

    fn field(self, wf: &mut Workflow) -> &mut i64 {
        match self {
            Limit::CardCost => &mut wf.card_cost_cents,
            Limit::CardTokens => &mut wf.card_tokens,
            Limit::DayCost => &mut wf.day_cost_cents,
            Limit::DayTokens => &mut wf.day_tokens,
            Limit::Minutes => &mut wf.max_minutes,
        }
    }

    /// The label and the text under the field.
    fn labels(self) -> (&'static str, &'static str) {
        let card = "For one card. Your move starts the count again.";
        let day = "For the project in one day, with your own agents.";
        match self {
            Limit::CardCost => ("Cost of a card ($)", card),
            Limit::CardTokens => ("Tokens of a card", card),
            Limit::DayCost => ("Cost of a day ($)", day),
            Limit::DayTokens => ("Tokens of a day", day),
            Limit::Minutes => (
                "Time of an agent (min)",
                "A headless agent stops after this time. The wait for your answer does not count.",
            ),
        }
    }

    /// The text of a saved value. It has the exact value, so a save without a change changes nothing.
    pub(in crate::app) fn text(self, n: i64) -> String {
        match self {
            _ if n == 0 => String::new(),
            Limit::CardCost | Limit::DayCost => format!("{}.{:02}", n / 100, n % 100),
            Limit::Minutes => n.to_string(),
            _ if n >= 1_000_000 && n % 100_000 == 0 => format!("{}M", n as f64 / 1e6),
            _ if n % 1_000 == 0 => format!("{}k", n / 1_000),
            _ => n.to_string(),
        }
    }

    /// Reads `0.25` or `0,25` dollars, `250k` or `1.5M` tokens, or minutes. Empty is 0.
    pub(in crate::app) fn parse(self, text: &str) -> Result<i64, &'static str> {
        let text = text.trim().to_lowercase().replace(',', ".");
        if text.is_empty() {
            return Ok(0);
        }
        let (number, digits, hint) = match self {
            Limit::CardCost | Limit::DayCost => {
                (text.trim_start_matches('$').trim(), 2, "Type dollars, for example 0.25.")
            }
            Limit::Minutes => (text.as_str(), 0, "Type the minutes, for example 45."),
            _ => {
                let hint = "Type the tokens, for example 250k or 1.5M.";
                match (text.strip_suffix('k'), text.strip_suffix('m')) {
                    (Some(n), _) => (n.trim(), 3, hint),
                    (_, Some(n)) => (n.trim(), 6, hint),
                    _ => (text.as_str(), 0, hint),
                }
            }
        };
        // The digits after the point fill the unit, so there is no rounding.
        let (whole, part) = number.split_once('.').unwrap_or((number, ""));
        let plain = |t: &str| t.chars().all(|c| c.is_ascii_digit());
        if part.len() > digits || !plain(whole) || !plain(part) || (whole.is_empty() && part.is_empty()) {
            return Err(hint);
        }
        format!("{whole}{part:0<digits$}").parse().map_err(|_| hint)
    }
}

impl KartaroApp {
    pub(super) fn render_budget_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = "At a limit, the agents at work continue and no new one starts. The cost is known when an agent \
                    ends. Codex, Antigravity CLI and Gemini CLI give only their tokens. Cursor CLI, Grok and a custom agent give nothing.";
        let fields = |limits: &[Limit], cx: &mut Context<Self>| {
            let fields: Vec<_> = limits.iter().map(|limit| self.limit_field(*limit, cx)).collect();
            h_flex().gap_4().py_3().items_start().children(fields).into_any_element()
        };
        let budget = [
            hint(text, cx),
            fields(&[Limit::CardCost, Limit::CardTokens], cx),
            fields(&[Limit::DayCost, Limit::DayTokens], cx),
        ];
        let time = [fields(&[Limit::Minutes], cx)];
        page([
            settings_group(Icon::new(Lucide::Wallet), "Budget", rows(budget, cx), cx),
            settings_group(Icon::new(Lucide::Clock), "Time", rows(time, cx), cx),
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Kartaro saves a field when you leave it.")
                .into_any_element(),
        ])
    }

    /// Saves the fields before another page shows.
    pub(super) fn save_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for limit in Limit::ALL {
            self.save_limit(limit, true, window, cx);
        }
    }

    /// Saves the fields before Settings, the window or the app closes.
    pub(in crate::app) fn save_open_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open && self.settings_page == SettingsPage::Budget {
            self.save_limits(window, cx);
        }
    }

    /// Puts the saved value of a limit in its field.
    pub(super) fn show_limit(&mut self, limit: Limit, window: &mut Window, cx: &mut Context<Self>) {
        let text = limit.text(*limit.field(&mut self.workflow_form.saved.clone()));
        self.workflow_form.limits[limit as usize].update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// Saves the text of a limit. When the user leaves the field, a wrong text goes back to the saved value.
    pub(super) fn save_limit(&mut self, limit: Limit, left: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.workflow_form.limits[limit as usize].read(cx).value().to_string();
        let saved = *limit.field(&mut self.workflow_form.saved.clone());
        let done = match limit.parse(&text) {
            Ok(value) => {
                let changed = value != saved;
                let done = !changed || self.change_workflow(|wf| *limit.field(wf) = value, cx);
                if done && changed {
                    self.notice("Saved", cx);
                }
                done
            }
            Err(hint) => {
                self.error(hint, cx);
                false
            }
        };
        if done || left {
            self.show_limit(limit, window, cx);
        }
    }

    fn limit_field(&self, limit: Limit, cx: &mut Context<Self>) -> AnyElement {
        let (label, text) = limit.labels();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .child(div().text_sm().child(label))
            .child(div().w(px(110.)).child(Input::new(&self.workflow_form.limits[limit as usize]).small()))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(text))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_has_cents_and_short_tokens() {
        let cases = [
            (Limit::CardCost, "0.25", 25),
            (Limit::CardCost, "$ 1,5", 150),
            (Limit::DayCost, ".05", 5),
            (Limit::DayCost, "12", 1200),
            (Limit::CardTokens, "250k", 250_000),
            (Limit::DayTokens, "1.5M", 1_500_000),
            (Limit::CardTokens, "1234", 1234),
            (Limit::Minutes, "45", 45),
            (Limit::Minutes, " ", 0),
        ];
        for (limit, text, value) in cases {
            assert_eq!(limit.parse(text), Ok(value), "{text}");
            // The saved text gives the same value again.
            assert_eq!(limit.parse(&limit.text(value)), Ok(value), "{text}");
        }
        assert_eq!(Limit::CardCost.text(25), "0.25");
        assert_eq!(Limit::DayTokens.text(1_500_000), "1.5M");
        for (limit, text) in [
            (Limit::CardCost, "0.255"),
            (Limit::CardCost, "1,000"),
            (Limit::CardCost, "-1"),
            (Limit::CardCost, "."),
            (Limit::CardTokens, "x"),
            (Limit::CardTokens, "k"),
            (Limit::Minutes, "1.5"),
            (Limit::DayTokens, "99999999999999999999"),
        ] {
            assert!(limit.parse(text).is_err(), "{text}");
        }
    }
}
