//! The graph of the cards of a plan: fixed nodes in columns and curved lines behind them (G-198).
//! Doc: docs/gui/agents/plan-progress.md

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, FontWeight, Hsla, PathBuilder, ScrollHandle, Window, canvas, div};
use gpui_component::{ActiveTheme, h_flex, v_flex};

use crate::app::KartaroApp;
use crate::app::widgets::tooltip_text;
use crate::theme;
use crate::theme::px;

/// The width of a node, before the zoom of the window.
pub(in crate::app) const NODE_W: f32 = 240.;
/// The height of a node, before the zoom of the window.
pub(in crate::app) const NODE_H: f32 = 84.;
/// The space between the columns, before the zoom of the window.
const GAP_X: f32 = 64.;
/// The space between the rows, before the zoom of the window.
const GAP_Y: f32 = 12.;
/// The space around the nodes, before the zoom of the window.
const PAD: f32 = 16.;
/// The width of a line, before the zoom of the window.
const LINE_W: f32 = 1.5;

pub(in crate::app) type Click = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A point in the graph, before the zoom of the window.
type Point = (f32, f32);
/// The start, the two control points and the end of a line.
type Curve = (Point, Point, Point, Point);

/// The scroll and the highlighted node of a graph.
#[derive(Default)]
pub(in crate::app) struct GraphState {
    pub scroll: ScrollHandle,
    /// The index of the node under the pointer.
    pub hovered: Option<usize>,
}

impl GraphState {
    /// Scrolls so that the node at `column` and `row` is visible.
    pub(super) fn scroll_to_node(&self, column: usize, row: usize) {
        let (x, y) = node_origin(column, row);
        let bounds = self.scroll.bounds();
        let (view_w, view_h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if view_w <= 0. || view_h <= 0. {
            return;
        }
        let offset = self.scroll.offset();
        let max = self.scroll.max_offset();
        let margin = 8.;
        let mut ox = f32::from(offset.x);
        let mut oy = f32::from(offset.y);
        if x + ox - margin < 0. {
            ox = -(x - margin);
        } else if x + NODE_W + ox + margin > view_w {
            ox = view_w - (x + NODE_W) - margin;
        }
        if y + oy - margin < 0. {
            oy = -(y - margin);
        } else if y + NODE_H + oy + margin > view_h {
            oy = view_h - (y + NODE_H) - margin;
        }
        let ox = ox.clamp(-f32::from(max.x), 0.);
        let oy = oy.clamp(-f32::from(max.y), 0.);
        self.scroll.set_offset(gpui::point(px(ox), px(oy)));
    }
}

/// A node of a graph. The caller prepares its content and its action.
pub(in crate::app) struct GraphNode {
    /// The index of the node in the graph. The lines use the same index.
    pub index: usize,
    /// The column, from 1.
    pub column: usize,
    /// The row in the column, from 0.
    pub row: usize,
    /// The status icon of the first line.
    pub icon: Option<AnyElement>,
    /// The reference of the card, or its position in a draft.
    pub reference: String,
    /// The mark of the executing agent, or a badge, after the reference.
    pub mark: Option<AnyElement>,
    /// The title, on one line.
    pub title: String,
    /// The short line below the title, when it has one.
    pub note: Option<AnyElement>,
    /// The indexes of the nodes in the full chain of this node, with this node.
    pub chain: Vec<usize>,
    /// `true` when the node is selected.
    pub selected: bool,
    /// `true` when the card is left out of the draft. Its title has a line through it.
    pub skipped: bool,
    /// The action of a click on the node.
    pub click: Click,
}

/// A line of a graph. The destination waits for the origin.
pub(in crate::app) struct GraphLine {
    pub from: usize,
    pub to: usize,
    pub color: Hsla,
}

/// The left and top of a node, before the zoom of the window.
pub(super) fn node_origin(column: usize, row: usize) -> (f32, f32) {
    let x = PAD + (column.saturating_sub(1) as f32) * (NODE_W + GAP_X);
    let y = PAD + row as f32 * (NODE_H + GAP_Y);
    (x, y)
}

/// The width and height of a graph with these counts, before the zoom of the window.
pub(super) fn content_size(columns: usize, rows: usize) -> (f32, f32) {
    let width = 2. * PAD + columns as f32 * NODE_W + columns.saturating_sub(1) as f32 * GAP_X;
    let height = 2. * PAD + rows as f32 * NODE_H + rows.saturating_sub(1) as f32 * GAP_Y;
    (width, height)
}

/// The start, the two control points and the end of a line, before the zoom of the window.
/// The line starts at the right middle of the origin and ends at the left middle of the destination.
pub(super) fn line_points(from: (usize, usize), to: (usize, usize)) -> Curve {
    let (x1, y1) = node_origin(from.0, from.1);
    let (x2, y2) = node_origin(to.0, to.1);
    let start = (x1 + NODE_W, y1 + NODE_H / 2.);
    let end = (x2, y2 + NODE_H / 2.);
    let control = if end.0 > start.0 {
        let mid = (start.0 + end.0) / 2.;
        ((mid, start.1), (mid, end.1))
    } else {
        let bend = 48.;
        ((start.0 + bend, start.1), (end.0 - bend, end.1))
    };
    (start, control.0, control.1, end)
}

impl KartaroApp {
    /// Draws the graph with the prepared nodes and lines. It does not know the plan.
    pub(in crate::app) fn render_graph(
        &self,
        nodes: Vec<GraphNode>,
        lines: Vec<GraphLine>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let chain: Option<HashSet<usize>> = self
            .plan_graph
            .hovered
            .and_then(|index| nodes.iter().find(|n| n.index == index))
            .map(|node| node.chain.iter().copied().collect());
        let columns = nodes.iter().map(|n| n.column).max().unwrap_or(0);
        let rows = nodes
            .iter()
            .fold(std::collections::HashMap::<usize, usize>::new(), |mut counts, node| {
                let count = counts.entry(node.column).or_insert(0);
                *count = (*count).max(node.row + 1);
                counts
            })
            .values()
            .copied()
            .max()
            .unwrap_or(0);
        let (width, height) = content_size(columns, rows);

        let positions: std::collections::HashMap<usize, (usize, usize)> =
            nodes.iter().map(|n| (n.index, (n.column, n.row))).collect();
        let paths: Vec<(Curve, Hsla)> = lines
            .iter()
            .filter_map(|line| {
                let from = *positions.get(&line.from)?;
                let to = *positions.get(&line.to)?;
                let (start, c1, c2, end) = line_points(from, to);
                let dim = chain.as_ref().is_some_and(|chain| !(chain.contains(&line.from) && chain.contains(&line.to)));
                let color = if dim { line.color.opacity(0.18) } else { line.color };
                Some(((start, c1, c2, end), color))
            })
            .collect();

        let line_layer = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, _| {
                let at = |(x, y): Point| bounds.origin + gpui::point(px(x), px(y));
                for ((start, c1, c2, end), color) in paths {
                    let mut builder = PathBuilder::stroke(px(LINE_W));
                    builder.move_to(at(start));
                    builder.cubic_bezier_to(at(end), at(c1), at(c2));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let node_elements = nodes.into_iter().map(|node| {
            let (x, y) = node_origin(node.column, node.row);
            let index = node.index;
            let dim = chain.as_ref().is_some_and(|chain| !chain.contains(&index));
            let click = node.click;
            let hover = cx.listener(move |this, inside: &bool, _, cx| {
                if *inside {
                    if this.plan_graph.hovered != Some(index) {
                        this.plan_graph.hovered = Some(index);
                        cx.notify();
                    }
                } else if this.plan_graph.hovered == Some(index) {
                    this.plan_graph.hovered = None;
                    cx.notify();
                }
            });
            let accent = theme::hex(theme::ACCENT);
            let selected = node.selected;
            let skipped = node.skipped;
            let opacity = if dim {
                0.3
            } else if skipped {
                0.5
            } else {
                1.
            };
            let content = v_flex()
                .size_full()
                .gap_1()
                .opacity(opacity)
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .children(node.icon)
                        .child(node.reference)
                        .children(node.mark),
                )
                .child(
                    div()
                        .flex_none()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(1)
                        .text_ellipsis()
                        .when(skipped, |d| d.line_through())
                        .child(node.title.clone()),
                )
                .children(node.note);
            div()
                .id(("plan-graph-node", index as u64))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(NODE_W))
                .h(px(NODE_H))
                .p_2p5()
                .rounded(theme.radius)
                .border_1()
                .border_color(if selected { accent } else { theme.border })
                .bg(theme.background)
                .shadow(theme::card_shadow(cx))
                .overflow_hidden()
                .cursor_pointer()
                .hover(move |d| d.border_color(accent.opacity(0.5)))
                .tooltip(tooltip_text(node.title))
                .on_hover(hover)
                .on_click(move |event, window, cx| click(event, window, cx))
                .child(content)
        });

        div()
            .id("plan-graph-scroll")
            .size_full()
            .overflow_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.plan_graph.scroll)
            .child(div().relative().flex_none().w(px(width)).h(px(height)).child(line_layer).children(node_elements))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_comes_from_its_column_and_row() {
        let gap = NODE_W + GAP_X;
        assert_eq!(node_origin(1, 0), (PAD, PAD));
        assert_eq!(node_origin(2, 0), (PAD + gap, PAD));
        assert_eq!(node_origin(1, 2), (PAD, PAD + 2. * (NODE_H + GAP_Y)));
    }

    #[test]
    fn the_content_has_room_for_all_the_nodes() {
        let (w, h) = content_size(1, 1);
        assert_eq!((w, h), (2. * PAD + NODE_W, 2. * PAD + NODE_H));
        let (w, h) = content_size(3, 2);
        assert_eq!(w, 2. * PAD + 3. * NODE_W + 2. * GAP_X);
        assert_eq!(h, 2. * PAD + 2. * NODE_H + GAP_Y);
    }

    #[test]
    fn a_line_touches_the_right_and_left_middles() {
        let ((x1, y1), (c1x, c1y), (c2x, c2y), (x2, y2)) = line_points((1, 0), (2, 0));
        assert_eq!((x1, y1), (PAD + NODE_W, PAD + NODE_H / 2.));
        assert_eq!((x2, y2), (PAD + NODE_W + GAP_X, PAD + NODE_H / 2.));
        assert_eq!((c1x, c2x), ((x1 + x2) / 2., (x1 + x2) / 2.));
        assert_eq!((c1y, c2y), (y1, y2));
    }
}
