//! The filter text: its terms and the suggestions at the caret.

use kartaro_core::journal::OrLog;
use kartaro_core::{Member, Project, RunState, Service, Status};

/// The prefixes of the filter that have suggestions.
pub const SUGGESTION_PREFIXES: [&str; 11] =
    ["tag", "owner", "member", "project", "status", "priority", "is", "has", "no", "run", "sort"];

/// Adds `term` to the filter text, or removes it when it is already a term (G-33).
pub fn toggle_filter_term(filter: &str, term: &str) -> String {
    let mut terms = kartaro_core::filter::groups(filter);
    if terms.iter().any(|t| t == term) {
        terms.retain(|t| t != term);
    } else {
        terms.push(term.to_string());
    }
    terms.join(" ")
}

/// The prefix and the typed text when the caret is right after `prefix:` (G-35).
pub fn suggestion_prefix(text: &str, caret: usize) -> Option<(String, String)> {
    let before = text.get(..caret)?;
    let token = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let (prefix, typed) = token.split_once(':')?;
    if !SUGGESTION_PREFIXES.contains(&prefix) {
        return None;
    }
    Some((prefix.to_string(), typed.to_string()))
}

/// The value as the term has it: a member name with a space has quotes.
pub fn term_value(prefix: &str, value: &str) -> String {
    if prefix == "member" { kartaro_core::filter::member_value(value) } else { value.to_string() }
}

/// The largest number of suggestions.
const SUGGESTIONS: usize = 8;

/// Where the values of the suggestions come from.
pub struct Source<'a> {
    pub svc: &'a Service,
    pub projects: &'a [Project],
    /// The members of all the projects, active or archived.
    pub members: &'a [Member],
    /// The project of the view. `None` = all visible projects.
    pub project: Option<&'a Project>,
    /// The view is the board of one project, which has the order of the human and no `sort:`.
    pub board: bool,
}

/// The values for the term at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestions {
    pub prefix: String,
    /// The part of the value before the caret.
    pub typed: String,
    pub caret: usize,
    pub values: Vec<String>,
}

impl Source<'_> {
    /// The suggestions for the text with the caret at the byte `caret`. `None`: there is no suggestion.
    pub fn suggestions(&self, text: &str, caret: usize) -> Option<Suggestions> {
        let (prefix, typed) = suggestion_prefix(text, caret)?;
        // The quote that opens a name with spaces is not a part of the name.
        let start = typed.trim_start_matches('"').to_ascii_lowercase();
        let all = self.values(&prefix)?.into_iter();
        let values: Vec<String> =
            all.filter(|v| v.to_ascii_lowercase().starts_with(&start)).take(SUGGESTIONS).collect();
        (!values.is_empty()).then_some(Suggestions { prefix, typed, caret, values })
    }

    /// The values for a prefix. `None` = no suggestions for the prefix.
    fn values(&self, prefix: &str) -> Option<Vec<String>> {
        let list = |values: &[&str]| Some(values.iter().map(|v| v.to_string()).collect());
        let project = self.project.map(|p| p.id);
        match prefix {
            "tag" => self.svc.tags(project).or_log("read.tags"),
            "owner" => self.svc.owners(project).or_log("read.owners"),
            "member" => Some(self.member_names()),
            "project" => Some(self.projects.iter().map(|p| p.key.clone()).collect()),
            "status" => list(&Status::ALL.map(|s| s.as_str())),
            "priority" => list(&["P0", "P1", "P2", "P3"]),
            "is" => list(&["waiting", "human", "open", "finished"]),
            "has" | "no" => list(&["deps", "owner", "priority", "tags", "description"]),
            "run" => list(&RunState::ALL.map(|s| s.as_str())),
            "sort" if !self.board => list(&["updated", "created", "priority", "id"]),
            _ => None,
        }
    }

    /// The names of the active members of the project. With no project: of the visible projects, each name
    /// one time.
    fn member_names(&self) -> Vec<String> {
        let shown = |m: &&Member| {
            m.archived_at.is_none()
                && match self.project {
                    Some(project) => project.key == m.project,
                    None => self.projects.iter().any(|p| p.key == m.project),
                }
        };
        let mut names: Vec<String> = self.members.iter().filter(shown).map(|m| m.name.clone()).collect();
        if self.project.is_none() {
            names.sort();
            names.dedup();
        }
        names
    }
}

impl Suggestions {
    /// The bytes of the text that a value replaces, with the space after the caret. `None`: the text or the
    /// caret changed since.
    pub fn range(&self, text: &str, caret: usize) -> Option<std::ops::Range<usize>> {
        let start = caret.saturating_sub(self.typed.len());
        // The caret can move with no change of the text, for example with a click or Home.
        if caret != self.caret || text.get(start..caret) != Some(self.typed.as_str()) {
            return None;
        }
        let space = text[caret..].chars().next().filter(|ch| ch.is_whitespace());
        Some(start..caret + space.map_or(0, char::len_utf8))
    }

    /// The text that goes in the place of `range`.
    pub fn replacement(&self, value: &str) -> String {
        format!("{} ", term_value(&self.prefix, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_prefix_at_the_caret() {
        assert_eq!(suggestion_prefix("tag:ap", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:x status:", 13), Some(("status".into(), String::new())));
        assert_eq!(suggestion_prefix("foo ba", 6), None);
        assert_eq!(suggestion_prefix("title:foo", 9), None);
        assert_eq!(suggestion_prefix("tag:ap status:todo", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:ap status:todo", 8), None);
        assert_eq!(suggestion_prefix("", 0), None);
        assert_eq!(suggestion_prefix("tag:ap", 999), None);
        assert_eq!(suggestion_prefix("tag:ap", 2), None);
    }

    #[test]
    fn a_member_name_with_a_space_has_quotes() {
        assert_eq!(term_value("member", "Ana Maria"), r#""Ana Maria""#);
        assert_eq!(term_value("member", "Ana"), "Ana");
        assert_eq!(term_value("tag", "needs review"), "needs review");
        // The completed term is one term, and the parser reads it.
        let term = format!("member:{}", term_value("member", "Ana Maria"));
        assert_eq!(kartaro_core::filter::terms(&format!("{term} ")), [term]);
        assert_eq!(suggestion_prefix(r#"member:"An"#, 10), Some(("member".into(), r#""An"#.into())));
    }

    #[test]
    fn toggles_filter_terms() {
        assert_eq!(toggle_filter_term("", "tag:ui"), "tag:ui");
        assert_eq!(toggle_filter_term("status:todo", "tag:ui"), "status:todo tag:ui");
        assert_eq!(toggle_filter_term("tag:ui status:todo", "tag:ui"), "status:todo");
        assert_eq!(toggle_filter_term("status:todo tag:ui owner:me", "tag:ui"), "status:todo owner:me");
        assert_eq!(toggle_filter_term("  status:todo   priority:P1 ", "priority:P1"), "status:todo");
        assert_eq!(toggle_filter_term("tag:ui-extra", "tag:ui"), "tag:ui-extra tag:ui");
        // A term in an `OR` group stays, and the new term is a group of its own.
        assert_eq!(toggle_filter_term("tag:ui OR tag:x", "tag:ui"), "tag:ui OR tag:x tag:ui");
        assert_eq!(toggle_filter_term("tag:ui OR tag:x tag:ui", "tag:ui"), "tag:ui OR tag:x");
    }

    #[test]
    fn the_suggestions_follow_the_view_and_the_caret() {
        use kartaro_core::{Actor, AgentChoice, MemberDraft, NewTask};
        let mut svc = Service::open_in_memory().unwrap();
        for key in ["api", "web"] {
            svc.create_project(key, key).unwrap();
            let choice = AgentChoice { agent: "claude".into(), ..Default::default() };
            let draft = MemberDraft { name: "Ana Maria".into(), choice, ..Default::default() };
            svc.create_member(&Actor::Human, key, draft).unwrap();
            let card = NewTask { title: key.into(), tags: vec![format!("{key}-tag")], ..Default::default() };
            svc.create_task(&Actor::Human, key, card).unwrap();
        }
        let (projects, members) = (svc.list_projects().unwrap(), svc.all_members().unwrap());
        let mut source =
            Source { svc: &svc, projects: &projects, members: &members, project: Some(&projects[0]), board: true };
        let values = |source: &Source, text: &str| source.suggestions(text, text.len()).map(|s| s.values);
        assert_eq!(values(&source, "tag:").unwrap(), ["api-tag"]);
        assert_eq!(values(&source, "member:\"an").unwrap(), ["Ana Maria"]);
        assert_eq!(values(&source, "project:").unwrap(), ["api", "web"]);
        assert_eq!(values(&source, "status:DO").unwrap(), ["doing", "done"]);
        assert_eq!(values(&source, "sort:"), None);
        assert_eq!(values(&source, "tag:none"), None);
        for prefix in ["priority", "is", "has", "no", "run"] {
            assert!(values(&source, &format!("{prefix}:")).is_some(), "{prefix}");
        }
        (source.project, source.board) = (None, false);
        assert_eq!(values(&source, "tag:").unwrap(), ["api-tag", "web-tag"]);
        assert_eq!(values(&source, "member:").unwrap(), ["Ana Maria"]);
        assert!(values(&source, "sort:").is_some() && values(&source, "owner:").is_none());

        let text = "tag:ap x";
        let s = source.suggestions(text, 6).unwrap();
        assert_eq!((s.range(text, 6), s.replacement(&s.values[0])), (Some(4..7), "api-tag ".to_string()));
        assert_eq!((s.range(text, 5), s.range("tag:zz x", 6)), (None, None));
        let member = source.suggestions("member:a", 8).unwrap();
        assert_eq!(member.replacement("Ana Maria"), "\"Ana Maria\" ");
    }
}
