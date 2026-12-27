//! The columns of the board: open, collapsed, hidden and archived.

use super::*;

impl KartaroApp {
    /// A thin strip for a hidden column: status icon, count and the name in a column of letters.
    /// A click shows the column again and saves `config.toml`.
    pub(super) fn render_hidden_column(&self, status: Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let count = self.board.columns[status.index()].len();
        let letters: Vec<String> = status.label().chars().filter(|c| *c != ' ').map(|c| c.to_string()).collect();
        v_flex()
            .id(("hidden-column", status.index()))
            .flex_none()
            .w(px(40.))
            .h_full()
            .items_center()
            .gap_2()
            .pt_2()
            .rounded(theme.radius_lg)
            .bg(theme.muted)
            .hover(|d| d.bg(theme.accent))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.show_column(status, cx)))
            .child(theme::status_icon(status, cx).xsmall())
            .child(count_pill(count, theme.muted_foreground, cx))
            .child(
                v_flex().items_center().children(
                    letters.into_iter().map(|ch| div().text_xs().text_color(theme.muted_foreground).child(ch)),
                ),
            )
    }

    /// A thin strip for Done and Archived: status icon, the name in a column of letters and a count.
    /// A click opens the column for this session; a drag over the strip widens it for the drop (G-50).
    fn render_collapsed_column(&self, status: Status, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let count = self.column_count(status);
        let weak = cx.entity().downgrade();
        let color = match status {
            Status::Archived => theme.muted_foreground,
            _ => theme::status_color(status, cx),
        };
        let letters: Vec<String> = status.label().chars().filter(|c| *c != ' ').map(|c| c.to_string()).collect();
        let strip =
            v_flex()
                .id(("collapsed-column", status.index()))
                .flex_none()
                .w(px(COLLAPSED_COLUMN_W))
                .h_full()
                .items_center()
                .justify_between()
                .py_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(color.opacity(0.25))
                .bg(color.opacity(0.08))
                .hover(|d| d.bg(color.opacity(0.16)))
                .cursor_pointer()
                .tooltip(tooltip_text(match status {
                    Status::Archived => "Open Archived: the last 10 cards and a search for older cards".to_string(),
                    _ => format!("Open {}", status.label()),
                }))
                .drag_over::<DraggedCard>(move |s, _, _, cx| s.w(px(COLUMN_MIN_W)).bg(cx.theme().drop_target))
                .on_drop(cx.listener(move |this, d: &DraggedCard, _, cx| {
                    this.drop_cards(&d.reference, d.group, status, None, cx)
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_collapsed(status, false, cx);
                }))
                .child(theme::status_icon(status, cx).small().text_color(color))
                .child(v_flex().items_center().gap_0p5().children(letters.into_iter().map(|ch| {
                    div()
                        .text_xs()
                        .line_height(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.muted_foreground)
                        .child(ch)
                })))
                .child(count_pill(count, color, cx));
        if status == Status::Backlog {
            return strip.into_any_element();
        }
        strip.context_menu(move |menu, _, cx| column_menu(menu, status, weak.clone(), cx)).into_any_element()
    }

    /// `true` when the column shows as a narrow strip: Done and Archived until the user opens them
    /// (G-50), and Backlog when the user collapsed it (G-134).
    pub(in crate::app) fn is_collapsed(&self, status: Status) -> bool {
        let collapsed = match status {
            Status::Backlog => self.config.gui.backlog_collapsed,
            Status::Done | Status::Archived => true,
            _ => false,
        };
        collapsed && !self.open_collapsed.contains(&status)
    }

    /// Opens or collapses a column. The choice for Backlog is in `config.toml`.
    fn set_collapsed(&mut self, status: Status, collapsed: bool, cx: &mut Context<Self>) {
        if collapsed {
            self.open_collapsed.remove(&status);
        } else {
            self.open_collapsed.insert(status);
        }
        if status == Status::Backlog && self.config.gui.backlog_collapsed != collapsed {
            self.config.gui.backlog_collapsed = collapsed;
            self.save_config(cx);
        }
        self.show_cursor();
        cx.notify();
    }

    /// The count of the column header. Archived counts also the cards that it does not show (G-92).
    fn column_count(&self, status: Status) -> usize {
        match status {
            Status::Archived => self.board.archived_total,
            _ => self.board.columns[status.index()].len(),
        }
    }

    /// The search field and the hint of the Archived column (G-92).
    fn render_archive_search(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.board.columns[Status::Archived.index()].len();
        let total = self.board.archived_total;
        let searching = !self.archive_search.read(cx).value().trim().is_empty();
        let hint = if searching {
            format!("{shown} of {total} archived cards match.")
        } else if total > ARCHIVED_SHOWN {
            format!("The last {ARCHIVED_SHOWN} archived cards. Search to find older cards.")
        } else {
            "Archived cards, newest first.".to_string()
        };
        v_flex()
            .px_1()
            .pb_2()
            .gap_1()
            .child(
                Input::new(&self.archive_search)
                    .small()
                    .prefix(Icon::new(IconName::Search).xsmall().text_color(cx.theme().muted_foreground))
                    .cleanable(true),
            )
            .child(div().px_1().text_xs().text_color(cx.theme().muted_foreground).child(hint))
    }

    pub(super) fn render_column(&self, col: usize, cx: &mut Context<Self>) -> AnyElement {
        let status = Status::ALL[col];
        let has_menu = matches!(status, Status::Done | Status::Archived);
        let collapsible = has_menu || status == Status::Backlog;
        if self.is_collapsed(status) {
            return self.render_collapsed_column(status, cx);
        }
        let count = self.board.columns[col].len();
        let archive_search = (status == Status::Archived).then(|| self.render_archive_search(cx));
        let empty = count == 0;
        let can_add = self.board_project().is_some();
        let theme = cx.theme();
        let wip_limit = self.board_project().map(|p| p.wip_limit).unwrap_or(0);
        let has_wip = status == Status::Doing && wip_limit > 0;
        let wip_full = has_wip && self.overview.doing_count as i64 >= wip_limit;
        let warning = cx.theme().warning;
        let status_color = theme::status_color(status, cx);
        let count_color = if wip_full { warning } else { theme.muted_foreground };
        let header =
            h_flex()
                .id(("column-header", col))
                .when(collapsible, |d| {
                    d.cursor_pointer().tooltip(tooltip_text("Collapse column")).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.set_collapsed(status, true, cx);
                        },
                    ))
                })
                .when(has_wip, |d| d.tooltip(tooltip_text(format!("WIP limit {wip_limit}"))))
                .h(px(34.))
                .pl_2()
                .pr_1()
                .gap_2()
                .text_sm()
                .child(theme::status_icon(status, cx).small())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(wip_full, |d| d.text_color(theme::text_color(warning, cx)))
                        .child(status.label()),
                )
                .child(count_pill(self.column_count(status), count_color, cx))
                .child(div().flex_1())
                .when(collapsible, |d| {
                    d.child(
                        Button::new(("collapse", col))
                            .icon(IconName::ChevronLeft)
                            .ghost()
                            .xsmall()
                            .tooltip("Collapse column")
                            .on_click(cx.listener(move |this, _, _, cx| this.set_collapsed(status, true, cx))),
                    )
                })
                .when(can_add, |d| {
                    d.child(
                        Button::new(("add", col)).icon(IconName::Plus).ghost().xsmall().tooltip("New card").on_click(
                            cx.listener(move |this, _, window, cx| this.open_new_card(status, None, window, cx)),
                        ),
                    )
                });
        // The WIP bar of Doing: the share of the limit that the cards in doing use (G-78).
        let wip_bar = has_wip.then(|| {
            let share = (self.overview.doing_count as f32 / wip_limit as f32).min(1.);
            let fill = if wip_full { warning } else { status_color };
            div()
                .mx_2()
                .mb_1()
                .h(px(3.))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.15))
                .child(div().h_full().w(relative(share)).rounded_full().bg(fill))
        });
        // The column has a light of its status color at the top (G-78).
        let base = theme.muted;
        let background = linear_gradient(
            180.,
            linear_color_stop(base.blend(status_color.opacity(0.11)), 0.),
            linear_color_stop(base, 0.3),
        );
        let weak = cx.entity().downgrade();
        let header: AnyElement = if has_menu {
            header.context_menu(move |menu, _, cx| column_menu(menu, status, weak.clone(), cx)).into_any_element()
        } else {
            header.into_any_element()
        };
        v_flex()
            .id(("column", col))
            .when(empty, |d| d.flex_none().min_w(px(EMPTY_COLUMN_W)))
            .when(!empty, |d| d.flex_1().min_w(px(COLUMN_MIN_W)))
            .h_full()
            .min_h_0()
            .p_1()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border.opacity(0.5))
            .bg(background)
            .drag_over::<DraggedCard>(move |s, _, _, cx| {
                let s = s.bg(cx.theme().drop_target);
                if empty { s.w(px(COLUMN_MIN_W)) } else { s }
            })
            .on_drop(
                cx.listener(move |this, d: &DraggedCard, _, cx| {
                    this.drop_cards(&d.reference, d.group, status, None, cx)
                }),
            )
            .child(header)
            .children(wip_bar)
            .children(archive_search)
            // A project with no card: an agent can make the first cards (G-111).
            .when(status == Status::Todo && can_add && self.overview.filter_total == 0, |d| {
                d.child(
                    Button::new("plan-first")
                        .label("Plan with agent…")
                        .icon(IconName::Bot)
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.run_cmd(Cmd::Plan, window, cx))),
                )
            })
            .child(self.render_column_body(col, count, cx))
            .into_any_element()
    }

    /// The cards of a column: a fast uniform list for the plain board, or the lanes when grouped.
    fn render_column_body(&self, col: usize, count: usize, cx: &mut Context<Self>) -> AnyElement {
        if self.group_by == GroupBy::None {
            return uniform_list(
                ("cards", col),
                count,
                cx.processor(move |this, range, _, cx| this.render_cards(col, range, cx)),
            )
            .track_scroll(&self.scrolls[col])
            .flex_1()
            .min_h_0()
            .into_any_element();
        }
        let state = self.lane_scrolls[col].clone();
        list(state, cx.processor(move |this, ix, _, cx| this.render_lane_row(col, ix, cx)))
            .flex_1()
            .min_h_0()
            .into_any_element()
    }
}

/// A column with no cards shows only its header, at least this wide (G-34). The header sets the
/// width, so the name shows in full (G-79).
const EMPTY_COLUMN_W: f32 = 120.;

/// The width of the collapsed Done and Archived columns (G-50).
const COLLAPSED_COLUMN_W: f32 = 48.;

/// The context menu of the Done and Archived columns (G-58, G-92). It reads the counts when it opens.
fn column_menu(menu: PopupMenu, status: Status, weak: gpui::WeakEntity<KartaroApp>, cx: &gpui::App) -> PopupMenu {
    let Some(app) = weak.upgrade() else { return menu };
    let app = app.read(cx);
    let items = match status {
        Status::Done => vec![(ColumnAction::Archive, app.done_references().len())],
        Status::Archived => {
            let mut items = vec![(ColumnAction::Delete, app.board.columns[status.index()].len())];
            // The action ignores the search box, so the count ignores it too.
            if let Some(Scope::Project(id)) = app.scope {
                let count = app.svc.count_tasks(Some(id), "status:archived").or_log("read.count_tasks").unwrap_or(0);
                items.push((ColumnAction::DeleteAll, count));
            }
            items
        }
        _ => Vec::new(),
    };
    items.into_iter().fold(menu, |menu, (action, count)| {
        let label = match action {
            ColumnAction::Archive => format!("Archive {}", cards_text(count)),
            ColumnAction::Delete => format!("Delete {}", cards_text(count)),
            ColumnAction::DeleteAll => format!("Delete all archived cards ({count})"),
        };
        let weak = weak.clone();
        menu.item(PopupMenuItem::new(label).disabled(count == 0).on_click(move |_, window, cx| {
            let _ = weak.update(cx, |this, cx| this.open_column_confirm(action, count, window, cx));
        }))
    })
}
