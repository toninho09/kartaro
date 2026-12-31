//! The fields of the task dialog: steps, parent, subtasks and dependencies.
//! Doc: docs/gui/task-dialog/fields.md

use kartaro_core::PlanContext;

use super::*;

impl KartaroApp {
    /// Adds a step from the step input to the checklist of the open task.
    pub(in crate::app) fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.step_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.steps.push(Step { text, done: false });
        self.step_input.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// Marks a step of the open task as done or not done.
    fn set_step_done(&mut self, index: usize, done: bool, cx: &mut Context<Self>) {
        if let Some(step) = self.steps.get_mut(index) {
            step.done = done;
            cx.notify();
        }
    }

    /// Removes a step of the open task.
    fn remove_step(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.steps.len() {
            self.steps.remove(index);
            cx.notify();
        }
    }

    /// The checklist of the open task: a checkbox for each step, a field and "Add", and a remove button.
    pub(super) fn steps_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = v_flex().w_full().gap_1();
        for (i, step) in self.steps.iter().enumerate() {
            list = list.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Checkbox::new(("step", i))
                            .checked(step.done)
                            .label(step.text.clone())
                            .on_click(cx.listener(move |this, value: &bool, _, cx| this.set_step_done(i, *value, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new(("remove-step", i))
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .tooltip("Remove step")
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_step(i, cx))),
                    ),
            );
        }
        list.child(
            h_flex().gap_2().child(div().flex_1().child(Input::new(&self.step_input).small())).child(
                Button::new("add-step")
                    .icon(IconName::Plus)
                    .label("Add")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.add_step(window, cx))),
            ),
        )
        .into_any_element()
    }

    /// The "Parent" field. The ID is a link to the parent task.
    pub(super) fn parent_field(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap_1()
            .child(Input::new(&self.parent_input).small())
            .children(t.parent.as_deref().map(|p| ref_links([(p, None)], cx)))
            .into_any_element()
    }

    /// The "Subtasks" field: a link for each subtask, with its status, and "Add subtask".
    pub(super) fn subtasks_field(&self, d: &TaskDetail, cx: &mut Context<Self>) -> AnyElement {
        let reference = d.task.reference.clone();
        let add = Button::new("add-subtask")
            .icon(gpui_kit_assets::IconName::Plus)
            .label("Add subtask")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_new_card(Status::Todo, Some(reference.clone()), window, cx);
            }));
        let mut list = v_flex().w_full().gap_0p5();
        if !d.subtasks.is_empty() {
            let (done, total) = d.task.children;
            list = list
                .child(muted(format!("{done} of {total} finished"), cx))
                .child(ref_links(d.subtasks.iter().map(|t| (t.reference.as_str(), Some(t.status))), cx));
        }
        list.child(h_flex().child(add)).into_any_element()
    }

    /// The "Waits on" field. The IDs are links to the tasks. With `waiting`, a warning shows under it.
    pub(super) fn waits_field(&self, t: Option<&Task>, cx: &mut Context<Self>) -> AnyElement {
        let refs = t.map_or(&[][..], |t| &t.waits_on);
        let note = t.filter(|t| t.waiting).map(|t| match t.plans_text() {
            plans if plans.is_empty() => "Waits on tasks or subtasks that are not finished".to_string(),
            plans => format!("Waits on {plans}"),
        });
        v_flex()
            .w_full()
            .gap_1()
            .child(Input::new(&self.waits_input).small())
            .when(!refs.is_empty(), |d| d.child(ref_links(refs.iter().map(|r| (r.as_str(), None)), cx)))
            .when_some(note, |d, note| {
                d.child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .text_color(theme::text_color(cx.theme().warning, cx))
                        .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall())
                        .child(note),
                )
            })
            .into_any_element()
    }
}

/// The visible IDs as links. A click opens the task dialog of that task. A status shows as a dot.
// A click opens the dependency, also when that task is not on the board.
pub(super) fn ref_links<'a>(
    refs: impl IntoIterator<Item = (&'a str, Option<Status>)>,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let app = cx.weak_entity();
    let mut row = h_flex().flex_wrap().gap_1();
    for (reference, status) in refs {
        let mark = match status {
            Some(s) => theme::status_icon(s, cx).xsmall().into_any_element(),
            None => Icon::new(gpui_kit_assets::IconName::Link).xsmall().into_any_element(),
        };
        row = row.child(ref_chip(reference.to_string(), reference.to_string().into(), mark, app.clone(), cx));
    }
    row.into_any_element()
}

/// A link to a task: the reference and a status dot or a link icon. A click opens the dialog of the task.
pub(super) fn ref_chip(
    id: impl Into<ElementId>,
    reference: SharedString,
    mark: AnyElement,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> AnyElement {
    let hover_bg = cx.theme().accent;
    let target = reference.to_string();
    div()
        .id(id)
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .text_sm()
        .text_color(cx.theme().primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            let _ = app.update(cx, |this, cx| this.open_reference(&target, window, cx));
        })
        .child(h_flex().gap_1().items_center().child(mark).child(reference))
        .into_any_element()
}

/// The plan of the card: its number, its goal and the position of the card. A click opens the plan.
// The human opens the plan of the card with one click.
pub(super) fn plan_link(
    plan: &PlanContext,
    project_id: i64,
    plan_review: bool,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let id = plan.id;
    let hover_bg = cx.theme().accent;
    let goal = plan.goal.lines().next().unwrap_or_default().to_string();
    h_flex()
        .id("detail-plan")
        .min_w_0()
        .gap_1p5()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .text_sm()
        .text_color(cx.theme().primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip(tooltip_text(plan.goal.clone()))
        .on_click(cx.listener(move |this, _, window, cx| this.open_plan_of_card(id, project_id, window, cx)))
        .child(div().flex_none().child(format!("#{id}")))
        .child(div().min_w_0().truncate().child(goal))
        .child(div().flex_none().text_color(cx.theme().muted_foreground).child(if plan_review {
            "final review".to_string()
        } else {
            format!("card {} of {}", plan.position, plan.total)
        }))
        .into_any_element()
}

/// A property row: an icon and a fixed-width label, then the value.
// Every action has a button or a field, so the user can do all work with the mouse.
pub(super) fn property(
    icon: Lucide,
    label: &'static str,
    value: AnyElement,
    cx: &Context<KartaroApp>,
) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_h(px(34.))
        .gap_2()
        .px_2()
        .rounded(cx.theme().radius)
        .hover(|d| d.bg(cx.theme().muted.opacity(0.6)))
        .child(
            h_flex()
                .w(px(LABEL_W))
                .flex_none()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Icon::new(icon).xsmall())
                .child(label),
        )
        .child(h_flex().flex_1().min_w_0().child(value))
}

/// The status in a tinted pill: the icon and the name, in the status color.
pub(super) fn status_pill(status: Status, cx: &App) -> impl IntoElement + use<> {
    let color = theme::status_color(status, cx);
    h_flex()
        .flex_none()
        .gap_1()
        .h(px(22.))
        .px_2()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_color(color, cx))
        .child(theme::status_icon(status, cx).xsmall())
        .child(status.label())
}
