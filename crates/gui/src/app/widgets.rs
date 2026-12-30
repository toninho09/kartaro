//! Small elements that many views use.
//! Doc: none

use super::*;

/// The comma-separated values of an input, trimmed, without empty values.
pub(super) fn list_value(input: &Entity<InputState>, cx: &gpui::App) -> Vec<String> {
    split_list(&input.read(cx).value())
}

/// Splits a comma separated list. Empty items are removed.
pub(super) fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

/// A title without the Markdown marks of its code words: `` `ring` `` shows as `ring` (G-133).
/// A mark with no pair stays.
pub(crate) fn plain_title(title: &str) -> String {
    let parts: Vec<&str> = title.split('`').collect();
    match parts.as_slice() {
        [start @ .., last] if parts.len().is_multiple_of(2) => format!("{}`{last}", start.concat()),
        _ => parts.concat(),
    }
}

/// The text of a title field on one line. The field wraps, so a paste can put line breaks in it.
pub(super) fn one_line(text: &str) -> String {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A small muted label above a group of fields.
pub(super) fn section_label(text: &'static str, cx: &gpui::App) -> impl IntoElement + use<> {
    div().text_xs().font_weight(FontWeight::MEDIUM).text_color(cx.theme().muted_foreground).child(text)
}

/// A small rounded count, in `color` on a tint of `color` (G-78).
pub(crate) fn count_pill(count: usize, color: gpui::Hsla, cx: &gpui::App) -> gpui::Div {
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
        .text_color(theme::text_color(color, cx))
        .child(count.to_string())
}

/// The mark of an agent, `size` px high: two letters on the color of its CLI (G-130). The human has
/// a round gray mark with the `User` icon.
pub(crate) fn avatar(name: &str, size: f32, cx: &gpui::App) -> gpui::Div {
    let human = name == HUMAN;
    let (letters, color) =
        if human { (SharedString::default(), cx.theme().muted_foreground) } else { theme::agent_mark(name) };
    let base = div()
        .h(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.2))
        .border_1()
        .border_color(color.opacity(0.45))
        .text_color(theme::text_color(color, cx));
    if human {
        return base.w(px(size)).rounded_full().child(Icon::new(IconName::User).size(px(size * 0.6)));
    }
    base.w(px(size * 1.3))
        .rounded(px(size * 0.28))
        .text_size(px((size * 0.5).max(9.)))
        .line_height(px(size))
        .font_weight(FontWeight::BOLD)
        .child(letters)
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

/// The owner of a task or the author of a comment: the mark and the name in gray (G-130).
/// `id` gives the tooltip its element ID (G-42).
pub(crate) fn owner_chip(owner: &str, id: impl Into<gpui::ElementId>, cx: &gpui::App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    owner_mark(owner, id, cx)
        .flex_shrink(1.)
        .max_w_full()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .min_w_0()
                .truncate()
                .child(theme::agent_display(owner)),
        )
        .into_any_element()
}

/// Only the mark of an owner, for the cards. The tooltip has the name.
pub(crate) fn owner_mark(owner: &str, id: impl Into<gpui::ElementId>, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
    let tooltip = if owner == HUMAN { "Human".to_string() } else { format!("Agent: {}", theme::agent_display(owner)) };
    h_flex()
        .id(id)
        .flex_none()
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(tooltip_text(tooltip))
        .child(avatar(owner, 16., cx))
}

/// The note of a cost with `+`.
pub(crate) const PARTIAL_COST: &str = "Some conversations do not report the cost.";

/// A cost. A cost with `+` has a tooltip with the meaning of the mark. `None`: no known cost.
pub(crate) fn cost_label(id: impl Into<SharedString>, cost: Option<String>) -> Option<gpui::Stateful<gpui::Div>> {
    let cost = cost?;
    let partial = cost.ends_with('+');
    let label = div().id(id.into()).child(cost);
    Some(if partial { label.tooltip(tooltip_text(PARTIAL_COST)) } else { label })
}

/// The gpui-component tooltip builder for a plain text (G-42).
pub(crate) fn tooltip_text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

#[cfg(test)]
mod tests {
    use super::{one_line, plain_title};

    #[test]
    fn one_line_joins_the_lines() {
        assert_eq!(one_line(" Fix the\r\n\n  login \n"), "Fix the login");
        assert_eq!(one_line("a  b"), "a  b");
        assert_eq!(one_line(" \n "), "");
    }

    #[test]
    fn plain_title_removes_only_pairs() {
        assert_eq!(plain_title("Upgrade `ring` to 0.17"), "Upgrade ring to 0.17");
        assert_eq!(plain_title("`a` and `b`"), "a and b");
        assert_eq!(plain_title("A lone ` mark"), "A lone ` mark");
        assert_eq!(plain_title("`a` and ` b"), "a and ` b");
        assert_eq!(plain_title("no code"), "no code");
        assert_eq!(plain_title(""), "");
    }
}
