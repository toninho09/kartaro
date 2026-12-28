//! "While you were away" (P-68): the time with no use of the board, and what happened in it.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, MouseMoveEvent, ScrollEvent, SharedString, canvas, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::away::{self, Away, ITEMS_SHOWN, TITLE};
use kartaro_core::{DigestItem, Status, age, db, now};

use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

impl KartaroApp {
    /// Reads the last use of the board. The start of the app is a use.
    pub(super) fn start_away(&mut self, write: bool, cx: &mut Context<Self>) {
        self.away = Away::open(&db::home_dir(), write);
        self.board_used(cx);
        self.away.reload(&self.svc);
    }

    /// A key or the mouse in the main window.
    pub(super) fn board_used(&mut self, cx: &mut Context<Self>) {
        // A use of an extra window is a use of the board.
        if let Some(main) = self.main_app() {
            return main.update(cx, |main, cx| main.board_used(cx));
        }
        if self.away.used(&self.svc, now()) {
            cx.notify();
        }
    }

    fn dismiss_away(&mut self, cx: &mut Context<Self>) {
        self.away.dismiss();
        cx.notify();
    }

    /// An element with no size that sees each move of the mouse in the window, also over a dialog.
    pub(super) fn use_sensor(cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let wheel = weak.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = weak.update(cx, |this, cx| this.board_used(cx));
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = wheel.update(cx, |this, cx| this.board_used(cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// `true` when the view shows the full digest.
    fn shows_digest(&self) -> bool {
        self.scope == Some(Scope::Inbox) && self.current.is_none()
    }

    /// The line above a view that opens the digest.
    pub(super) fn render_away_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The digest is of all the projects, so only "Waiting for me" of all projects shows it (G-159).
        if self.shows_digest() || self.scope == Some(Scope::Guide) {
            return None;
        }
        let text = away::line(self.away.digest()?.0);
        let accent = theme::hex(theme::ACCENT);
        let line = h_flex()
            .flex_none()
            .mx_3()
            .mt_2()
            .px_3()
            .py_1()
            .gap_2()
            .rounded(cx.theme().radius)
            .bg(accent.opacity(0.1))
            .text_sm()
            .child(Icon::new(Lucide::Clock).xsmall().text_color(accent))
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(Button::new("away-show").label("Show").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| {
                this.open_all_projects(cx);
            })))
            .child(dismiss_button("away-line-dismiss", cx));
        Some(line.into_any_element())
    }

    /// The digest at the top of "Waiting for me" of all projects.
    pub(super) fn render_away(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shows_digest() {
            return None;
        }
        let (digest, from, to) = self.away.digest()?;
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .gap_2()
            .child(Icon::new(Lucide::Clock).small().text_color(theme::hex(theme::ACCENT)))
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(TITLE))
            .child(div().flex_1().text_xs().text_color(muted).child(age(from, to)))
            .child(dismiss_button("away-dismiss", cx));
        let failed = Icon::new(Lucide::TriangleAlert).text_color(cx.theme().danger);
        let groups =
            [("Finished", theme::status_icon(Status::Done, cx), &digest.finished), ("Failed", failed, &digest.failed)];
        let mut body = v_flex().gap_3().px_4().py_3().child(header);
        for (name, icon, items) in groups {
            body = body.children(self.away_group(name, icon, items, cx));
        }
        if let Some(text) = digest.spent.text() {
            let row = h_flex().gap_2().text_sm().child(Icon::new(Lucide::Coins).xsmall().text_color(muted));
            body = body.child(row.child(div().min_w_0().truncate().child(format!("Agents: {text}"))));
        }
        body = body.children(self.away_group(
            "Ready for review",
            theme::status_icon(Status::Review, cx),
            &digest.review,
            cx,
        ));
        let theme = cx.theme();
        let card = div()
            .flex_none()
            .w_full()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::card_shadow(cx))
            .child(body);
        Some(card.into_any_element())
    }

    fn away_group(
        &self,
        name: &'static str,
        icon: Icon,
        items: &[DigestItem],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if items.is_empty() {
            return None;
        }
        let (muted, hover) = (cx.theme().muted_foreground, cx.theme().muted);
        let title = h_flex()
            .gap_2()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(icon.xsmall())
            .child(format!("{name} ({})", items.len()));
        let rows = items.iter().take(ITEMS_SHOWN).enumerate().map(|(i, item)| {
            let row = h_flex()
                .id(SharedString::from(format!("away-{name}-{i}")))
                .gap_2()
                .pl_6()
                .rounded(cx.theme().radius)
                .text_sm()
                .children(item.reference.clone().map(|r| div().flex_none().text_color(muted).child(r)))
                .child(div().flex_1().min_w_0().truncate().child(kartaro_app::text::plain_title(&item.title)))
                .when(!item.detail.is_empty(), |d| {
                    let detail = away::detail(item).to_string();
                    d.child(div().max_w(px(300.)).text_xs().text_color(muted).truncate().child(detail))
                });
            match item.reference.clone() {
                Some(reference) => row
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.open_reference(&reference, window, cx);
                    }))
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });
        let rows: Vec<_> = rows.collect();
        let more = away::more(items).map(|text| div().pl_6().text_xs().text_color(muted).child(text));
        Some(v_flex().gap_1().child(title).children(rows).children(more).into_any_element())
    }
}

fn dismiss_button(id: &'static str, cx: &mut Context<KartaroApp>) -> Button {
    Button::new(id).label("Dismiss").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.dismiss_away(cx)))
}
