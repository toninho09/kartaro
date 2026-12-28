//! "All projects": the projects in their sections (G-93).

use kartaro_app::projects::sections;
use kartaro_app::text::count;
use kartaro_core::Project;
use maud::{Html, html};

use crate::address;
use crate::guide::new_project_buttons;
use crate::shell::{Page, Parts, section_label};
use crate::ui::project_mark;

/// The list, with `dialog` over it: its title and its content.
pub(crate) fn page(page: &Page, dialog: Option<(String, Html)>) -> Html {
    let content = html! {
        div.scroll.projects {
            @if page.projects.is_empty() { p.empty { "No projects yet." } (new_project_buttons()) }
            @for (section, list) in sections(&page.projects, &page.config.gui, "") {
                @if !list.is_empty() {
                    h2.section { (section_label(&section)) }
                    ul { @for p in list { li { (project(page, p)) } } }
                }
            }
        }
    };
    let (title, dialog) = dialog.map_or(("Kartaro".into(), None), |(title, html)| (title, Some(html)));
    page.html(Parts { title, heading: ("layers", "All projects".into()), content, dialog, ..Default::default() })
}

fn project(page: &Page, p: &Project) -> Html {
    html! {
        a.project href=(address::project(&p.key)) {
            (project_mark(p))
            span.name { strong { (p.name) } span.muted { (p.key) } }
            span.muted { (count(p.open_tasks.max(0) as usize, "open card")) @if p.paused { " · agents paused" } }
            (page.attention(p))
        }
    }
}
