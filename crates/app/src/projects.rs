//! The order of the projects (G-93): the pins, the groups, then the other projects.

use kartaro_core::Project;
use kartaro_core::config::GuiConfig;

/// A section of the projects in the switcher.
#[derive(Clone, PartialEq, Eq)]
pub enum Section {
    Pinned,
    Group(String),
    /// The projects with no group (PROJECTS).
    Ungrouped,
}

/// The sections of the switcher with the projects that match `query` (lower case).
pub fn sections<'a>(projects: &'a [Project], gui: &GuiConfig, query: &str) -> Vec<(Section, Vec<&'a Project>)> {
    let found =
        |p: &Project| query.is_empty() || p.name.to_lowercase().contains(query) || p.key.to_lowercase().contains(query);
    let pick = |keep: &dyn Fn(&Project) -> bool| -> Vec<&'a Project> {
        projects.iter().filter(|p| keep(p) && found(p)).collect()
    };
    let mut sections = vec![(Section::Pinned, pick(&|p| gui.is_pinned(&p.key)))];
    for g in &gui.groups {
        let members = pick(&|p| !gui.is_pinned(&p.key) && g.projects.contains(&p.key));
        sections.push((Section::Group(g.name.clone()), members));
    }
    sections.push((Section::Ungrouped, pick(&|p| !gui.is_pinned(&p.key) && gui.group_of(&p.key).is_none())));
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_keys_use_the_pins_then_the_groups() {
        let mut svc = kartaro_core::Service::open_in_memory().unwrap();
        for key in ["api", "web", "app", "ops"] {
            svc.create_project(key, key).unwrap();
        }
        let projects = svc.list_projects().unwrap();
        let mut gui = GuiConfig::default();
        gui.toggle_pin("ops");
        gui.save_group(None, "Work").unwrap();
        gui.set_group("web", Some("Work"));
        let keys = |query: &str| {
            let list = sections(&projects, &gui, query).into_iter().flat_map(|(_, list)| list);
            list.map(|p| p.key.clone()).collect::<Vec<_>>()
        };
        assert_eq!(keys(""), ["ops", "web", "api", "app"]);
        assert_eq!(keys("ap"), ["api", "app"]);
    }
}
