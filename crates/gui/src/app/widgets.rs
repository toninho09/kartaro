//! Small elements that many views use.

use super::*;

/// The comma-separated values of an input, trimmed, without empty values.
pub(super) fn list_value(input: &Entity<InputState>, cx: &gpui::App) -> Vec<String> {
    split_list(&input.read(cx).value())
}

/// Splits a comma separated list. Empty items are removed.
pub(super) fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A small muted label above a group of fields.
pub(super) fn section_label(text: &'static str, cx: &gpui::App) -> impl IntoElement + use<> {
    div().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(text)
}

/// A small rounded count, in `color` on a tint of `color` (G-78).
pub(crate) fn count_pill(count: usize, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(16.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.14))
        .text_xs()
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(count.to_string())
}

/// A round avatar of `size` px: the first letter of an agent name on its color, or the
/// `User` icon on the accent color for the human (G-78).
pub(crate) fn avatar(name: &str, size: f32) -> gpui::Div {
    let color = if name == HUMAN { theme::hex(theme::ACCENT) } else { theme::agent_color(name) };
    let base = div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.2))
        .border_1()
        .border_color(color.opacity(0.45))
        .text_color(color);
    if name == HUMAN {
        return base.child(Icon::new(IconName::User).size(px(size * 0.6)));
    }
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    base.text_size(px(size * 0.5)).line_height(px(size)).font_weight(FontWeight::BOLD).child(letter)
}

/// The priority as three bars of signal, in the priority color. P0 is a red square with "!" (G-78).
pub(crate) fn priority_bars(priority: u8, cx: &gpui::App) -> AnyElement {
    let color = theme::priority_color(Some(priority), cx);
    if priority == 0 {
        return div()
            .size(px(14.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.))
            .bg(color)
            .text_size(px(10.))
            .line_height(px(14.))
            .font_weight(FontWeight::BOLD)
            .text_color(gpui::white())
            .child("!")
            .into_any_element();
    }
    // P1 fills three bars, P2 two and P3 one.
    let filled = 4usize.saturating_sub(priority as usize);
    let off = cx.theme().muted_foreground.opacity(0.3);
    h_flex()
        .flex_none()
        .h(px(14.))
        .items_end()
        .gap(px(1.5))
        .children((0..3).map(|i| {
            div().w(px(3.)).h(px(5. + 3.5 * i as f32)).rounded(px(1.)).bg(if i < filled { color } else { off })
        }))
        .into_any_element()
}

/// The owner of a task or the author of a comment: an avatar and the name (G-32, G-78).
/// An agent name has a fixed color from `theme::agent_color`. The human has the accent color.
/// `id` gives the tooltip its element ID (G-42).
pub(crate) fn owner_chip(owner: &str, id: impl Into<gpui::ElementId>) -> AnyElement {
    let (color, tooltip) = if owner == HUMAN {
        (theme::hex(theme::ACCENT), "Human".to_string())
    } else {
        (theme::agent_color(owner), format!("Agent: {owner}"))
    };
    h_flex()
        .id(id)
        .flex_none()
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(tooltip_text(tooltip))
        .child(avatar(owner, 16.))
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(color).truncate().child(owner.to_string()))
        .into_any_element()
}

/// The gpui-component tooltip builder for a plain text (G-42).
pub(crate) fn tooltip_text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}
