//! The chart "Timeline" of a card, of a plan and of all the plans (G-185). `kartaro_app::chart` has its rows. The policy
//! of the page forbids `style=`, so the bars are SVG: their places are attributes, in percent of the period.

use kartaro_app::chart::{PHASES, Row, Scale, Target, bar, period, place, span_text};
use kartaro_app::palette;
use kartaro_core::timeline::ticks;
use maud::{Html, html};

use crate::address::{PLANS, Params};
use crate::shell::Page;
use crate::theme;
use crate::ui::{colored, icon, status_class, status_icon};

/// The most marks of an axis that fits the page, and of one in the dialog of a card.
const MARKS: usize = 7;
const FEW_MARKS: usize = 3;
/// The room of a mark on an axis with a fixed scale, in pixels.
const MARK_GAP: f32 = 60.;
/// A browser is slow with a very wide picture.
const MAX_WIDTH: f32 = 30_000.;

/// The values of `scale` in the address, in the order of `Scale::ALL`.
const SCALES: [&str; 4] = ["", "hour", "day", "week"];

fn scale(page: &Page) -> Scale {
    let index = SCALES.iter().position(|name| *name == page.params.scale).unwrap_or(0);
    Scale::ALL[index].0
}

/// A place from 0 to 1 as an attribute.
fn percent(part: f32) -> String {
    format!("{:.3}%", part * 100.)
}

/// The rows with their labels, the axis of their period and a line at now when a phase is open. `section`: a part of
/// the dialog of a card.
pub(crate) fn chart(page: &Page, rows: &[Row], section: bool) -> Html {
    let period = period(rows, page.now);
    let scale = if section { Scale::Fit } else { scale(page) };
    let fixed = period.and_then(|p| scale.width(p)).map(|w| w.clamp(MARK_GAP, MAX_WIDTH));
    let marks = match (period, fixed) {
        (None, _) => Vec::new(),
        (Some((from, to)), Some(width)) => ticks(from, to, (width / MARK_GAP) as usize + 1),
        (Some((from, to)), None) => ticks(from, to, if section { FEW_MARKS } else { MARKS }),
    };
    let width = fixed.map_or("100%".to_string(), |w| format!("{w:.0}"));
    let now = period.filter(|_| rows.iter().any(Row::open)).map(|p| percent(place(page.now, p)));
    let at = |time: i64| period.map_or(String::new(), |p| percent(place(time, p)));
    let lines = html! {
        @for tick in &marks { line.grid x1=(at(tick.at)) x2=(at(tick.at)) y1="0" y2="100%" {} }
        @if let Some(now) = &now { line.now x1=(now) x2=(now) y1="0" y2="100%" {} }
    };
    html! {
        div.timeline.section[section] {
            div.line {
                @if !section { (scales(page)) }
                (legend())
            }
            // A new scale is another chart: the script shows its end, where the work is.
            div.chart id={ "chart-" (if section { "card" } else { page.params.scale.as_str() }) } data-end[fixed.is_some()] tabindex="0" role="group" aria-label="Timeline" {
                div.chart-label.head {}
                div.plot.head {
                    svg width=(width) height="36" aria-hidden="true" {
                        // A phone has room for each second label.
                        @for (i, tick) in marks.iter().enumerate() { text.half[i % 2 == 1] x=(at(tick.at)) y="30" { (tick.label) } }
                        @if let Some(now) = &now { text.now x=(now) y="12" text-anchor="middle" { "Now" } }
                    }
                }
                @for row in rows { (row_of(page, row, &width, period, &lines)) }
            }
        }
    }
}

fn row_of(page: &Page, row: &Row, width: &str, period: Option<(i64, i64)>, lines: &Html) -> Html {
    let label = html! {
        @if let Some(status) = row.icon { (status_icon(status)) }
        span.name { (row.label) }
        @if let Some(note) = &row.note { small.muted { (note) } }
    };
    let address = row.target.as_ref().map(|target| match target {
        Target::Card(reference) => page.card(reference),
        Target::Plan(id) => page.href(&Params { plan: *id, tab: String::new(), ..page.params.clone() }),
    });
    html! {
        div.chart-label.title[row.header].faint[row.faint] {
            @if let (Some(open), Some(Target::Plan(id))) = (row.expanded, &row.target) {
                a.icon-button href=(page.href(&page.params.with_open(*id))) aria-expanded=(open)
                    title=(if open { "Hide the cards" } else { "Show the cards" }) {
                    (icon(if open { "chevron-down" } else { "chevron-right" }))
                }
            }
            @if let Some(address) = address { a.line href=(address) title=(row.label) { (label) } }
            @else { span.line { (label) } }
        }
        div.plot.title[row.header].faint[row.faint] {
            svg width=(width) height="30" role="img" aria-label=(row.label) {
                (lines)
                @if let Some(p) = period {
                    @for span in &row.spans {
                        @let (left, wide) = bar(span.from, span.to.unwrap_or(page.now), p);
                        @let class = row.color.map_or_else(|| status_class(span.status), |color| theme::class(Some(color)));
                        g.(class) {
                            // A short phase stays visible.
                            line.bar x1=(percent(left)) x2=(percent(left)) y1="9" y2="21" {}
                            rect.bar x=(percent(left)) y="9" width=(percent(wide)) height="12" rx="2" {
                                title { (span_text(span, row.color.is_none(), page.now)) }
                            }
                        }
                    }
                    @if let Some(at) = row.check {
                        text.(theme::class(Some(palette::GREEN))).check x=(percent(place(at, p))) y="20" dx="4" { "✓" }
                    }
                    @if let Some(at) = row.milestone { text.milestone x=(percent(place(at, p))) y="20" text-anchor="middle" { "◆" } }
                }
            }
        }
    }
}

/// The buttons of the scale (G-187).
fn scales(page: &Page) -> Html {
    let current = scale(page);
    html! {
        nav.segments aria-label="Scale" {
            @for (name, (scale, label)) in SCALES.iter().zip(Scale::ALL) {
                a.segment href=(page.href(&Params { scale: (*name).into(), ..page.params.clone() }))
                    aria-current=[(scale == current).then_some("true")] { (label) }
            }
        }
    }
}

fn legend() -> Html {
    html! {
        p.legend.muted.small {
            @for status in PHASES { span.(status_class(status)) { i {} (status.label()) } }
            span { (colored(("check", Some(palette::GREEN)))) "Card done" }
            span { "◆ Milestone" }
        }
    }
}

/// The two views of a page, for example "List" and "Timeline".
pub(crate) fn switch(page: &Page, first: &str) -> Html {
    let timeline = page.params.tab == TIMELINE;
    let tab = |tab: &str| page.href(&Params { view: PLANS.into(), tab: tab.into(), ..page.params.clone() });
    html! {
        nav.segments aria-label="View" {
            a.segment href=(tab("")) aria-current=[(!timeline).then_some("true")] { (first) }
            a.segment href=(tab(TIMELINE)) aria-current=[timeline.then_some("true")] { "Timeline" }
        }
    }
}

/// The value of `tab` for a chart.
pub(crate) const TIMELINE: &str = "timeline";
