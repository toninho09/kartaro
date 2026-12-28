//! "All projects": the projects in their sections (G-93).

use kartaro_app::projects::sections;
use kartaro_app::text::count;
use kartaro_core::config::Config;
use kartaro_core::{Error, Project, Service};
use maud::{Html, html};

use crate::address::{self, Params};
use crate::shell::{Page, Parts, section_label};
use crate::ui::project_mark;

pub(crate) fn page(svc: &Service, config: &Config) -> Result<Html, Error> {
    let page = Page::new(svc, config, Params::default(), None)?;
    let content = html! {
        div.scroll.projects {
            @if page.projects.is_empty() { p.empty { "No projects yet." } }
            @for (section, list) in sections(&page.projects, &config.gui, "") {
                @if !list.is_empty() {
                    h2.section { (section_label(&section)) }
                    ul { @for p in list { li { (project(&page, p)) } } }
                }
            }
        }
    };
    Ok(page.html(Parts {
        title: "Kartaro".into(),
        heading: ("layers", "All projects".into()),
        content,
        ..Default::default()
    }))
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
