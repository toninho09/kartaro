//! A field that opens a calendar with a time (P-48).
//!
//! The `DatePicker` of the library has a calendar with a fixed width in pixels. Its days grow with the
//! zoom of the interface (G-98) and go out of the popup. This field sets a width that follows the zoom.
//! Doc: docs/gui/agents/views.md

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div};
use gpui_component::button::Button;
use gpui_component::calendar::{Calendar, CalendarState};
use gpui_component::popover::Popover;
use gpui_component::time_field::{TimeField, TimeFieldState, TimePrecision};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::schedule::{Date, Time, Weekday, civil, from_civil, local_date, local_zone};
use kartaro_core::{Error, now};

use crate::app::KartaroApp;
use crate::theme::px;

/// Seven small days of the library, at 100%.
const CALENDAR_W: f32 = 196.;

pub(super) struct DateField {
    calendar: Entity<CalendarState>,
    time: Entity<TimeFieldState>,
}

/// A time field with this value.
pub(super) fn time_field(time: Time, window: &mut Window, cx: &mut Context<KartaroApp>) -> Entity<TimeFieldState> {
    cx.new(|cx| {
        let mut field = TimeFieldState::new(window, cx).precision(TimePrecision::Minute);
        field.set_time(time, window, cx);
        field
    })
}

impl DateField {
    /// `past`: the days before today are available.
    pub fn new(at: i64, past: bool, window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let tz = local_zone();
        let (at, today) = (civil(at, &tz), local_date(now(), &tz));
        let calendar = cx.new(|cx| {
            let mut state = CalendarState::new(window, cx);
            if !past {
                // The calendar refuses a disabled day, and the time of a schedule can be over.
                let first = at.date();
                state = state.disabled_matcher(move |d: &Date| *d < today && *d != first);
            }
            state.set_date(at.date(), window, cx);
            state
        });
        Self { calendar, time: time_field(at.time(), window, cx) }
    }

    /// The selected time. An error when no day is selected.
    pub fn value(&self, cx: &App) -> Result<i64, Error> {
        let date = self.calendar.read(cx).date().start().ok_or_else(|| Error::Invalid("select a date".into()))?;
        from_civil(date.to_datetime(self.time.read(cx).time()), &local_zone())
    }

    /// Draws the form again after each change.
    pub fn observe(&self, cx: &mut Context<KartaroApp>) -> [Subscription; 2] {
        [cx.observe(&self.calendar, |_, _, cx| cx.notify()), cx.observe(&self.time, |_, _, cx| cx.notify())]
    }

    pub fn render(&self, id: &'static str, cx: &App) -> AnyElement {
        let text = match self.value(cx) {
            Ok(at) => civil(at, &local_zone()).strftime("%a, %b %-d, %Y %H:%M").to_string(),
            Err(_) => "Select a date".into(),
        };
        let (calendar, time) = (self.calendar.clone(), self.time.clone());
        Popover::new(id)
            .p_3()
            .trigger(Button::new((id, 0_usize)).outline().small().icon(IconName::Calendar).label(text))
            .content(move |_, _, cx| {
                let theme = cx.theme();
                v_flex()
                    .w(px(CALENDAR_W))
                    .gap_2()
                    .child(
                        Calendar::new(&calendar)
                            .small()
                            .first_day_of_week(Weekday::Monday)
                            .border_0()
                            .rounded_none()
                            .p_0()
                            .w(px(CALENDAR_W)),
                    )
                    .child(
                        h_flex()
                            .pt_2()
                            .justify_between()
                            .border_t_1()
                            .border_color(theme.border)
                            .child(div().text_xs().text_color(theme.muted_foreground).child("Time"))
                            .child(TimeField::new(&time).small()),
                    )
            })
            .into_any_element()
    }
}
