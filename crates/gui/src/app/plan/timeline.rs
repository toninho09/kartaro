//! A chart of rows on a time axis (G-185) with a scale (G-187). It does not know what a row is.
//! Doc: docs/gui/agents/plan-progress.md

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, FontWeight, Hsla, ScrollHandle, Window, canvas, div, relative};
use gpui_component::scroll::{Scrollbar, ScrollbarMode};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::timeline::{Span, Tick, ticks, time_label};
use kartaro_core::{Spent, Status};

use crate::app::KartaroApp;
use crate::app::detail::segment;
use crate::app::widgets::tooltip_text;
use crate::theme;
use crate::theme::px;

const LABEL_W: f32 = 260.;
/// The labels of a section are short, and its width can be small.
const SECTION_LABEL_W: f32 = 140.;
/// The room for the horizontal scroll bar below the rows of a section.
const SCROLLBAR_H: f32 = 12.;
/// The room for the mark and the axis label at the end of the period.
const END_W: f32 = 56.;
const ROW_H: f32 = 30.;
/// The largest number of marks of the axis in "Fit". Their labels have room also in a narrow window.
const MARKS: usize = 7;
/// The smallest room between two marks of the axis with a fixed scale.
const MARK_GAP: f32 = 60.;

pub(in crate::app) type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How much time one part of the width has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum Scale {
    /// The period fits the width.
    #[default]
    Fit,
    Hour,
    Day,
    Week,
}

impl Scale {
    const ALL: [(Scale, &'static str); 4] =
        [(Scale::Fit, "Fit"), (Scale::Hour, "Hour"), (Scale::Day, "Day"), (Scale::Week, "Week")];

    /// The seconds of the unit and its width. `None`: no fixed width.
    fn unit(self) -> Option<(i64, f32)> {
        match self {
            Scale::Fit => None,
            Scale::Hour => Some((3600, 60.)),
            Scale::Day => Some((86_400, 120.)),
            Scale::Week => Some((7 * 86_400, 140.)),
        }
    }

    /// The width of the period, before the zoom of the window.
    fn width(self, (from, to): (i64, i64)) -> Option<f32> {
        self.unit().map(|(secs, width)| ((to - from) as f64 / secs as f64) as f32 * width)
    }
}

/// The scale and the horizontal position of one chart. They stay only in memory.
#[derive(Default)]
pub(in crate::app) struct Zoom {
    scale: Scale,
    scroll: ScrollHandle,
    /// The next render goes to the end of the period.
    to_end: Cell<bool>,
    /// The row under the pointer, and its half: the label or the plot.
    hovered: Option<(usize, &'static str)>,
}

impl Zoom {
    pub(in crate::app) fn go_to_end(&self) {
        self.to_end.set(true);
    }

    /// Removes the highlight. A row that leaves the screen does not report that the pointer left it.
    pub(in crate::app) fn unhover(&mut self) {
        self.hovered = None;
    }

    fn set(&mut self, scale: Scale) {
        self.scale = scale;
        self.go_to_end();
    }

    /// The position of a content of `width` in the view, from its left side.
    fn left(&self, width: f32) -> f32 {
        let view = f32::from(self.scroll.bounds().size.width);
        // Before the first layout the view has no width. The scroll list then limits the position.
        let max = (width - view).max(0.);
        if self.to_end.take() {
            self.scroll.set_offset(gpui::point(gpui::px(-max), gpui::px(0.)));
        }
        (-f32::from(self.scroll.offset().x)).clamp(0., max)
    }

    fn view(&self) -> f32 {
        let view = f32::from(self.scroll.bounds().size.width);
        if view > 0. { view } else { 4000. }
    }
}

/// The marks in the part of `view` pixels that starts at `left`, in a period of `width` pixels. The
/// label of a mark can start before the view.
fn visible(marks: Vec<Tick>, period: (i64, i64), width: f32, left: f32, view: f32) -> Vec<Tick> {
    let seen = |at| (left - MARK_GAP..=left + view).contains(&(place(at, period) * width));
    marks.into_iter().filter(|tick| seen(tick.at)).collect()
}

/// Where a chart is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Place {
    /// It fills the page and its rows scroll.
    Page,
    /// A part of a page that scrolls: the chart has the height of its rows (G-190).
    Section,
}

pub(in crate::app) struct ChartRow {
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
pub(in crate::app) fn period(rows: &[ChartRow], now: i64) -> Option<(i64, i64)> {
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

fn legend(place_of: Place, cx: &App) -> AnyElement {
    let item = |mark: AnyElement, label: &'static str| h_flex().gap_1p5().child(mark).child(label);
    let phases = [Status::Doing, Status::AwaitingHuman, Status::Review].map(|status| {
        let dot = div().w(px(14.)).h(px(8.)).rounded(px(2.)).bg(theme::status_color(status, cx));
        item(dot.into_any_element(), status.label())
    });
    h_flex()
        .flex_none()
        .flex_wrap()
        .gap_4()
        .when(place_of == Place::Page, |d| d.px_4())
        .py_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(phases)
        .child(item(check_icon().into_any_element(), "Card done"))
        .child(item(diamond(cx.theme().foreground).into_any_element(), "Milestone"))
        .into_any_element()
}

/// The buttons of the scale of the chart that `zoom` gives.
fn scales(current: Scale, zoom: fn(&mut KartaroApp) -> &mut Zoom, cx: &mut Context<KartaroApp>) -> gpui::Div {
    let buttons = Scale::ALL.map(|(scale, label)| {
        segment(label, label, current == scale, cx).on_click(cx.listener(move |this, _, _, cx| {
            zoom(this).set(scale);
            cx.notify();
        }))
    });
    let theme = cx.theme();
    h_flex().flex_none().p(px(2.)).rounded(theme.radius).bg(theme.muted).children(buttons)
}

/// The rows with their labels, the axis of `period` and a line at `now` when a phase is open. `state`
/// is the scale of this chart and `zoom` gets it for a change. The labels do not move with the
/// horizontal scroll.
pub(in crate::app) fn chart(
    place_of: Place,
    rows: Vec<ChartRow>,
    period: Option<(i64, i64)>,
    now: i64,
    state: &Zoom,
    zoom: fn(&mut KartaroApp) -> &mut Zoom,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let current = state.scale;
    let section = place_of == Place::Section;
    let label_w = if section { SECTION_LABEL_W } else { LABEL_W };
    let buttons = scales(current, zoom, cx);
    // The widths of the screen: of the period, and of the period with the room at its end.
    let width = period.and_then(|p| current.width(p)).map(|w| w * f32::from(px(1.)));
    let end = f32::from(px(END_W));
    let left = state.left(width.map_or(0., |w| w + end));
    // The render uses the bounds of the last frame. The layout of this frame can change them, for
    // example when the window becomes wider: the axis then needs one more frame to stay with the bars.
    let scroll = state.scroll.clone();
    let used = (f32::from(scroll.bounds().size.width), left);
    let follow = canvas(
        move |_, window, _| {
            let real = (f32::from(scroll.bounds().size.width), -f32::from(scroll.offset().x));
            if (real.0 - used.0).abs() > 1. || (real.1 - used.1).abs() > 1. {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0();
    let theme = cx.theme();
    let (muted, border, foreground, hover) =
        (theme.muted_foreground, theme.border, theme.foreground, theme.muted.opacity(0.5));
    let marks = period.map(|p| {
        let marks = match width {
            Some(w) => {
                let max = (w / f32::from(px(MARK_GAP))) as usize + 1;
                visible(ticks(p.0, p.1, max), p, w, left, state.view())
            }
            // A section can be narrow: its labels need the same room as with a fixed scale.
            None if section => {
                let room = (state.view() - end) / f32::from(px(MARK_GAP));
                ticks(p.0, p.1, (room as usize).clamp(2, MARKS))
            }
            None => ticks(p.0, p.1, MARKS),
        };
        (p, marks)
    });
    let now_at = period.filter(|_| rows.iter().any(ChartRow::open)).map(|p| place(now, p));

    // The labels of the axis, and the word "Now" above them.
    let mut axis = div().absolute().top_0().bottom_0().text_xs().text_color(muted);
    axis = match width {
        Some(w) => axis.left(gpui::px(-left)).w(gpui::px(w)),
        None => axis.left_0().right(px(END_W)),
    };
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
        .border_b_1()
        .border_color(border)
        .child(div().flex_none().w(px(label_w)))
        .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().child(axis));

    let line = |left: f32, color: Hsla| div().absolute().top_0().bottom_0().left(relative(left)).w(px(1.)).bg(color);
    let mut grid = div().absolute().top_0().bottom_0().left_0().right(px(END_W));
    if let Some((p, marks)) = &marks {
        grid = grid.children(marks.iter().map(|tick| line(place(tick.at, *p), border)));
    }
    grid = grid.children(now_at.map(|left| line(left, foreground.opacity(0.6))));

    let lines = rows.into_iter().enumerate().map(|(i, row)| {
        let name = h_flex()
            .size_full()
            .gap_1p5()
            .when(!section, |d| d.px_4())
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
        // The two halves of a row are in different columns. They look and act as one row.
        let clickable = row.on_click.is_some();
        let hovered = clickable && state.hovered.is_some_and(|(n, _)| n == i);
        let half = |id: &'static str| {
            let click = row.on_click.clone();
            let hover_change = cx.listener(move |this, inside: &bool, _, cx| {
                let state = zoom(this);
                if *inside {
                    state.hovered = Some((i, id));
                } else if state.hovered == Some((i, id)) {
                    state.hovered = None;
                }
                cx.notify();
            });
            div()
                .id((id, i))
                .flex_none()
                .h(px(ROW_H))
                .text_sm()
                .when(row.header, |d| d.border_t_1().border_color(border))
                .when(row.faint, |d| d.opacity(0.45))
                .when(hovered, |d| d.bg(hover))
                .when_some(click, |d, click| {
                    d.cursor_pointer()
                        .on_hover(hover_change)
                        .on_click(move |event, window, cx| click(event, window, cx))
                })
        };
        (half("timeline-row").child(name), half("timeline-plot").flex().pr(px(END_W)).child(plot))
    });
    let (names, plots): (Vec<_>, Vec<_>) = lines.unzip();
    let mut content = div().relative().flex_none().child(grid).child(v_flex().children(plots));
    content = match width {
        Some(w) => content.w(gpui::px(w + end)),
        None => content.w_full(),
    };
    if section && width.is_some() {
        content = content.pb(px(SCROLLBAR_H));
    }
    // Each list scrolls in one direction only.
    let plots = div()
        .id("timeline-plots")
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(&state.scroll)
        .child(content);
    let columns = h_flex().items_start().child(v_flex().flex_none().w(px(label_w)).children(names)).child(plots);
    // A section has no scroll of its own: the wheel moves its page.
    let body = if section {
        columns.into_any_element()
    } else {
        div()
            .id("timeline-rows")
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .child(columns)
            .into_any_element()
    };
    let bar = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(label_w))
        .right_0()
        .child(Scrollbar::horizontal(&state.scroll).id("timeline-scrollbar").mode(ScrollbarMode::Always));
    let top = h_flex()
        .flex_none()
        .when(!section, |d| d.pr_4())
        .child(div().flex_1().min_w_0().child(legend(place_of, cx)))
        .child(buttons);
    let rows = div().relative().child(body).child(follow).child(bar);
    v_flex()
        .when(!section, |d| d.size_full())
        .child(top)
        .child(head)
        .child(if section { rows } else { rows.flex_1().min_h_0() })
        .into_any_element()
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
    fn a_scale_gives_a_fixed_width_to_the_period() {
        let day = (0, 86_400);
        assert_eq!(Scale::Fit.width(day), None);
        assert_eq!(Scale::Hour.width(day), Some(24. * 60.));
        assert_eq!(Scale::Day.width(day), Some(120.));
        assert_eq!(Scale::Week.width(day), Some(20.));
        assert_eq!(Scale::Hour.width((10, 10)), Some(0.));
    }

    #[test]
    fn only_the_marks_of_the_view_stay() {
        let marks: Vec<_> = (0..=10).map(|n| Tick { at: n * 100, label: String::new() }).collect();
        let seen = |left, view| {
            let marks = visible(marks.clone(), (0, 1000), 1000., left, view);
            marks.iter().map(|t| t.at).collect::<Vec<_>>()
        };
        // The mark before the view has its label in it.
        assert_eq!(seen(450., 200.), [400, 500, 600]);
        assert_eq!(seen(0., 100.), [0, 100]);
        assert_eq!(seen(1000., 100.), [1000]);
    }

    #[test]
    fn a_bar_is_a_part_of_the_period() {
        assert_eq!(bar(100, 150, (100, 200)), (0., 0.5));
        assert_eq!(bar(175, 200, (100, 200)), (0.75, 0.25));
        assert_eq!(bar(100, 100, (100, 100)), (0., 0.));
        assert_eq!((place(0, (100, 200)), place(300, (100, 200))), (0., 1.));
    }
}
