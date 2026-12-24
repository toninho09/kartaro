//! The dialog of a schedule (P-47, G-118).

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::switch::Switch;
use gpui_component::time_field::{TimeField, TimeFieldState};
use gpui_component::{ActiveTheme, Sizable, WindowExt, h_flex, v_flex};
use kartaro_core::config::RunMode;
use kartaro_core::schedule::{Time, civil, hour_start, local_date, local_hour, local_zone};
use kartaro_core::{Actor, AgentChoice, CardTemplate, Error, ScheduleAction, ScheduleDraft, Timing, now};

use super::date_field::{DateField, time_field};
use crate::app::agent_picker::{AgentMenu, AgentPicker};
use crate::app::detail::{priority_menu, segment};
use crate::app::dialogs::{DialogSpec, PendingDiscard};
use crate::app::{KartaroApp, list_value, section_label};
use crate::theme::px;

const FORM_W: f32 = 560.;
/// Monday is the first day. 0 = Sunday.
const DAYS: [(u8, &str, &str); 7] = [
    (1, "day-1", "Mon"),
    (2, "day-2", "Tue"),
    (3, "day-3", "Wed"),
    (4, "day-4", "Thu"),
    (5, "day-5", "Fri"),
    (6, "day-6", "Sat"),
    (0, "day-0", "Sun"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum When {
    Once,
    Weekly,
    Every,
    Cron,
}

/// The state of the dialog of a schedule.
pub(in crate::app) struct ScheduleForm {
    project: String,
    id: Option<i64>,
    name: Entity<InputState>,
    /// `true`: run an agent. `false`: create a card.
    agent: bool,
    title: Entity<InputState>,
    /// The description of the card.
    description: Entity<TextareaState>,
    tags: Entity<InputState>,
    priority: Option<u8>,
    backlog: bool,
    card_picker: Entity<AgentPicker>,
    prompt: Entity<TextareaState>,
    agent_picker: Entity<AgentPicker>,
    /// How the agent works. `None`: the default of the agent.
    mode: Option<RunMode>,
    when: When,
    date: DateField,
    days: Vec<u8>,
    time: Entity<TimeFieldState>,
    hours: Entity<InputState>,
    /// The first start of the interval.
    start: DateField,
    cron: Entity<InputState>,
    catch_up: bool,
    overlap: bool,
    error: Option<String>,
    /// `values` at the start.
    saved: String,
    /// The next starts below the time follow the fields.
    _changes: Vec<Subscription>,
}

impl ScheduleForm {
    /// All the values as text, to find a change.
    fn values(&self, cx: &gpui::App) -> String {
        let inputs =
            [&self.name, &self.title, &self.tags, &self.hours, &self.cron].map(|i| i.read(cx).value().to_string());
        let areas = [&self.description, &self.prompt].map(|i| i.read(cx).value().to_string());
        let choices = [&self.card_picker, &self.agent_picker].map(|p| p.read(cx).choice.clone());
        let marks =
            (self.agent, self.mode, self.priority, self.backlog, self.when, &self.days, self.catch_up, self.overlap);
        let dates = [&self.date, &self.start].map(|f| f.value(cx).ok());
        let time = self.time.read(cx).time();
        format!("{inputs:?}{areas:?}{choices:?}{marks:?}{dates:?}{time}")
    }

    fn timing(&self, cx: &App) -> Result<Timing, Error> {
        Ok(match self.when {
            When::Once => Timing::Once(self.date.value(cx)?),
            When::Weekly => {
                let time = self.time.read(cx).time();
                Timing::Weekly { days: self.days.clone(), hour: time.hour() as u8, minute: time.minute() as u8 }
            }
            When::Every => {
                let hours = self.hours.read(cx).value().trim().parse();
                let hours = hours.map_err(|_| Error::Invalid("the interval must be 1 to 8760 hours".into()))?;
                Timing::Every { hours, start: self.start.value(cx)? }
            }
            When::Cron => Timing::Cron(self.cron.read(cx).value().trim().to_string()),
        })
    }

    /// The next 3 starts. `None`: the values are not correct, or no start comes.
    fn next_starts(&self, cx: &App) -> Option<String> {
        let (timing, tz) = (self.timing(cx).ok()?, local_zone());
        timing.check().ok()?;
        let starts = std::iter::successors(timing.next(now(), &tz), |at| timing.next(*at, &tz));
        let starts: Vec<String> =
            starts.take(3).map(|at| civil(at, &tz).strftime("%a, %b %-d %H:%M").to_string()).collect();
        (!starts.is_empty()).then(|| format!("Next: {}", starts.join(" · ")))
    }

    fn draft(&self, cx: &gpui::App) -> Result<ScheduleDraft, Error> {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let action = if self.agent {
            ScheduleAction::Agent {
                choice: self.agent_picker.read(cx).choice.clone(),
                mode: self.mode,
                prompt: self.prompt.read(cx).value().to_string(),
            }
        } else {
            ScheduleAction::Card(CardTemplate {
                title: text(&self.title),
                description: self.description.read(cx).value().to_string(),
                tags: list_value(&self.tags, cx),
                priority: self.priority,
                backlog: self.backlog,
                choice: self.card_picker.read(cx).choice.clone(),
            })
        };
        let timing = self.timing(cx)?;
        let mut name = text(&self.name);
        if name.is_empty() && !self.agent {
            name = text(&self.title);
        }
        Ok(ScheduleDraft { name, action, timing, catch_up: self.catch_up, overlap: self.overlap })
    }
}

impl KartaroApp {
    /// Opens the dialog of a new schedule, or of the schedule `id` of the project. `at`: a new schedule starts
    /// one time, at this time.
    pub(in crate::app) fn open_schedule(
        &mut self,
        id: Option<i64>,
        at: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.project().map(|p| p.key.clone()) else { return };
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            return self.open_discard(PendingDiscard::Close, window, cx);
        }
        let old = id.and_then(|id| self.schedules.list.iter().find(|(s, _)| s.id == id)).map(|(s, _)| s.draft.clone());
        if id.is_some() && old.is_none() {
            return;
        }
        let spec = DialogSpec {
            width: FORM_W,
            title: |app, _, _| {
                let form = app.schedule_form.as_ref();
                let verb = if form.is_some_and(|f| f.id.is_some()) { "Schedule" } else { "New schedule" };
                let key = form.map(|f| f.project.clone()).unwrap_or_default();
                let project = app.projects.iter().find(|p| p.key == key).map_or(key, |p| p.name.clone());
                div().child(format!("{verb}: {project}")).into_any_element()
            },
            body: |app, _, cx| app.render_schedule_form(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);

        let draft = old.unwrap_or_else(|| ScheduleDraft {
            name: String::new(),
            action: ScheduleAction::Card(CardTemplate::default()),
            timing: at.map_or(Timing::Weekly { days: vec![1, 2, 3, 4, 5], hour: 9, minute: 0 }, Timing::Once),
            catch_up: true,
            overlap: false,
        });
        let agent = matches!(draft.action, ScheduleAction::Agent { .. });
        let (card, choice, mode, prompt) = match draft.action {
            ScheduleAction::Card(card) => (card, AgentChoice::default(), None, String::new()),
            ScheduleAction::Agent { choice, mode, prompt } => (CardTemplate::default(), choice, mode, prompt),
        };
        // The other kinds of time start with useful values.
        let (now, tz) = (now(), local_zone());
        // The next full hour of the local time. Some zones are not at a full hour from UTC.
        let hour = hour_start(local_date(now, &tz), local_hour(now, &tz), &tz) + 3600;
        let (mut date, mut start) = (hour, hour);
        let (mut days, mut time) = (vec![1, 2, 3, 4, 5], (9, 0));
        let (mut hours, mut cron) = ("24".to_string(), "0 9 1 * *".to_string());
        let when = match draft.timing {
            Timing::Once(at) => {
                date = at;
                When::Once
            }
            Timing::Weekly { days: d, hour, minute } => {
                (days, time) = (d, (hour, minute));
                When::Weekly
            }
            Timing::Every { hours: n, start: at } => {
                (hours, start) = (n.to_string(), at);
                When::Every
            }
            Timing::Cron(text) => {
                cron = text;
                When::Cron
            }
        };
        let mut input = |value: String, placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let name = input(draft.name, "A name for the schedule");
        let title = input(card.title, "Update the dependencies");
        let tags = input(card.tags.join(", "), "deps, chore");
        let hours = input(hours, "24");
        let cron = input(cron, "minute hour day month weekday");
        let mut area = |value: String, placeholder: &'static str| {
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).placeholder(placeholder).default_value(value))
        };
        let description = area(card.description, "What must the card do?");
        let prompt = area(prompt, "What must the agent do?");
        let card_picker = AgentPicker::new(AgentMenu::OrEmpty("Workflow"), window, cx);
        card_picker.update(cx, |p, cx| p.sync(&card.choice, None, Some(&project), cx));
        let agent_picker = AgentPicker::new(AgentMenu::OrEmpty("Default agent"), window, cx);
        agent_picker.update(cx, |p, cx| p.sync(&choice, Some(RunMode::Headless), Some(&project), cx));
        name.update(cx, |s, cx| s.focus(window, cx));
        let (date, start) = (DateField::new(date, false, window, cx), DateField::new(start, true, window, cx));
        let time = time_field(Time::constant(time.0 as i8, time.1 as i8, 0, 0), window, cx);
        let typed = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        };
        let mut changes = vec![typed(&hours, cx), typed(&cron, cx), cx.observe(&time, |_, _, cx| cx.notify())];
        changes.extend(date.observe(cx));
        changes.extend(start.observe(cx));
        let mut form = ScheduleForm {
            project,
            id,
            name,
            agent,
            title,
            description,
            tags,
            priority: card.priority,
            backlog: card.backlog,
            card_picker,
            prompt,
            agent_picker,
            mode,
            when,
            date,
            days,
            time,
            hours,
            start,
            cron,
            catch_up: draft.catch_up,
            overlap: draft.overlap,
            error: None,
            saved: String::new(),
            _changes: changes,
        };
        form.saved = form.values(cx);
        self.schedule_form = Some(form);
        cx.notify();
    }

    pub(in crate::app) fn schedule_has_changes(&self, cx: &gpui::App) -> bool {
        self.schedule_form.as_ref().is_some_and(|f| f.values(cx) != f.saved)
    }

    /// Changes a value of the form that is not a text field.
    fn edit_schedule(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ScheduleForm)) {
        if let Some(form) = &mut self.schedule_form {
            f(form);
            form.error = None;
            cx.notify();
        }
    }

    fn save_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.schedule_form else { return };
        let (project, id) = (form.project.clone(), form.id);
        let saved = form.draft(cx).and_then(|draft| {
            self.try_write(cx, |svc| svc.save_schedule(&Actor::Human, &project, id, draft, &local_zone()))
        });
        match saved {
            Ok(_) => {
                self.schedule_form = None;
                window.close_dialog(cx);
            }
            Err(e) => self.edit_schedule(cx, |f| f.error = Some(e.to_string())),
        }
    }

    fn ask_delete_schedule(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.delete_schedule(id, window, cx);
        };
        let note = "Its history goes away. Its cards stay. You cannot undo this.";
        self.ask_delete("Delete the schedule?", note, "Delete", run, window, cx);
    }

    fn delete_schedule(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match self.try_write(cx, |svc| svc.delete_schedule(&Actor::Human, id)) {
            Ok(_) => {
                self.schedule_form = None;
                window.close_dialog(cx);
            }
            Err(e) => self.edit_schedule(cx, |f| f.error = Some(e.to_string())),
        }
    }

    fn render_schedule_form(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(form) = &self.schedule_form else { return div().into_any_element() };
        let (muted, danger, track, radius) =
            (cx.theme().muted_foreground, cx.theme().danger, cx.theme().muted, cx.theme().radius);
        let bar = move || h_flex().flex_none().p(px(2.)).rounded(radius).bg(track);
        let field = |label: &'static str, value: AnyElement, cx: &Context<Self>| {
            v_flex().gap_1p5().child(section_label(label, cx)).child(value)
        };

        let action = bar()
            .child(
                segment("action-card", "Create a card", !form.agent, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.edit_schedule(cx, |f| f.agent = false))),
            )
            .child(
                segment("action-agent", "Run an agent", form.agent, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.edit_schedule(cx, |f| f.agent = true))),
            );
        let content = if form.agent {
            let mut modes = bar();
            for (id, label, mode) in [
                ("mode-default", "Default", None),
                ("mode-acp", "Conversation", Some(RunMode::Acp)),
                ("mode-headless", "Headless", Some(RunMode::Headless)),
            ] {
                modes = modes.child(
                    segment(id, label, form.mode == mode, cx)
                        .on_click(cx.listener(move |this, _, _, cx| this.edit_schedule(cx, |f| f.mode = mode))),
                );
            }
            let note = "The agent works in the folder of the project, and it has no card. \
                        It uses a slot of the workflow. {project_instructions} in the prompt adds the instructions \
                        of the project.";
            v_flex()
                .gap_4()
                .child(field("Prompt", Textarea::new(&form.prompt).into_any_element(), cx))
                .child(field("Agent", form.agent_picker.clone().into_any_element(), cx))
                .child(field("Works in", modes.into_any_element(), cx))
                .child(div().text_xs().text_color(muted).child(note))
        } else {
            let priority = priority_menu(form.priority, |this, p, cx| this.edit_schedule(cx, |f| f.priority = p), cx);
            let column = bar()
                .child(
                    segment("column-todo", "Todo", !form.backlog, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.edit_schedule(cx, |f| f.backlog = false))),
                )
                .child(
                    segment("column-backlog", "Backlog", form.backlog, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.edit_schedule(cx, |f| f.backlog = true))),
                );
            v_flex()
                .gap_4()
                .child(field("Title", Input::new(&form.title).into_any_element(), cx))
                .child(field("Description", Textarea::new(&form.description).into_any_element(), cx))
                .child(
                    h_flex()
                        .items_start()
                        .gap_4()
                        .child(field("Tags", Input::new(&form.tags).small().into_any_element(), cx).flex_1())
                        .child(field("Priority", priority, cx))
                        .child(field("Column", column.into_any_element(), cx)),
                )
                .child(field("Agent", form.card_picker.clone().into_any_element(), cx))
        };

        let kinds = [
            (When::Weekly, "when-weekly", "Days"),
            (When::Every, "when-every", "Interval"),
            (When::Once, "when-once", "One time"),
            (When::Cron, "when-cron", "Cron"),
        ];
        let kinds = bar().children(kinds.map(|(when, id, label)| {
            segment(id, label, form.when == when, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.edit_schedule(cx, |f| f.when = when)))
        }));
        let small = |input: &Entity<InputState>, w: f32| div().w(px(w)).child(Input::new(input).small());
        let word = |text: &'static str| div().flex_none().text_sm().text_color(muted).child(text);
        let next = form.next_starts(cx).map(|text| div().text_xs().text_color(muted).child(text));
        let timing = match form.when {
            When::Weekly => h_flex()
                .gap_2()
                .child(bar().children(DAYS.map(|(day, id, label)| {
                    segment(id, label, form.days.contains(&day), cx).px_2().on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.edit_schedule(cx, |f| match f.days.iter().position(|d| *d == day) {
                                Some(i) => {
                                    f.days.remove(i);
                                }
                                None => {
                                    f.days.push(day);
                                    f.days.sort_unstable();
                                }
                            })
                        },
                    ))
                })))
                .child(word("at"))
                .child(TimeField::new(&form.time).small()),
            When::Every => h_flex()
                .gap_2()
                .child(word("Every"))
                .child(small(&form.hours, 64.))
                .child(word("hours, from"))
                .child(form.start.render("interval-start", cx)),
            When::Once => h_flex().gap_2().child(word("At")).child(form.date.render("once-at", cx)),
            When::Cron => h_flex()
                .gap_2()
                .child(small(&form.cron, 200.))
                .child(div().text_xs().text_color(muted).child("minute hour day month weekday")),
        };
        let option =
            |switch: Switch, text: &'static str| h_flex().gap_2().child(switch).child(div().text_sm().child(text));
        let options = v_flex()
            .gap_2()
            .child(option(
                Switch::new("schedule-catch-up").checked(form.catch_up).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        let on = *on;
                        this.edit_schedule(cx, |f| f.catch_up = on)
                    },
                )),
                "Start late, one time, when Kartaro was closed at the set time",
            ))
            .child(option(
                Switch::new("schedule-overlap").checked(form.overlap).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        let on = *on;
                        this.edit_schedule(cx, |f| f.overlap = on)
                    },
                )),
                "Start also when the last card or agent is not finished",
            ));
        let delete = form.id.map(|id| {
            Button::new("schedule-delete")
                .label("Delete")
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| this.ask_delete_schedule(id, window, cx)))
        });
        v_flex()
            .gap_4()
            .py_1()
            .child(field("Name", Input::new(&form.name).into_any_element(), cx))
            .child(field("Action", h_flex().child(action).into_any_element(), cx))
            .child(content)
            .child(field(
                "Time",
                v_flex().gap_2().child(h_flex().child(kinds)).child(timing).children(next).into_any_element(),
                cx,
            ))
            .child(options)
            .children(
                form.error.clone().map(|e| div().text_sm().text_color(crate::theme::text_color(danger, cx)).child(e)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .children(delete)
                    .child(div().flex_1())
                    .child(
                        Button::new("schedule-cancel")
                            .label("Cancel")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("schedule-save")
                            .label("Save")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.save_schedule(window, cx))),
                    ),
            )
            .into_any_element()
    }
}
