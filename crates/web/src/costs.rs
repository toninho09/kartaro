//! The page "Costs" of a project (P-52, P-66, G-123): the use of its agents.

use kartaro_app::costs::{
    FIRST_RANGE, NO_COST, NO_QUALITY, NOTE, NOTHING, QUALITY_NOTE, RANGES, bar_text, bars, facts, highest,
    quality_label,
};
use kartaro_app::marks::Names;
use kartaro_core::schedule::{local_date, local_zone};
use kartaro_core::{Error, Member, Spent, usage};
use maud::{Html, html};

use crate::address::Params;
use crate::agents::usage_rows;
use crate::feed::nothing;
use crate::plans::plan_address;
use crate::shell::Page;

/// The values of `tab` for `RANGES`.
const TABS: [&str; 3] = ["week", "", "all"];
/// A chart with few months has columns of this part of its width.
const MIN_COLUMNS: usize = 12;

pub(crate) fn content(page: &Page, members: &[Member]) -> Result<Html, Error> {
    let project = page.project.as_ref().ok_or_else(|| Error::NotFound("project".into()))?;
    let range = TABS.iter().position(|tab| *tab == page.params.tab).unwrap_or(FIRST_RANGE);
    let (days, tz) = (RANGES[range].1, local_zone());
    let since = days.map(|days| usage::since_days(days, page.now, &tz));
    let costs = page.svc.project_costs(&project.key, since, &tz)?;
    let ranges = html! {
        div.line {
            nav.segments aria-label="Time" {
                @for (i, (label, _)) in RANGES.iter().enumerate() {
                    a.segment aria-current=[(i == range).then_some("true")]
                        href=(page.href(&Params { tab: TABS[i].into(), ..page.params.clone() })) { (label) }
                }
            }
        }
    };
    if costs.total.sessions == 0 {
        return Ok(html! { div.feed.wide.costs { (ranges) (nothing("coins", NOTHING.0, NOTHING.1)) } });
    }
    let bars = bars(&costs.days, days, local_date(page.now, &tz));
    // A discarded plan has no page.
    let plans = page.svc.project_plans(project.id)?;
    let plan = |id: i64| plans.iter().any(|p| p.plan.id == id).then(|| plan_address(&project.key, id));
    let names = Names { config: page.config, members };
    let section = |title: &str, rows: Vec<Html>| {
        html! { @if !rows.is_empty() { section { h2.section { (title) } ul.cards.reviews { @for row in rows { (row) } } } } }
    };
    Ok(html! {
        div.feed.wide.costs {
            (ranges)
            div.total {
                strong { (costs.total.cost_text().unwrap_or_else(|| NO_COST.into())) }
                p.muted { (facts(&costs.total)) }
                @if costs.total.cost.is_some() { (chart(&bars)) }
            }
            (section("By source", costs.kinds.iter().map(|(kind, spent)| row(kind.label(), spent, None)).collect()))
            @if !costs.agents.is_empty() { section { h2.section { "By agent" } (usage_rows(&names, &costs.agents)) } }
            (quality(page, since)?)
            (section("By plan", costs.plans.iter()
                .map(|p| row(p.goal.lines().next().unwrap_or_default(), &p.spent, plan(p.id))).collect()))
            (section("Cards with the highest cost", costs.cards.iter()
                .map(|c| row(&format!("{}  {}", c.reference, c.title), &c.spent, Some(page.card(&c.reference)))).collect()))
            p.muted.small { (NOTE) }
        }
    })
}

fn row(label: &str, spent: &Spent, href: Option<String>) -> Html {
    html! {
        li.row {
            div.about {
                h3 { @if let Some(href) = &href { a.cover href=(href) { (label) } } @else { span { (label) } } }
                p.muted.small { (facts(spent)) }
            }
            @if let Some(cost) = spent.cost_text() { span { (cost) } }
        }
    }
}

/// The quality of each agent and model (P-66). Nothing with no approved card in this time.
fn quality(page: &Page, since: Option<i64>) -> Result<Html, Error> {
    let (key, id) = page.project.as_ref().map_or(("", 0), |p| (p.key.as_str(), p.id));
    let tag = Some(page.params.q.as_str()).filter(|tag| !tag.is_empty());
    let rows = page.svc.project_quality(key, since, tag)?;
    if rows.is_empty() && tag.is_none() {
        return Ok(Html::default());
    }
    let tags = page.svc.tags(Some(id))?;
    Ok(html! {
        section {
            h2.section.line {
                "Quality"
                span.space {}
                form method="get" action=(page.path()) hx-trigger="change" {
                    select #quality-tag name="q" aria-label="Tag" {
                        option value="" { "All tags" }
                        @for name in &tags { option value=(name) selected[tag == Some(name.as_str())] { (name) } }
                    }
                    @for (name, value) in page.params.others("q") { input type="hidden" name=(name) value=(value); }
                }
            }
            @if rows.is_empty() { p.muted { (NO_QUALITY) } }
            ul.cards.reviews {
                @for q in &rows {
                    li.row {
                        div.about { h3 { span { (quality_label(q)) } } p.muted.small { (q.text()) } }
                        @if let Some(cost) = q.card_cost() { span { (cost) } }
                    }
                }
            }
            p.muted.small { (QUALITY_NOTE) }
        }
    })
}

/// The cost of each day or month. The policy of the page forbids `style=`, so the columns are SVG.
fn chart(bars: &[(String, Spent)]) -> Html {
    let highest = highest(bars);
    let max = highest.unwrap_or(1.);
    let width = 100. / bars.len().max(MIN_COLUMNS) as f64;
    let percent = |part: f64| format!("{part:.3}%");
    let ends = [bars.first(), bars.last().filter(|_| bars.len() > 1)];
    html! {
        div.cost-chart {
            div.scale {
                @if highest.is_some() { span { (format!("${max:.2}")) } span { (format!("${:.2}", max / 2.)) } }
            }
            svg role="img" aria-label="The cost over the time" {
                @for y in ["0", "50%", "100%"] { line x1="0" x2="100%" y1=(y) y2=(y) {} }
                @for (i, (label, spent)) in bars.iter().enumerate() {
                    @let height = 100. * spent.cost.unwrap_or(0.) / max;
                    g {
                        title { (bar_text(label, spent)) }
                        // The whole height of the column shows the text.
                        rect.column x=(percent(width * i as f64)) width=(percent(width)) y="0" height="100%" {}
                        @if height > 0. {
                            rect.bar x=(percent(width * (i as f64 + 0.05))) width=(percent(width * 0.9)) rx="2"
                                y=(percent(100. - height.max(1.))) height=(percent(height.max(1.))) {}
                        }
                    }
                }
            }
            div.ends { @for (label, _) in ends.into_iter().flatten() { span { (label) } } }
        }
    }
}
