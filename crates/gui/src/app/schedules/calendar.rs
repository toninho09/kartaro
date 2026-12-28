//! The calendar of the schedules of a project, by month and by week (G-119).

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, ScrollHandle, SharedString, Window, div, relative};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::schedules::{self, Entry, View, clock, day_entries, new_time};
use kartaro_core::now;
use kartaro_core::schedule::{Date, hour_start, local_date, local_hour, local_zone};

use super::state_icon;
use crate::app::KartaroApp;
use crate::app::detail::segment;
use crate::app::dialogs::DialogSpec;
use crate::app::tooltip_text;
use crate::theme;
use crate::theme::px;

const DAY_W: f32 = 440.;
const HOURS_W: f32 = 52.;
const HOUR_H: f32 = 44.;
const ENTRY_H: f32 = 20.;
const ENTRY_GAP: f32 = 2.;
/// The number of the day and the padding of a day of the month.
const DAY_HEAD: f32 = 30.;
/// The title bar, the header, the toolbar, the names of the days and the note.
const ABOVE_MONTH: f32 = 140.;
/// The week opens at this hour.
const FIRST_HOUR: usize = 8;
#[derive(Default)]
pub(super) struct Calendar {
    view: View,
    /// A day of the month or of the week. `None` = today.
    anchor: Option<Date>,
    data: schedules::Calendar,
    scroll: ScrollHandle,
    /// The day of the dialog.
    dialog_day: Option<Date>,
}

impl KartaroApp {
    pub(in crate::app) fn set_schedule_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.schedules.calendar.view = view;
        if view == View::Week {
            self.schedules.calendar.scroll.scroll_to_top_of_item(FIRST_HOUR);
        }
        self.fill_calendar();
        cx.notify();
    }

    /// Moves the calendar by months or weeks. 0 = today.
    fn move_calendar(&mut self, by: i64, cx: &mut Context<Self>) {
        let calendar = &mut self.schedules.calendar;
        let day = calendar.anchor.unwrap_or_else(|| local_date(now(), &local_zone()));
        calendar.anchor = (by != 0).then(|| calendar.view.moved(day, by));
        self.fill_calendar();
        cx.notify();
    }

    /// Calculates the entries. The render only reads them.
    pub(super) fn fill_calendar(&mut self) {
        let calendar = &mut self.schedules.calendar;
        let anchor = calendar.anchor.unwrap_or_else(|| local_date(now(), &local_zone()));
        calendar.data = schedules::Calendar::new(&self.schedules.list, calendar.view, anchor);
    }

    /// The current time and the current day move while the calendar shows. `true`: it shows.
    pub(in crate::app) fn tick_calendar(&mut self) -> bool {
        let shows = self.schedules_open() && self.schedules.calendar.view != View::List;
        if shows {
            self.fill_calendar();
        }
        shows
    }

    /// The choice of the view, and the period of the calendar.
    pub(super) fn render_schedule_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar;
        let views = [
            ("schedules-list", "List", View::List),
            ("schedules-month", "Month", View::Month),
            ("schedules-week", "Week", View::Week),
        ]
        .map(|(id, label, view)| {
            segment(id, label, calendar.view == view, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.set_schedule_view(view, cx)))
        });
        let title = calendar.data.title(calendar.view);
        let theme = cx.theme();
        let (track, radius, border) = (theme.muted, theme.radius, theme.border);
        let arrow = |id: &'static str, icon, tooltip: &'static str, by: i64| {
            Button::new(id)
                .icon(Icon::new(icon))
                .ghost()
                .small()
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, _, cx| this.move_calendar(by, cx)))
        };
        h_flex()
            .flex_none()
            .w_full()
            .px_4()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(border)
            .child(h_flex().flex_none().p(px(2.)).rounded(radius).bg(track).children(views))
            .when(calendar.view != View::List, |d| {
                d.child(arrow("calendar-back", Lucide::ChevronLeft, "Earlier", -1))
                    .child(
                        Button::new("calendar-today")
                            .label("Today")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.move_calendar(0, cx))),
                    )
                    .child(arrow("calendar-next", Lucide::ChevronRight, "Later", 1))
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            })
            .into_any_element()
    }

    /// The calendar. `None`: the list shows.
    pub(super) fn render_calendar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let grid = match self.schedules.calendar.view {
            View::List => return None,
            View::Month => self.render_month(window, cx),
            View::Week => self.render_week(cx),
        };
        let muted = cx.theme().muted_foreground;
        let note = div().flex_none().px_4().py_1p5().text_xs().text_color(muted).child(self.schedule_note());
        Some(v_flex().size_full().child(grid).child(note).into_any_element())
    }

    /// One entry. A click opens its schedule. `ix` makes the ID unique.
    fn render_entry(&self, e: &Entry, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (id, color, base) = (e.schedule, theme::tag_color(&e.name), cx.theme().background);
        let (text, tip) = e.texts(&self.names());
        h_flex()
            .id(SharedString::from(format!("entry-{ix}-{id}-{}", e.state.is_some())))
            .flex_none()
            .w_full()
            .h(px(ENTRY_H))
            .px_1p5()
            .gap_1()
            .rounded(px(4.))
            .border_1()
            .border_color(color.opacity(if e.state.is_some() { 0. } else { 0.6 }))
            // The fill is opaque: the line of the current time goes behind the text.
            .bg(if e.state.is_some() { base.blend(color.opacity(0.18)) } else { base })
            .hover(move |d| d.bg(base.blend(color.opacity(0.3))))
            .cursor_pointer()
            .text_xs()
            .children(e.state.map(|state| state_icon(state, cx)))
            .child(div().min_w_0().truncate().child(text))
            .tooltip(tooltip_text(tip))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The day below the entry makes a new schedule.
                cx.stop_propagation();
                this.open_schedule(Some(id), None, window, cx);
            }))
            .into_any_element()
    }

    fn render_month(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar.data;
        let (now, tz) = (now(), local_zone());
        let today = local_date(now, &tz);
        let Some(month) = calendar.days.get(6).map(|d| d.month()) else { return div().into_any_element() };
        let weeks = calendar.days.len() / 7;
        let height = f32::from(window.viewport_size().height) / theme::zoom() - ABOVE_MONTH;
        let fit = ((height / weeks as f32 - DAY_HEAD) / (ENTRY_H + ENTRY_GAP)).max(1.) as usize;
        let border = cx.theme().border;
        let mut rows = Vec::new();
        for week in 0..weeks {
            let mut cells = Vec::new();
            for ix in week * 7..week * 7 + 7 {
                let (day, entries) = (calendar.days[ix], &calendar.slots[ix]);
                let shown = if entries.len() > fit { fit - 1 } else { entries.len() };
                let items: Vec<AnyElement> = entries[..shown].iter().map(|e| self.render_entry(e, ix, cx)).collect();
                let more = entries.len() - shown;
                let muted = cx.theme().muted_foreground;
                let hover = cx.theme().muted.opacity(0.5);
                let more = (more > 0).then(|| {
                    div()
                        .id(("calendar-more", ix))
                        .flex_none()
                        .h(px(ENTRY_H))
                        .px_1p5()
                        .rounded(px(4.))
                        .text_xs()
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |d| d.bg(border))
                        .child(format!("+{more}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_calendar_day(day, window, cx);
                        }))
                });
                let new = new_time(day, now);
                cells.push(
                    v_flex()
                        .id(("calendar-day", ix))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .p_1()
                        .gap(px(ENTRY_GAP))
                        .border_b_1()
                        .border_color(border)
                        .when(ix % 7 > 0, |d| d.border_l_1())
                        .child(day_number(day, day == today, cx))
                        .when(day.month() != month, |d| d.opacity(0.45))
                        .children(items)
                        .children(more)
                        .when_some(new, |d, at| {
                            d.hover(move |d| d.bg(hover)).on_click(
                                cx.listener(move |this, _, window, cx| this.open_schedule(None, Some(at), window, cx)),
                            )
                        }),
                );
            }
            rows.push(div().flex().flex_1().min_h_0().w_full().children(cells));
        }
        let muted = cx.theme().muted_foreground;
        let names = calendar.days[..7].iter().map(|d| {
            div().flex_1().min_w_0().px_2().py_1().text_xs().text_color(muted).child(d.strftime("%a").to_string())
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(h_flex().flex_none().w_full().border_b_1().border_color(border).children(names))
            .children(rows)
            .into_any_element()
    }

    fn render_week(&self, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar.data;
        let (now, tz) = (now(), local_zone());
        let (today, this_hour) = (local_date(now, &tz), local_hour(now, &tz));
        let (border, muted, line) = (cx.theme().border, cx.theme().muted_foreground, cx.theme().danger);
        let hover = cx.theme().muted.opacity(0.5);
        let mut rows = Vec::new();
        for hour in 0..24_i8 {
            let mut cells = Vec::new();
            for (d, day) in calendar.days.iter().enumerate() {
                let ix = d * 24 + hour as usize;
                let items: Vec<AnyElement> = calendar.slots[ix].iter().map(|e| self.render_entry(e, ix, cx)).collect();
                let start = hour_start(*day, hour, &tz);
                let current = *day == today && hour == this_hour;
                cells.push(
                    v_flex()
                        .id(("calendar-hour", ix))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .p(px(2.))
                        .gap(px(ENTRY_GAP))
                        .border_l_1()
                        .border_color(border)
                        .when(current, |d| {
                            let part = (now - start) as f32 / 3600.;
                            d.child(div().absolute().left_0().right_0().top(relative(part)).h(px(2.)).bg(line))
                        })
                        .children(items)
                        .when(start > now, |d| {
                            d.hover(move |d| d.bg(hover)).on_click(cx.listener(move |this, _, window, cx| {
                                this.open_schedule(None, Some(start), window, cx);
                            }))
                        }),
                );
            }
            rows.push(
                div()
                    .flex()
                    .flex_none()
                    .w_full()
                    .min_h(px(HOUR_H))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOURS_W))
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{hour:02}:00")),
                    )
                    .children(cells),
            );
        }
        let names = calendar.days.iter().map(|d| {
            h_flex()
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1()
                .gap_1()
                .text_xs()
                .text_color(muted)
                .child(d.strftime("%a").to_string())
                .child(day_number(*d, *d == today, cx))
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .border_b_1()
                    .border_color(border)
                    .child(div().flex_none().w(px(HOURS_W)))
                    .children(names),
            )
            .child(
                v_flex()
                    .id("calendar-hours")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.schedules.calendar.scroll)
                    .children(rows),
            )
            .into_any_element()
    }

    /// Opens the dialog with all the starts of a day.
    fn open_calendar_day(&mut self, day: Date, window: &mut Window, cx: &mut Context<Self>) {
        let spec = DialogSpec {
            width: DAY_W,
            title: |app, _, _| {
                let day = app.schedules.calendar.dialog_day;
                div().child(day.map(|d| d.strftime("%A, %B %-d").to_string()).unwrap_or_default()).into_any_element()
            },
            body: |app, _, cx| app.render_calendar_day(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.schedules.calendar.dialog_day = Some(day);
        cx.notify();
    }

    fn render_calendar_day(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(day) = self.schedules.calendar.dialog_day else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let rows: Vec<AnyElement> = day_entries(&self.schedules.list, day)
            .iter()
            .enumerate()
            .map(|(ix, e)| {
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_none().w(px(40.)).text_xs().text_color(muted).child(clock(e.at)))
                    .child(div().flex_1().min_w_0().child(self.render_entry(e, ix, cx)))
                    .child(div().flex_none().w(px(60.)).text_xs().text_color(muted).child(e.result()))
                    .into_any_element()
            })
            .collect();
        v_flex().w_full().gap_1().children(rows).into_any_element()
    }
}

/// The number of a day. Today has a filled circle.
fn day_number(day: Date, today: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded_full()
        .text_xs()
        .when(today, |d| d.bg(theme.primary).text_color(theme.primary_foreground).font_weight(FontWeight::SEMIBOLD))
        .child(day.day().to_string())
        .into_any_element()
}
