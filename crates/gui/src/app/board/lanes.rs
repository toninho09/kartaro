//! The swimlanes: the groups of the cards and their rows.
//! Doc: docs/gui/layout/look.md

use super::*;

impl KartaroApp {
    /// The list of each column for the grouped board (G-70). A lane header and a card do not have
    /// the same height, thus the list measures the rows that it shows.
    pub(in crate::app) fn new_lane_scrolls() -> Vec<ListState> {
        Status::ALL
            .into_iter()
            .map(|s| ListState::new(0, ListAlignment::Top, px(0.)).with_uniform_item_height(px(card_height(s))))
            .collect()
    }

    /// Sets the grouping of the board (G-29) and builds the lanes of each column.
    pub(in crate::app) fn set_group_by(&mut self, value: GroupBy, cx: &mut Context<Self>) {
        self.group_by = value;
        self.rebuild_lanes();
        cx.notify();
    }

    /// Builds the lanes of each column from the cards. The scroll of a column stays where it is.
    pub(in crate::app) fn rebuild_lanes(&mut self) {
        for (col, tasks) in self.columns.iter().enumerate() {
            let lanes = if self.group_by == GroupBy::None { Vec::new() } else { lanes_for(tasks, self.group_by) };
            if self.lanes[col] == lanes {
                continue;
            }
            let state = &self.lane_scrolls[col];
            let old = state.item_count();
            let count: usize = lanes.iter().map(|(_, rows)| rows.len() + 1).sum();
            if old != count {
                state.splice(0..old, count);
            }
            // A row can be a header now and a card later. The list measures the rows again.
            state.remeasure_items(0..count);
            self.lanes[col] = lanes;
        }
    }

    /// The row of the lane list that shows the card `row` of the column `col`. `None` when the
    /// board is not grouped or the card is in no lane.
    pub(in crate::app) fn grouped_row(&self, col: usize, row: usize) -> Option<usize> {
        let mut ix = 0;
        for (_, rows) in &self.lanes[col] {
            ix += 1;
            if let Some(i) = rows.iter().position(|r| *r == row) {
                return Some(ix + i);
            }
            ix += rows.len();
        }
        None
    }

    /// The "Group" menu of the header: None, Priority, Owner or Tag (G-29).
    pub(in crate::app) fn render_group_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        let value = self.group_by.label();
        let label = match (self.narrow, self.group_by) {
            (true, GroupBy::None) => "Group".to_string(),
            (false, GroupBy::None) => "Group by".to_string(),
            (true, _) => value.to_string(),
            _ => format!("Group: {value}"),
        };
        Button::new("group-by").label(label).outline().small().tooltip("Group the cards of each column").dropdown_menu(
            move |mut menu, _, _| {
                for value in [GroupBy::None, GroupBy::Priority, GroupBy::Owner, GroupBy::Tag] {
                    let weak = weak.clone();
                    menu = menu.item(PopupMenuItem::new(value.label()).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.set_group_by(value, cx));
                    }));
                }
                menu
            },
        )
    }

    /// One row of the lane list of a column: the header of a lane, or a card. The lanes after the
    /// first have a padding above them. The list stacks the sizes of the rows, thus the gap is a
    /// padding and not a margin.
    pub(super) fn render_lane_row(&self, col: usize, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let mut ix = ix;
        for (lane, (name, rows)) in self.lanes[col].iter().enumerate() {
            if ix == 0 {
                return self.render_lane_header(lane, name, rows.len(), cx).into_any_element();
            }
            ix -= 1;
            if let Some(&row) = rows.get(ix) {
                return self.render_card_row(col, row, Some(lane), cx).into_any_element();
            }
            ix -= rows.len();
        }
        div().into_any_element()
    }

    /// The header of a lane: the name and the count of its cards.
    fn render_lane_header(
        &self,
        lane: usize,
        name: &str,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_1p5()
            .px(px(CARD_INSET + 2.))
            .pt_1()
            .when(lane > 0, |el| el.pt_3())
            .pb_0p5()
            .text_xs()
            .text_color(muted)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name.to_uppercase()))
            .child(count_pill(count, muted, cx))
    }
}

/// The lanes of `tasks` for `group_by`: the name of each lane and the rows of `tasks` in it.
/// Empty lanes are not in the result. The rows keep the order of `tasks`.
pub(super) fn lanes_for(tasks: &[Task], group_by: GroupBy) -> Vec<(String, Vec<usize>)> {
    match group_by {
        GroupBy::None => Vec::new(),
        GroupBy::Priority => [Some(0u8), Some(1), Some(2), Some(3), None]
            .into_iter()
            .filter_map(|p| {
                let rows: Vec<usize> = tasks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.priority.filter(|p| *p <= 3) == p)
                    .map(|(i, _)| i)
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let name = p.map_or("No priority".to_string(), |p| format!("P{p}"));
                Some((name, rows))
            })
            .collect(),
        GroupBy::Owner => {
            let rows = |owner: Option<&str>| -> Vec<usize> {
                tasks.iter().enumerate().filter(|(_, t)| t.owner.as_deref() == owner).map(|(i, _)| i).collect()
            };
            let mut lanes = Vec::new();
            let you = rows(Some(HUMAN));
            if !you.is_empty() {
                lanes.push(("You".to_string(), you));
            }
            let mut agents: Vec<&str> =
                tasks.iter().filter_map(|t| t.owner.as_deref()).filter(|owner| *owner != HUMAN).collect();
            agents.sort_unstable();
            agents.dedup();
            for agent in agents {
                lanes.push((agent.to_string(), rows(Some(agent))));
            }
            let none = rows(None);
            if !none.is_empty() {
                lanes.push(("Unassigned".to_string(), none));
            }
            lanes
        }
        GroupBy::Tag => {
            let mut tags: Vec<&str> = tasks.iter().flat_map(|t| t.tags.iter().map(String::as_str)).collect();
            tags.sort_unstable();
            tags.dedup();
            let mut lanes: Vec<(String, Vec<usize>)> = tags
                .into_iter()
                .map(|tag| {
                    let rows = tasks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.tags.iter().any(|x| x == tag))
                        .map(|(i, _)| i)
                        .collect();
                    (tag.to_string(), rows)
                })
                .collect();
            let none: Vec<usize> =
                tasks.iter().enumerate().filter(|(_, t)| t.tags.is_empty()).map(|(i, _)| i).collect();
            if !none.is_empty() {
                lanes.push(("No tag".to_string(), none));
            }
            lanes
        }
    }
}
