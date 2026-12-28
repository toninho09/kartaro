//! The page Budget of the project settings (P-55, P-57, G-124).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::budget::{self, Limit};

use super::{SettingsPage, hint, page, rows, settings_group};
use crate::app::KartaroApp;
use crate::theme::px;

impl KartaroApp {
    pub(super) fn render_budget_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = budget::NOTE;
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
            Ok(value) => value == saved || self.change_workflow(|wf| *limit.field(wf) = value, cx),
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
