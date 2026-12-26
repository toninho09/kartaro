//! A chart of rows on a time axis (G-185). It does not know what a row is.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, FontWeight, Hsla, Window, div, relative};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::timeline::{Span, ticks, time_label};
use kartaro_core::{Spent, Status};

use crate::app::widgets::tooltip_text;
use crate::theme;
use crate::theme::px;

const LABEL_W: f32 = 260.;
/// The room for the mark and the axis label at the end of the period.
const END_W: f32 = 56.;
const ROW_H: f32 = 30.;
/// The largest number of marks of the axis. Their labels have room also in a narrow window.
const MARKS: usize = 7;

pub(super) type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(super) struct ChartRow {
    /// The title of a group of rows.
    pub header: bool,
    pub label: String,
    pub icon: Option<Status>,
    /// A muted text after the label.
    pub note: Option<String>,
    pub spans: Vec<Span>,
    /// The time of the ✓.
    pub check: Option<i64>,
    /// The time of the diamond.
    pub milestone: Option<i64>,
    pub faint: bool,
    pub on_click: Option<Click>,
    /// One color for all the bars, in place of the colors of the phases.
    pub color: Option<Hsla>,
    /// The arrow of a row that expands: `true` when it is open, and the action of the arrow.
    pub toggle: Option<(bool, Click)>,
}

impl ChartRow {
    fn open(&self) -> bool {
        self.spans.iter().any(|s| s.to.is_none())
    }
}

/// From the first time of the rows to the last one. An open phase goes to `now`. `None`: no times.
pub(super) fn period(rows: &[ChartRow], now: i64) -> Option<(i64, i64)> {
    let times = rows.iter().flat_map(|row| {
        let spans = row.spans.iter().flat_map(move |s| [s.from, s.to.unwrap_or(now)]);
        spans.chain(row.check).chain(row.milestone)
    });
    times.fold(None, |p, at| Some(p.map_or((at, at), |(from, to): (i64, i64)| (from.min(at), to.max(at)))))
}

/// The place of `at` in the period, from 0 to 1.
fn place(at: i64, (from, to): (i64, i64)) -> f32 {
    ((at - from) as f64 / (to - from).max(1) as f64).clamp(0., 1.) as f32
}

/// The left side and the width of a bar, as parts of the period.
fn bar(from: i64, to: i64, period: (i64, i64)) -> (f32, f32) {
    let left = place(from, period);
    (left, place(to, period) - left)
}

/// The tooltip of a bar. `phase`: the bar has the color of its phase.
fn span_text(span: &Span, phase: bool, now: i64) -> String {
    let end = span.to.map_or_else(|| "now".to_string(), time_label);
    let secs = (span.to.unwrap_or(now) - span.from).max(0);
    let length = Spent { secs: Some(secs), ..Default::default() }.time_text().unwrap_or_default();
    let phase = if phase { format!("{} · ", span.status.label()) } else { String::new() };
    format!("{phase}{} – {end} · {length}", time_label(span.from))
}

/// A mark that has its center at `left`.
fn mark(left: f32, content: impl IntoElement) -> gpui::Div {
    div().absolute().top_0().bottom_0().left(relative(left)).ml(px(-7.)).flex().items_center().child(content)
}

fn check_icon() -> Icon {
    Icon::new(Lucide::Check).xsmall().text_color(theme::hex(theme::GREEN))
}

fn diamond(color: Hsla) -> gpui::Div {
    div().text_sm().text_color(color).child("◆")
}

fn legend(cx: &App) -> AnyElement {
    let item = |mark: AnyElement, label: &'static str| h_flex().gap_1p5().child(mark).child(label);
    let phases = [Status::Doing, Status::AwaitingHuman, Status::Review].map(|status| {
        let dot = div().w(px(14.)).h(px(8.)).rounded(px(2.)).bg(theme::status_color(status, cx));
        item(dot.into_any_element(), status.label())
    });
    h_flex()
        .flex_none()
        .flex_wrap()
        .gap_4()
        .px_4()
        .py_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(phases)
        .child(item(check_icon().into_any_element(), "Card done"))
        .child(item(diamond(cx.theme().foreground).into_any_element(), "Milestone"))
        .into_any_element()
}

/// The rows with their labels, the axis of `period` and a line at `now` when a phase is open.
pub(super) fn chart(rows: Vec<ChartRow>, period: Option<(i64, i64)>, now: i64, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, border, foreground, hover) =
        (theme.muted_foreground, theme.border, theme.foreground, theme.muted.opacity(0.5));
    let marks = period.map(|p| (p, ticks(p.0, p.1, MARKS)));
    let now_at = period.filter(|_| rows.iter().any(ChartRow::open)).map(|p| place(now, p));

    // The labels of the axis, and the word "Now" above them.
    let mut axis = div().relative().flex_1().h_full().text_xs().text_color(muted);
    if let Some((p, marks)) = &marks {
        axis = axis.children(marks.iter().map(|tick| {
            div().absolute().bottom_1().left(relative(place(tick.at, *p))).whitespace_nowrap().child(tick.label.clone())
        }));
    }
    if let Some(left) = now_at {
        let label = div().whitespace_nowrap().text_color(foreground).font_weight(FontWeight::SEMIBOLD).child("Now");
        axis = axis.child(div().absolute().top_0().left(relative(left)).ml(px(-12.)).child(label));
    }
    let head = h_flex()
        .flex_none()
        .h(px(36.))
        .pr(px(END_W))
        .border_b_1()
        .border_color(border)
        .child(div().flex_none().w(px(LABEL_W)))
        .child(axis);

    let line = |left: f32, color: Hsla| div().absolute().top_0().bottom_0().left(relative(left)).w(px(1.)).bg(color);
    let mut grid = div().absolute().top_0().bottom_0().left(px(LABEL_W)).right(px(END_W));
    if let Some((p, marks)) = &marks {
        grid = grid.children(marks.iter().map(|tick| line(place(tick.at, *p), border)));
    }
    grid = grid.children(now_at.map(|left| line(left, foreground.opacity(0.6))));

    let lines = rows.into_iter().enumerate().map(|(i, row)| {
        let label = h_flex()
            .flex_none()
            .w(px(LABEL_W))
            .gap_1p5()
            .px_4()
            .overflow_hidden()
            .when(row.header, |d| d.font_weight(FontWeight::SEMIBOLD))
            .children(row.toggle.map(|(open, click)| {
                let arrow = if open { Lucide::ChevronDown } else { Lucide::ChevronRight };
                div()
                    .id(("timeline-toggle", i))
                    .flex_none()
                    .p_0p5()
                    .rounded(px(3.))
                    .hover(move |d| d.bg(border))
                    .child(Icon::new(arrow).xsmall().text_color(muted))
                    .on_click(move |event, window, cx| {
                        // The row does not open.
                        cx.stop_propagation();
                        click(event, window, cx);
                    })
            }))
            .children(row.icon.map(|status| theme::status_icon(status, cx).xsmall()))
            .child(div().min_w_0().truncate().child(row.label))
            .children(row.note.map(|note| div().flex_none().text_xs().text_color(muted).child(note)));
        let mut plot = div().relative().flex_1().h_full();
        if let Some(p) = period {
            let bars = row.spans.iter().enumerate().map(|(n, span)| {
                let (left, width) = bar(span.from, span.to.unwrap_or(now), p);
                div()
                    .id(("timeline-bar", i * 1000 + n))
                    .absolute()
                    .top(px((ROW_H - 12.) / 2.))
                    .h(px(12.))
                    .left(relative(left))
                    .w(relative(width))
                    .min_w(px(2.))
                    .rounded(px(2.))
                    .bg(row.color.unwrap_or_else(|| theme::status_color(span.status, cx)))
                    .tooltip(tooltip_text(span_text(span, row.color.is_none(), now)))
            });
            plot = plot
                .children(bars)
                .children(row.check.map(|at| mark(place(at, p), check_icon()).ml(px(1.))))
                .children(row.milestone.map(|at| mark(place(at, p), diamond(foreground))));
        }
        h_flex()
            .id(("timeline-row", i))
            .flex_none()
            .h(px(ROW_H))
            .pr(px(END_W))
            .text_sm()
            .when(row.header, |d| d.border_t_1().border_color(border))
            .when(row.faint, |d| d.opacity(0.45))
            .when_some(row.on_click, |d, click| d.cursor_pointer().hover(move |d| d.bg(hover)).on_click(click))
            .child(label)
            .child(plot)
    });
    let body = div()
        .id("timeline-rows")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(div().relative().child(grid).child(v_flex().children(lines)));
    v_flex().size_full().child(legend(cx)).child(head).child(body).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(spans: &[(i64, Option<i64>)], check: Option<i64>, milestone: Option<i64>) -> ChartRow {
        let spans = spans.iter().map(|&(from, to)| Span { status: Status::Doing, from, to }).collect();
        ChartRow {
            header: false,
            label: String::new(),
            icon: None,
            note: None,
            spans,
            check,
            milestone,
            faint: false,
            on_click: None,
            color: None,
            toggle: None,
        }
    }

    #[test]
    fn the_period_has_all_the_times_of_the_rows() {
        assert_eq!(period(&[], 100), None);
        assert_eq!(period(&[row(&[], None, None)], 100), None);
        let done = row(&[(20, Some(30))], Some(30), Some(40));
        assert_eq!(period(&[done, row(&[(10, Some(15))], None, None)], 100), Some((10, 40)));
        assert_eq!(period(&[row(&[(20, None)], None, None)], 100), Some((20, 100)));
    }

    #[test]
    fn a_bar_is_a_part_of_the_period() {
        assert_eq!(bar(100, 150, (100, 200)), (0., 0.5));
        assert_eq!(bar(175, 200, (100, 200)), (0.75, 0.25));
        assert_eq!(bar(100, 100, (100, 100)), (0., 0.));
        assert_eq!((place(0, (100, 200)), place(300, (100, 200))), (0., 1.));
    }
}
