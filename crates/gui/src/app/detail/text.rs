//! The text of a card: Markdown, links and references.
//! Doc: docs/gui/task-dialog/fields.md

use super::*;

/// The code lines of a line note, in mono, with a bar in the color of its side. A note on
/// one line shows its line number; a note on many lines shows all its lines.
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

/// One button of a segmented control. The selected button is a raised surface.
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

/// One part of a text: Markdown text, or a task reference `key#number`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Text(String),
    Reference(String),
}

/// Splits `text` at task references. The pattern is `[a-z][a-z0-9_-]*#[0-9]+`.
/// `#12` alone and `api#` stay text. Punctuation after a reference stays text.
fn segments(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_lowercase() {
            let mut j = i + 1;
            while j < bytes.len() {
                let b = bytes[j];
                if !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-') {
                    break;
                }
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'#' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    if start < i {
                        parts.push(Segment::Text(text[start..i].to_string()));
                    }
                    parts.push(Segment::Reference(text[i..k].to_string()));
                    start = k;
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    if start < bytes.len() {
        parts.push(Segment::Text(text[start..].to_string()));
    }
    parts
}

/// Renders `text` with Markdown. Agents write the text, so a click opens only the links of `safe_link`.
// Humans and agents write Markdown, so the text is easier to read rendered.
pub(in crate::app) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text).on_link_click(|url, _, _, cx| {
        if safe_link(url) {
            cx.open_url(url);
        }
    })
}

/// `true` for a link to the web or to an email address. Other links can start a local file or an app.
fn safe_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"].iter().any(|allowed| scheme.eq_ignore_ascii_case(allowed))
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

#[cfg(test)]
pub(super) mod tests {
    use super::{Segment, safe_link, segments};

    #[test]
    fn only_web_and_email_links_open() {
        for url in ["https://example.com", "HTTP://example.com", "mailto:a@example.com"] {
            assert!(safe_link(url), "{url}");
        }
        for url in ["file:///tmp/x.command", "ssh://host", "vscode://file/x", "/tmp/x", "docs/a.md", ""] {
            assert!(!safe_link(url), "{url}");
        }
    }

    #[test]
    fn splits_task_references() {
        assert_eq!(segments("api#12"), [Segment::Reference("api#12".into())]);
        assert_eq!(segments("#12"), [Segment::Text("#12".into())]);
        assert_eq!(segments("api#"), [Segment::Text("api#".into())]);
        assert_eq!(segments("x_y-1#7"), [Segment::Reference("x_y-1#7".into())]);
        assert_eq!(segments("api#12,"), [Segment::Reference("api#12".into()), Segment::Text(",".into())]);
        assert_eq!(
            segments("See api#3 and web#4."),
            [
                Segment::Text("See ".into()),
                Segment::Reference("api#3".into()),
                Segment::Text(" and ".into()),
                Segment::Reference("web#4".into()),
                Segment::Text(".".into()),
            ]
        );
    }
}
