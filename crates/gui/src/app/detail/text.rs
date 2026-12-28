//! The text of a card: Markdown, links and references.

use super::*;
use kartaro_app::text::{Segment, safe_link, segments};

/// The code lines of a line note, in mono, with a bar in the color of its side (G-80). A note on
/// one line shows its line number; a note on many lines shows all its lines (G-82).
pub(super) fn quoted_line(n: &kartaro_core::LineRef, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = if n.side == kartaro_core::Side::Old { theme.red } else { theme.green };
    let number = (!n.is_range()).then(|| {
        div().flex_none().w(px(36.)).px_1().text_right().text_color(theme.muted_foreground).child(n.line.to_string())
    });
    let lines = v_flex()
        .flex_1()
        .min_w_0()
        .px_1()
        .py_0p5()
        .children(n.code.lines().map(|line| div().truncate().child(line.trim_end().to_string())));
    h_flex()
        .w_full()
        .items_stretch()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(theme.muted)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .child(div().flex_none().w(px(3.)).min_h(px(20.)).bg(color))
        .children(number)
        .child(lines)
        .into_any_element()
}

/// One button of a segmented control. The selected button is a raised surface (G-78).
pub(in crate::app) fn segment(
    id: &'static str,
    label: &'static str,
    selected: bool,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let theme = cx.theme();
    let surface = theme.popover;
    let hover = theme.foreground;
    div()
        .id(id)
        .px_3()
        .h(px(24.))
        .flex()
        .items_center()
        .rounded(theme.radius - px(2.))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(selected, |d| d.bg(surface).shadow(theme::card_shadow(cx)).text_color(theme.foreground))
        .when(!selected, |d| d.text_color(theme.muted_foreground).hover(move |d| d.text_color(hover)))
        .child(label)
}

/// Muted small text.
pub(super) fn muted(text: impl Into<SharedString>, cx: &Context<KartaroApp>) -> AnyElement {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into()).into_any_element()
}

/// Renders `text` with Markdown. Agents write the text, so a click opens only the links of `safe_link`.
pub(in crate::app) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text).on_link_click(|url, _, _, cx| {
        if safe_link(url) {
            cx.open_url(url);
        }
    })
}

/// Renders `text` with Markdown, and with task references (`key#number`) as links in the
/// style of `ref_links`. A click on a reference opens its task dialog. `base` makes the IDs unique.
pub(in crate::app) fn rich_text(
    base: impl Into<SharedString>,
    text: &str,
    app: WeakEntity<KartaroApp>,
    cx: &App,
) -> AnyElement {
    let base: SharedString = base.into();
    let parts = segments(text);
    if parts.iter().all(|p| matches!(p, Segment::Text(_))) {
        return markdown(base, text.to_string()).w_full().into_any_element();
    }
    let mut row = h_flex().w_full().min_w_0().flex_wrap().items_center().gap_1().text_sm();
    for (i, part) in parts.into_iter().enumerate() {
        match part {
            Segment::Text(text) => {
                if !text.is_empty() {
                    let id = SharedString::from(format!("{base}-t{i}"));
                    // Without a maximum, a long text stays on one line and the card cuts it.
                    row = row.child(markdown(id, text).min_w_0().max_w_full());
                }
            }
            Segment::Reference(reference) => {
                let mark = Icon::new(gpui_kit_assets::IconName::Link).xsmall().into_any_element();
                row = row.child(ref_chip(format!("{base}-r{i}"), reference.into(), mark, app.clone(), cx));
            }
        }
    }
    row.into_any_element()
}
