//! One card of the board.
//! Doc: docs/gui/layout/board.md

use super::*;

/// The height of one card row, with the gap below the card. `uniform_list` needs a fixed height.
const CARD_H: f32 = 112.;

/// The height of the progress line of a card in Doing (G-109).
const PROGRESS_H: f32 = 24.;

pub(super) const CARD_GAP: f32 = 8.;

/// The space around a card in its row. The list clips its rows, thus the shadow of a card needs it.
pub(super) const CARD_INSET: f32 = 3.;

/// The number of tags a card shows.
const CARD_TAGS: usize = 2;

/// The characters of tag text that fit on the last line of a card. A card with more marks has less space.
const TAG_CHARS: usize = 22;
const TAG_CHARS_CROWDED: usize = 12;
/// A crowded card with the name of a member has less space.
const TAG_CHARS_MEMBER: usize = 6;

/// The height of the two lines of the title.
const TITLE_H: f32 = 40.;

/// The number of tags that a card shows in full. The other tags go into `+N`.
fn shown_tags(tags: &[String], crowded: bool, member: bool) -> usize {
    let (max, mut chars) = match (crowded, member) {
        (true, true) => (1, TAG_CHARS_MEMBER),
        (true, false) => (1, TAG_CHARS_CROWDED),
        (false, _) => (CARD_TAGS, TAG_CHARS),
    };
    tags.iter()
        .take(max)
        .take_while(|t| {
            let len = t.chars().count();
            let fits = len <= chars;
            chars = chars.saturating_sub(len);
            fits
        })
        .count()
}

/// The height of a card row in the column of `status`. All the rows of a column have the same height.
pub(super) fn card_height(status: Status) -> f32 {
    if status == Status::Doing { CARD_H + PROGRESS_H } else { CARD_H }
}

/// The text of the progress line: the first open step, else the last line of the work log (G-109).
pub(in crate::app) fn progress_text(t: &Task) -> Option<String> {
    if t.steps.is_empty() {
        let line = t.last_log.as_deref()?.lines().map(str::trim).find(|l| !l.is_empty())?;
        return Some(line.to_string());
    }
    let done = t.steps.iter().filter(|s| s.done).count();
    let count = format!("{done}/{}", t.steps.len());
    Some(match t.steps.iter().find(|s| !s.done) {
        Some(step) => format!("{count} · {}", step.text),
        None => count,
    })
}

/// The number of a step of the empty state (G-45).
pub(in crate::app) fn step_badge(n: u32, _cx: &gpui::App) -> impl IntoElement + use<> {
    let accent = theme::hex(theme::ACCENT);
    div()
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .bg(accent.opacity(0.15))
        .border_1()
        .border_color(accent.opacity(0.35))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(accent)
        .child(n.to_string())
}

/// A large icon on a gradient of the accent color, in two rings, for the empty states (G-78).
pub(in crate::app) fn hero_icon(icon: Icon) -> impl IntoElement {
    let accent = theme::hex(theme::ACCENT);
    let ring = |size: f32, alpha: f32| {
        div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(accent.opacity(alpha))
    };
    ring(112., 0.1).child(
        ring(84., 0.22).child(
            div()
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(accent, 0.),
                    linear_color_stop(theme::hex(theme::VIOLET), 1.),
                ))
                .shadow(theme::focus_glow(accent))
                .child(icon.large().text_color(gpui::white())),
        ),
    )
}

/// What the app knows about a card that is not in its `Task`.
pub(super) struct CardMarks {
    pub(super) unread: bool,
    pub(super) run: Option<gpui::AnyElement>,
    /// The tooltip of the mark that the workflow starts this card next.
    pub(super) next: Option<String>,
    /// Another card changes the same files (P-59).
    pub(super) conflict: Option<gpui::AnyElement>,
    /// The place in the merge queue (P-67).
    pub(super) queue: Option<gpui::AnyElement>,
    /// The start of the work: the active run, else the time the card came into its column.
    pub(super) since: i64,
    /// The label of "Approve". A card with a branch merges it (P-34) or opens a pull request (P-92).
    pub(super) approve_label: gpui::SharedString,
    /// The pull request of the card (P-92).
    pub(super) request: Option<gpui::AnyElement>,
    /// The reviewer agent approved the card in `review` (G-138).
    pub(super) approval: Option<gpui::AnyElement>,
    /// The cost of its agents (P-52).
    pub(super) cost: Option<gpui::AnyElement>,
    /// The plan of the card (G-179).
    pub(super) plan: Option<gpui::AnyElement>,
    /// The member of the team of the card (P-138).
    pub(super) member: Option<gpui::AnyElement>,
}

/// One card: ID and priority, the title, then tags and the owner.
/// A card in `review` has Approve and Request changes buttons (G-31).
pub(super) fn card(
    t: &Task,
    selected: bool,
    in_selection: bool,
    marks: CardMarks,
    actions_group: SharedString,
    cx: &mut Context<KartaroApp>,
) -> impl IntoElement + use<> {
    let CardMarks {
        unread,
        run: run_mark,
        next,
        conflict,
        queue,
        since,
        approve_label,
        request,
        approval,
        cost,
        plan,
        member,
    } = marks;
    let muted = cx.theme().muted_foreground;
    let next_mark = next.map(|tooltip| {
        let color = theme::status_color(Status::Doing, cx);
        let id = SharedString::from(format!("card-next-{actions_group}"));
        pill("Next".into(), color, cx).id(id).tooltip(tooltip_text(tooltip))
    });
    let accent_color = cx.theme().accent;
    let theme_radius = cx.theme().radius;
    let theme_ring = cx.theme().ring;
    let theme_border = cx.theme().border;
    let theme_popover = cx.theme().popover;
    let theme_muted = cx.theme().muted;
    let blocked = t.waiting;
    let mono = cx.theme().mono_font_family.clone();
    let accent = theme::hex(theme::ACCENT);
    let rest_shadow = theme::card_shadow(cx);
    let hover_shadow = theme::lifted_shadow(cx);
    let hover_border = muted.opacity(0.4);
    let mut meta = h_flex().gap_1().min_w_0().overflow_hidden();
    if t.human {
        meta = meta.child(pill(HUMAN.into(), muted, cx));
    }
    // A subtask shows its parent (P-30).
    if let Some(parent) = &t.parent {
        meta = meta.child(
            h_flex()
                .id(SharedString::from(format!("card-parent-{actions_group}")))
                .flex_none()
                .gap_0p5()
                .items_center()
                .text_xs()
                .text_color(muted)
                .tooltip(tooltip_text(format!("Subtask of {parent}")))
                .child(Icon::new(gpui_kit_assets::IconName::CornerDownRight).xsmall())
                .child(div().font_family(mono.clone()).child(parent.clone())),
        );
    }
    let crowded = plan.is_some()
        || t.code_stat.is_some()
        || t.children.1 > 0
        || (t.status != Status::Doing && !t.steps.is_empty());
    let (shown, more) = t.tags.split_at(shown_tags(&t.tags, crowded, member.is_some()));
    for tag in shown {
        meta = meta.child(tag_chip(&actions_group, tag, cx));
    }
    if !more.is_empty() {
        meta = meta.child(
            div()
                .id(SharedString::from(format!("card-tags-{actions_group}")))
                .flex_none()
                .text_xs()
                .text_color(muted)
                .tooltip(tooltip_text(format!("Tags: {}", more.join(", "))))
                .child(format!("+{}", more.len())),
        );
    }
    let owner = t.owner.as_ref().map(|o| owner_mark(o, SharedString::from(format!("owner-{actions_group}")), cx));
    let priority = t.priority.map(|p| {
        let term = format!("priority:P{p}");
        let hover = accent_color;
        let id = SharedString::from(format!("priority-filter-{actions_group}"));
        div()
            .id(id)
            .flex_none()
            .p_0p5()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .tooltip(tooltip_text(format!("Priority P{p}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let term = term.clone();
                this.filter_by_term(&term, window, cx);
            }))
            .child(priority_bars(p, cx))
    });
    let awaiting = t.status == Status::AwaitingHuman;
    let question = theme::question_color();
    let now_ts = now();
    let in_column_age = age(t.status_at, now_ts);
    let in_column = div()
        .id(SharedString::from(format!("card-age-{actions_group}")))
        .flex_none()
        .text_xs()
        .text_color(muted)
        .tooltip(tooltip_text(format!("{in_column_age} in {}", t.status.as_str())))
        .child(in_column_age);
    // The warning is only for a card in doing (P-15).
    let no_signal = match (t.status, &t.owner, t.lease_at) {
        (Status::Doing, Some(owner), Some(lease)) if lease_expired(lease, now_ts) => {
            let warning = cx.theme().warning;
            Some(
                div()
                    .id(SharedString::from(format!("card-nosignal-{actions_group}")))
                    .flex_none()
                    .tooltip(tooltip_text(format!(
                        "No signal from {owner} for {}. Open the card and select Release.",
                        age(lease, now_ts)
                    )))
                    .child(Icon::new(gpui_kit_assets::IconName::Clock).xsmall().text_color(warning)),
            )
        }
        _ => None,
    };
    let doing = t.status == Status::Doing;
    let progress = doing.then(|| progress_line(t, since, now_ts, &actions_group, cx));
    // A card in doing shows its steps and its time in the progress line.
    let steps = (!doing && !t.steps.is_empty()).then(|| {
        let done = t.steps.iter().filter(|s| s.done).count();
        let all_done = done == t.steps.len();
        h_flex()
            .flex_none()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(if all_done { theme::hex(theme::GREEN) } else { muted })
            .child(Icon::new(gpui_kit_assets::IconName::ListChecks).xsmall())
            .child(div().child(format!("{done}/{}", t.steps.len())))
    });

    // The subtasks (P-30): the finished count and the total.
    let subtasks = (t.children.1 > 0).then(|| {
        let (done, total) = t.children;
        h_flex()
            .id(SharedString::from(format!("card-subtasks-{actions_group}")))
            .flex_none()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(if done == total { theme::hex(theme::GREEN) } else { muted })
            .tooltip(tooltip_text(format!("Subtasks: {done} of {total} finished")))
            .child(Icon::new(gpui_kit_assets::IconName::ListTree).xsmall())
            .child(div().child(format!("{done}/{total}")))
    });

    // The size of the latest code round (G-80), and a check mark when its check passed (P-29).
    let checked = t.checked;
    let code = t.code_stat.map(|(added, removed)| {
        let mut text = format!("Code: {added} lines added, {removed} removed");
        if let Some(check) = &t.check {
            text += &format!(" · {}", check.text());
        } else if checked {
            text += ". The check passed.";
        }
        h_flex()
            .id(SharedString::from(format!("card-code-{actions_group}")))
            .flex_none()
            .gap_1()
            .items_center()
            .tooltip(tooltip_text(text))
            .child(crate::app::code::stat(added, removed, cx))
            .children(t.check.as_ref().map(|c| crate::app::code::check_icon(c, cx)))
            .when(checked, |d| {
                d.child(Icon::new(gpui_kit_assets::IconName::CircleCheck).xsmall().text_color(theme::hex(theme::GREEN)))
            })
    });

    let review = (t.status == Status::Review).then(|| {
        let approve = t.reference.clone();
        let request = t.reference.clone();
        h_flex()
            .flex_none()
            .gap_1()
            .when(!selected, |d| d.opacity(0.45).group_hover(actions_group.clone(), |s| s.opacity(1.)))
            .child(
                Button::new(("approve-card", t.id as u64))
                    .icon(IconName::Check)
                    .ghost()
                    .xsmall()
                    .tooltip(format!("{approve_label} (Shift+A)"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let reference = approve.clone();
                        this.approve(&reference, window, cx);
                    })),
            )
            .child(
                Button::new(("request-card", t.id as u64))
                    .icon(gpui_kit_assets::IconName::MessageSquare)
                    .ghost()
                    .xsmall()
                    .tooltip("Request changes (Shift+R)")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let reference = request.clone();
                        this.request_changes_from_card(&reference, window, cx);
                    })),
            )
    });

    // The title shows a tooltip with the full text only when two lines cut it (G-41).
    let title_truncated = Rc::new(Cell::new(false));
    let title_text: SharedString = crate::app::widgets::plain_title(&t.title).into();
    let title_tooltip = title_text.clone();
    let title_measure = title_text.clone();
    let title_cell = title_truncated.clone();
    let title = div()
        .id(SharedString::from(format!("card-title-{actions_group}")))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .when(blocked, |d| d.text_color(muted))
        .h(px(TITLE_H))
        .line_height(px(TITLE_H / 2.))
        .line_clamp(2)
        .text_ellipsis()
        .on_prepaint(move |bounds, window, _| {
            let style = window.text_style();
            let run = style.to_run(title_measure.len());
            let font_size = style.font_size.to_pixels(window.rem_size());
            let lines = window.text_system().shape_text(
                title_measure.clone(),
                font_size,
                &[run],
                Some(bounds.size.width),
                None,
            );
            let lines = lines.map_or(0, |l| l.iter().map(|l| l.wrap_boundaries().len() + 1).sum());
            title_cell.set(lines > 2);
        })
        .tooltip(move |window, cx| {
            if title_truncated.get() {
                Tooltip::new(title_tooltip.clone()).build(window, cx)
            } else {
                cx.new(|_| EmptyTooltip).into()
            }
        })
        .child(title_text);

    let waiting_id = SharedString::from(format!("card-waiting-{actions_group}"));
    let unread_id = SharedString::from(format!("card-unread-{actions_group}"));
    let background = if in_selection {
        theme_popover.blend(accent.opacity(0.12))
    } else if awaiting {
        theme_popover.blend(question.opacity(0.06))
    } else if blocked {
        theme_muted
    } else {
        theme_popover
    };
    let border = if selected {
        theme_ring
    } else if in_selection {
        accent.opacity(0.7)
    } else if awaiting {
        question.opacity(0.35)
    } else if blocked {
        muted.opacity(0.45)
    } else {
        theme_border
    };
    h_flex()
        .group(actions_group)
        .size_full()
        .rounded(theme_radius)
        .border_1()
        .border_color(border)
        .bg(background)
        .shadow(match (selected, blocked) {
            (true, _) => theme::focus_glow(theme_ring),
            (false, true) => Vec::new(),
            (false, false) => rest_shadow,
        })
        .when(!selected, |d| d.hover(move |d| d.border_color(hover_border).shadow(hover_shadow)))
        .cursor_pointer()
        .overflow_hidden()
        // A card that waits is flat, with a dashed border. Its text keeps its contrast (G-129).
        .when(blocked, |d| d.border_dashed())
        .relative()
        .when(awaiting, |d| d.child(attention_bar(question)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .px_3()
                .py_2()
                .justify_between()
                .child(
                    h_flex()
                        .gap_1p5()
                        .h(px(18.))
                        .text_xs()
                        .text_color(muted)
                        .when(in_selection, |d| d.child(Icon::new(IconName::Check).xsmall().text_color(accent)))
                        .when(unread, |d| {
                            d.child(
                                div()
                                    .id(unread_id)
                                    .tooltip(tooltip_text("Changed by an agent"))
                                    .flex_none()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(accent)
                                    .shadow(vec![
                                        gpui::BoxShadow::new(px(0.), px(0.), accent.opacity(0.8)).blur_radius(px(5.)),
                                    ]),
                            )
                        })
                        .when(t.waiting, |d| {
                            let mut parts = Vec::new();
                            if !t.waits_on.is_empty() {
                                parts.push(format!("Waits on {}", t.waits_on.join(", ")));
                            }
                            if !t.waits_on_plans.is_empty() {
                                parts.push(format!("Waits on {}", t.plans_text()));
                            }
                            if t.children.0 < t.children.1 {
                                parts.push("Waits on its subtasks".to_string());
                            }
                            if let Some(hold) = &t.plan_change_hold {
                                parts.push(hold.clone());
                            }
                            let waits =
                                if parts.is_empty() { "Waits on another task".to_string() } else { parts.join(". ") };
                            d.child(
                                div()
                                    .id(waiting_id)
                                    .tooltip(tooltip_text(waits))
                                    .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall()),
                            )
                        })
                        .child(div().flex_1().truncate().font_family(mono).child(t.reference.clone()))
                        .when_some(next_mark, |d, mark| d.child(mark))
                        .children(review)
                        .children(cost)
                        .children(priority),
                )
                .child(title)
                .child(
                    h_flex()
                        .gap_2()
                        .h(px(18.))
                        // Outside `meta`, which clips its end on a full card.
                        .children(plan)
                        .child(div().flex_1().min_w_0().child(meta))
                        .children(code)
                        .children(approval)
                        .children(subtasks)
                        .children(steps)
                        .children(conflict)
                        .children(queue)
                        .children(request)
                        .children(run_mark)
                        .children(no_signal)
                        .when(!doing, |d| d.child(in_column))
                        .children(member)
                        .children(owner),
                )
                .children(progress),
        )
}

/// The last line of a card in Doing: a thin bar of the steps, the current step and the time of work (G-109).
fn progress_line(t: &Task, since: i64, now: i64, id: &SharedString, cx: &gpui::App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let text = progress_text(t);
    let done = t.steps.iter().filter(|s| s.done).count();
    let part = done as f32 / t.steps.len().max(1) as f32;
    let color = theme::status_color(Status::Doing, cx);
    let time = age(since, now);
    v_flex()
        .h(px(PROGRESS_H - 2.))
        .gap_0p5()
        .child(
            div()
                .w_full()
                .flex_none()
                .h(px(3.))
                .rounded_full()
                .when(!t.steps.is_empty(), |d| d.bg(muted.opacity(0.2)))
                .child(div().h_full().w(gpui::relative(part)).rounded_full().bg(color)),
        )
        .child(
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(
                    div()
                        .id(SharedString::from(format!("card-progress-{id}")))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(text.clone().unwrap_or_else(|| "No progress reported yet".into()))
                        .when_some(text, |d, text| d.tooltip(tooltip_text(text))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("card-work-time-{id}")))
                        .flex_none()
                        .tooltip(tooltip_text(format!("Working for {time}")))
                        .child(time),
                ),
        )
}

/// A small rounded label in `color` on a tint of `color`, for tags (G-78).
pub(in crate::app) fn pill(text: SharedString, color: gpui::Hsla, cx: &gpui::App) -> gpui::Div {
    div()
        .flex_none()
        .px_1p5()
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_color(color, cx))
        .child(div().min_w_0().truncate().child(text))
}

/// The bar on the left of a card with a question. It is inside the card, away from the round corners (G-133).
pub(in crate::app) fn attention_bar(color: gpui::Hsla) -> gpui::Div {
    div().absolute().left(px(4.)).top(px(10.)).bottom(px(10.)).w(px(3.)).rounded_full().bg(color)
}

impl KartaroApp {
    /// The mark of the plan of a card: its number. A click opens the progress of the plan (G-179).
    pub(super) fn plan_mark(&self, t: &Task, base: &str, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (id, project_id) = (t.plan?, t.project_id);
        // The views of all the projects do not have the goals of all the plans.
        let tooltip = match self.project_plans.iter().find(|p| p.plan.id == id) {
            Some(p) if t.plan_review => {
                format!("Final review of Plan #{id}: {}", p.plan.goal.lines().next().unwrap_or_default())
            }
            Some(p) => format!("Plan #{id}: {}", p.plan.goal.lines().next().unwrap_or_default()),
            None if t.plan_review => format!("Final review of Plan #{id}"),
            None => format!("Plan #{id}"),
        };
        let hover = cx.theme().accent;
        let mark = h_flex()
            .id(SharedString::from(format!("card-plan-{base}")))
            .flex_none()
            .gap_0p5()
            .items_center()
            .rounded(px(4.))
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .tooltip(tooltip_text(tooltip))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_plan_of_card(id, project_id, window, cx);
            }))
            .child(Icon::new(gpui_kit_assets::IconName::ListOrdered).xsmall())
            .child(div().font_family(cx.theme().mono_font_family.clone()).child(if t.plan_review {
                format!("Review #{id}")
            } else {
                format!("#{id}")
            }));
        Some(mark.into_any_element())
    }
}

/// A tag chip of a card, in the color of the tag. A click toggles `tag:<tag>` in the filter box (G-33).
fn tag_chip(base: &SharedString, tag: &str, cx: &mut Context<KartaroApp>) -> gpui::Stateful<gpui::Div> {
    let term = format!("tag:{tag}");
    let color = theme::tag_color(tag);
    let id = SharedString::from(format!("tag-filter-{base}-{tag}"));
    pill(tag.to_string().into(), color, cx)
        .id(id)
        .cursor_pointer()
        .hover(move |d| d.bg(color.opacity(0.26)))
        .tooltip(tooltip_text(format!("Filter by tag:{tag}")))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            let term = term.clone();
            this.filter_by_term(&term, window, cx);
        }))
}
