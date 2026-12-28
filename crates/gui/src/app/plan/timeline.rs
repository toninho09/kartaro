//! Draws a chart of rows on a time axis (G-185) with a scale (G-187). `kartaro_app::chart` makes the rows.

use std::cell::Cell;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, Hsla, ScrollHandle, Window, canvas, div, relative};
use gpui_component::scroll::{Scrollbar, ScrollbarMode};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::chart::{PHASES, Row, Scale, Target, bar, period, place, span_text};
use kartaro_core::now;
use kartaro_core::timeline::{Tick, ticks};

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
    let phases = PHASES.map(|status| {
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

/// Opens the card or the plan of a row.
fn open_target(app: &mut KartaroApp, target: &Target, window: &mut Window, cx: &mut Context<KartaroApp>) {
    match target {
        Target::Card(reference) => {
            let _ = app.open_reference(reference, window, cx);
        }
        Target::Plan(id) => {
            // The search field leaves the screen: Esc must go to the board.
            app.focus_main(window, cx);
            app.show_plans(Some(*id), cx);
        }
    }
}

/// The rows with their labels, the axis of their period and a line at now when a phase is open. `state`
/// is the scale of this chart and `zoom` gets it for a change. The labels do not move with the
/// horizontal scroll.
pub(in crate::app) fn chart(
    place_of: Place,
    rows: Vec<Row>,
    state: &Zoom,
    zoom: fn(&mut KartaroApp) -> &mut Zoom,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let now = now();
    let period = period(&rows, now);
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
    let now_at = period.filter(|_| rows.iter().any(Row::open)).map(|p| place(now, p));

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
            .children(row.expanded.map(|open| {
                let arrow = if open { Lucide::ChevronDown } else { Lucide::ChevronRight };
                let target = row.target.clone();
                div()
                    .id(("timeline-toggle", i))
                    .flex_none()
                    .p_0p5()
                    .rounded(px(3.))
                    .hover(move |d| d.bg(border))
                    .child(Icon::new(arrow).xsmall().text_color(muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // The row does not open.
                        cx.stop_propagation();
                        if let Some(Target::Plan(id)) = target {
                            this.toggle_roadmap_plan(id, cx);
                        }
                    }))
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
                    .bg(row.color.map_or_else(|| theme::status_color(span.status, cx), theme::hex))
                    .tooltip(tooltip_text(span_text(span, row.color.is_none(), now)))
            });
            plot = plot
                .children(bars)
                .children(row.check.map(|at| mark(place(at, p), check_icon()).ml(px(1.))))
                .children(row.milestone.map(|at| mark(place(at, p), diamond(foreground))));
        }
        // The two halves of a row are in different columns. They look and act as one row.
        let clickable = row.target.is_some();
        let hovered = clickable && state.hovered.is_some_and(|(n, _)| n == i);
        let half = |id: &'static str| {
            let click = row.target.clone().map(|target| {
                cx.listener(move |this, _: &gpui::ClickEvent, window, cx| open_target(this, &target, window, cx))
            });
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
                .when_some(click, |d, click| d.cursor_pointer().on_hover(hover_change).on_click(click))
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
}
