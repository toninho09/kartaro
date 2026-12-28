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

/// The index in `projects` of the project above (-1) or below (1) `pos` in the same section of the switcher.
pub fn neighbour(projects: &[Project], gui: &GuiConfig, pos: usize, delta: i32) -> Option<usize> {
    let section = |i: &usize| {
        let key = &projects[*i].key;
        if gui.is_pinned(key) { (true, None) } else { (false, gui.group_of(key)) }
    };
    let own = section(&pos);
    if delta < 0 {
        (0..pos).rev().find(|i| section(i) == own)
    } else {
        (pos + 1..projects.len()).find(|i| section(i) == own)
    }
}

/// The project before which the project `id` goes when it moves one place up (-1) or down (1) in its section.
/// `None`: it cannot move. `Some(None)`: it goes to the end.
pub fn before(projects: &[Project], gui: &GuiConfig, id: i64, delta: i32) -> Option<Option<String>> {
    let pos = projects.iter().position(|p| p.id == id)?;
    let next = neighbour(projects, gui, pos, delta)?;
    Some(projects.get(if delta < 0 { next } else { next + 1 }).map(|p| p.key.clone()))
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

    #[test]
    fn a_project_moves_in_its_section() {
        let mut svc = kartaro_core::Service::open_in_memory().unwrap();
        for key in ["api", "web", "app", "ops"] {
            svc.create_project(key, key).unwrap();
        }
        let projects = svc.list_projects().unwrap();
        let mut gui = GuiConfig::default();
        gui.toggle_pin("web");
        let id = |key: &str| projects.iter().find(|p| p.key == key).unwrap().id;
        // `web` is in another section, so `app` goes above `api`.
        assert_eq!(before(&projects, &gui, id("app"), -1), Some(Some("api".into())));
        assert_eq!(before(&projects, &gui, id("api"), 1), Some(Some("ops".into())));
        assert_eq!(before(&projects, &gui, id("app"), 1), Some(None));
        assert_eq!(before(&projects, &gui, id("api"), -1), None);
        assert_eq!(before(&projects, &gui, id("web"), 1), None);
        assert_eq!(before(&projects, &gui, 99, 1), None);
    }
}
