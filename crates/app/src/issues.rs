//! The import of the issues of the git server (P-91, G-165).

use kartaro_core::forge::ForgeSettings;
use kartaro_core::journal::OrLog;
use kartaro_core::{Error, ImportedIssue, Service};

use crate::text::count;

/// The names of the filters: the search, the label, the assignee and the milestone.
pub const FILTERS: [&str; 4] = ["Search", "Label", "Assignee", "Milestone"];
pub const NO_ISSUE: &str = "No open issue.";
pub const NOTE: &str =
    "Each issue makes a card in Backlog. The card is a copy: a later change of the issue does not change it.";

/// `true` when the project has a known git server. It can run git, so do not call it in a render.
pub fn has_server(svc: &Service, key: &str) -> bool {
    svc.forge(key).or_log("read.forge").is_some_and(|s| s.is_known())
}

/// The git server of the project.
pub fn server(svc: &Service, key: &str) -> Result<ForgeSettings, Error> {
    let settings = svc.forge(key)?;
    if !settings.is_known() {
        return Err(Error::Invalid(format!("Select the git server of {key} first: project settings → Git server.")));
    }
    Ok(settings)
}

pub fn title(settings: &ForgeSettings) -> String {
    format!("Import issues of {}", settings.path)
}

pub fn button(picked: usize) -> String {
    if picked == 0 { "Import".into() } else { format!("Import {}", count(picked, "issue")) }
}

/// The result of an import.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Import {
    made: usize,
    cut: usize,
}

impl Import {
    pub fn add(&mut self, issue: &ImportedIssue) {
        self.made += 1;
        self.cut += usize::from(issue.cut);
    }

    pub fn text(self) -> String {
        let made = format!("Created {} in Backlog.", count(self.made, "card"));
        match self.cut {
            0 => made,
            cut => format!("{made} {} cut: the text was too long.", count(cut, "description")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_tells_its_cards_and_the_long_texts() {
        assert_eq!((button(0), button(2)), ("Import".into(), "Import 2 issues".into()));
        assert_eq!(Import { made: 1, cut: 0 }.text(), "Created 1 card in Backlog.");
        let text = "Created 3 cards in Backlog. 1 description cut: the text was too long.";
        assert_eq!(Import { made: 3, cut: 1 }.text(), text);
    }

    #[test]
    fn a_project_with_no_git_server_has_no_import() {
        let dir = std::env::temp_dir().join(format!("kartaro-issues-{}", std::process::id()));
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        assert!(!has_server(&svc, "api"));
        assert!(server(&svc, "api").unwrap_err().to_string().contains("Git server"));
        // Windows does not delete a file that is open.
        drop(svc);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
