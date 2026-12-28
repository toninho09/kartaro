//! The small shared elements. They look like the ones of `crates/gui/src/app/widgets.rs`.

use kartaro_app::{marks, palette};
use kartaro_core::{HUMAN, Project, Status};
use maud::{Html, html};

use crate::command::Run;
use crate::theme;

pub(crate) const ICONS: &str = include_str!("../assets/icons.svg");

/// The address of a file of the server. The version makes a new address for the files of a new Kartaro.
macro_rules! asset {
    ($file:literal) => {
        concat!("/assets/", $file, "?v=", env!("CARGO_PKG_VERSION"))
    };
}
pub(crate) use asset;

/// An icon of Lucide. `scripts/web-icons.py` adds one to the file.
pub(crate) fn icon(name: &str) -> Html {
    debug_assert!(ICONS.contains(&format!("id=\"{name}\"")), "{name} is not in icons.svg");
    html! { svg.icon aria-hidden="true" { use href=(format!("{}#{name}", asset!("icons.svg"))) {} } }
}

/// An icon in a color. `None` is the muted color.
pub(crate) fn colored((name, color): (&str, Option<u32>)) -> Html {
    html! { span class=(format!("tone {}", theme::class(color))) { (icon(name)) } }
}

pub(crate) fn status_icon(status: Status) -> Html {
    let pale = matches!(status, Status::Backlog | Status::Archived);
    html! { span.pale[pale] { (colored((marks::status_icon(status), palette::status_color(status)))) } }
}

/// The class of the color of a status.
pub(crate) fn status_class(status: Status) -> String {
    theme::class(palette::status_color(status))
}

/// A count in a round pill.
pub(crate) fn count_pill(count: usize, color: Option<u32>) -> Html {
    html! { span class=(format!("count {}", theme::class(color))) { (count) } }
}

/// The mark of an agent: two letters on the color of its CLI (G-130). The human has a round gray mark.
pub(crate) fn avatar(name: &str) -> Html {
    if name == HUMAN {
        return html! { span class="avatar human c-muted" title="Human" { (icon("user")) } };
    }
    let (letters, color) = palette::agent_mark(name);
    html! { span class=(format!("avatar {}", theme::class(Some(color)))) title={ "Agent: " (name) } { (letters) } }
}

/// The priority as three bars of signal. P0 is a red square with "!" (G-78).
pub(crate) fn priority_bars(priority: u8) -> Html {
    let class = format!("priority p{} {}", priority.min(3), theme::class(palette::priority_color(Some(priority))));
    let label = format!("Priority P{priority}");
    html! {
        span class=(class) role="img" aria-label=(label) title=(label) {
            @if priority == 0 { "!" } @else { i {} i {} i {} }
        }
    }
}

/// The mark of a project: its icon or first letter on its color (G-59). A paused project shows the pause icon.
pub(crate) fn project_mark(p: &Project) -> Html {
    let color = palette::project_color(&p.key, &p.color);
    html! {
        span class=(format!("project-mark {}", theme::class(Some(color)))) aria-hidden="true" {
            @if p.paused { (icon("pause")) }
            @else if kartaro_core::PROJECT_ICONS.contains(&p.icon.as_str()) { (icon(&p.icon)) }
            @else { (p.key.chars().next().unwrap_or('?').to_ascii_uppercase()) }
        }
    }
}

/// The mark of "All projects".
pub(crate) fn all_mark() -> Html {
    html! { span class="project-mark all" aria-hidden="true" { (icon("layers")) } }
}

/// A key of the keyboard. `style.css` writes the name of `.mod`: Ctrl, or the command key on macOS.
pub(crate) fn key(keys: &str) -> Html {
    let (secondary, rest) = keys.strip_prefix("secondary-").map_or((false, keys), |rest| (true, rest));
    let (shift, rest) = rest.strip_prefix("shift-").map_or((false, rest), |rest| (true, rest));
    let name = match rest {
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        _ if rest.contains(' ') => rest.to_string(),
        _ => rest.chars().take(1).flat_map(char::to_uppercase).chain(rest.chars().skip(1)).collect(),
    };
    html! { kbd { @if secondary { span.mod {} } @if shift { "Shift+" } (name) } }
}

/// A row of a menu.
pub(crate) fn menu_row(mark: &str, label: &str, run: &Run) -> Html {
    run.row("menu-item", html! { (icon(mark)) span.name { (label) } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mark_has_its_icon() {
        // `icon` stops the test when the file does not have the icon.
        for status in Status::ALL {
            assert!(status_icon(status).into_string().contains("<svg"));
        }
        for state in kartaro_core::RunState::ALL {
            assert!(colored(marks::run_icon(state)).into_string().contains("<svg"));
        }
        for name in kartaro_core::PROJECT_ICONS {
            assert!(icon(name).into_string().contains(name));
        }
    }

    #[test]
    fn a_key_has_the_name_of_the_keyboard() {
        assert_eq!(key("secondary-z").into_string(), "<kbd><span class=\"mod\"></span>Z</kbd>");
        assert_eq!(key("shift-a").into_string(), "<kbd>Shift+A</kbd>");
        assert_eq!(key("enter").into_string(), "<kbd>Enter</kbd>");
        assert_eq!(key("h j k l").into_string(), "<kbd>h j k l</kbd>");
        assert_eq!(key("up").into_string(), "<kbd>↑</kbd>");
    }

    #[test]
    fn a_priority_and_an_owner_have_a_name() {
        assert!(priority_bars(0).into_string().contains("Priority P0"));
        assert_eq!(priority_bars(2).into_string().matches("<i>").count(), 3);
        assert!(avatar(HUMAN).into_string().contains("Human"));
        assert!(avatar("claude-code").into_string().contains(">CC<"));
    }
}
