//! "While you were away" (P-68): the time with no use of the board, and what happened in it.
//! Doc: docs/gui/layout/look.md

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, MouseMoveEvent, ScrollEvent, SharedString, canvas, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Digest, DigestItem, Status, age, db, now};
use serde::{Deserialize, Serialize};

use super::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

/// No key and no mouse for this time (seconds) is an absence.
const AWAY_SECS: i64 = 30 * 60;
/// The time between two writes of the file.
const SAVE_SECS: i64 = 60;
/// The lines of one group of the digest.
const ITEMS_SHOWN: usize = 8;

/// `away.json` in the data folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct AwayTimes {
    /// The last use of the board. 0 = never.
    seen: i64,
    /// The absence whose digest is open: its start and its end.
    period: Option<(i64, i64)>,
}

impl AwayTimes {
    /// The human uses the board at `now`. `true` when an absence ended.
    fn seen(&mut self, now: i64) -> bool {
        let back = self.seen > 0 && now - self.seen >= AWAY_SECS;
        if back {
            // An absence before "Dismiss" makes the open digest longer.
            let start = self.period.map_or(self.seen, |(start, _)| start);
            self.period = Some((start, now));
        }
        self.seen = now;
        back
    }
}

#[derive(Default)]
pub(super) struct Away {
    times: AwayTimes,
    saved_at: i64,
    /// `None`: a screenshot does not write the file.
    file: Option<PathBuf>,
    digest: Digest,
}

impl Away {
    fn save(&mut self) {
        self.saved_at = self.times.seen;
        let Some(file) = &self.file else { return };
        if let Ok(text) = serde_json::to_string(&self.times)
            && let Err(e) = std::fs::write(file, text)
        {
            journal::warn("away.save", "", e.to_string());
        }
    }
}

impl KartaroApp {
    /// Reads the last use of the board. The start of the app is a use.
    pub(super) fn start_away(&mut self, write: bool, cx: &mut Context<Self>) {
        let file = db::home_dir().join("away.json");
        // No file, or a file that is not valid: no absence.
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        self.away.times = serde_json::from_str(&text).unwrap_or_default();
        self.away.file = write.then_some(file);
        self.board_used(cx);
        self.reload_away();
    }

    /// A key or the mouse in the main window.
    pub(super) fn board_used(&mut self, cx: &mut Context<Self>) {
        // A use of an extra window is a use of the board.
        if let Some(main) = self.main_app() {
            return main.update(cx, |main, cx| main.board_used(cx));
        }
        let now = now();
        if self.away.times.seen == now {
            return;
        }
        let back = self.away.times.seen(now);
        if back {
            // A period with nothing to show does not make the next one longer.
            if self.reload_away() && self.away.digest.is_empty() {
                self.away.times.period = None;
            }
            cx.notify();
        }
        if back || now - self.away.saved_at >= SAVE_SECS {
            self.away.save();
        }
    }

    /// Reads the digest again: a failure that is solved goes away. `false` on a read error.
    pub(super) fn reload_away(&mut self) -> bool {
        let Some((from, to)) = self.away.times.period else { return true };
        let Some(digest) = self.svc.digest(from, to).or_log("read.digest") else { return false };
        self.away.digest = digest;
        true
    }

    fn digest(&self) -> Option<(&Digest, i64, i64)> {
        let (from, to) = self.away.times.period?;
        (!self.away.digest.is_empty()).then_some((&self.away.digest, from, to))
    }

    fn dismiss_away(&mut self, cx: &mut Context<Self>) {
        self.away.times.period = None;
        self.away.digest = Digest::default();
        self.away.save();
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
        let text = format!("While you were away: {}", self.digest()?.0.text());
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
            .child(Button::new("away-show").label("Show").ghost().xsmall().on_click(cx.listener(
                |this, _, window, cx| {
                    this.leave_team_then(|this, _, cx| this.open_all_projects(cx), window, cx);
                },
            )))
            .child(dismiss_button("away-line-dismiss", cx));
        Some(line.into_any_element())
    }

    /// The digest at the top of "Waiting for me" of all projects.
    pub(super) fn render_away(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shows_digest() {
            return None;
        }
        let (digest, from, to) = self.digest()?;
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .gap_2()
            .child(Icon::new(Lucide::Clock).small().text_color(theme::hex(theme::ACCENT)))
            .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("While you were away"))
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
                .child(div().flex_1().min_w_0().truncate().child(crate::app::widgets::plain_title(&item.title)))
                .when(!item.detail.is_empty(), |d| {
                    let detail = item.detail.lines().next().unwrap_or_default().to_string();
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
        let more = items.len().saturating_sub(ITEMS_SHOWN);
        let more = (more > 0).then(|| div().pl_6().text_xs().text_color(muted).child(format!("and {more} more")));
        Some(v_flex().gap_1().child(title).children(rows).children(more).into_any_element())
    }
}

fn dismiss_button(id: &'static str, cx: &mut Context<KartaroApp>) -> Button {
    Button::new(id).label("Dismiss").ghost().xsmall().on_click(cx.listener(|this, _, _, cx| this.dismiss_away(cx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_absence_needs_30_minutes_and_can_grow() {
        let mut t = AwayTimes::default();
        assert!(!t.seen(10_000), "the first start is not an absence");
        assert!(!t.seen(10_000 + AWAY_SECS - 1));
        let left = t.seen;
        assert!(t.seen(left + AWAY_SECS));
        assert_eq!(t.period, Some((left, left + AWAY_SECS)));
        assert!(!t.seen(left + AWAY_SECS + 5));
        assert!(t.seen(left + 9 * AWAY_SECS));
        assert_eq!(t.period, Some((left, left + 9 * AWAY_SECS)));
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<AwayTimes>(&text).unwrap(), t);
    }
}
