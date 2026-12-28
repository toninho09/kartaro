//! What a page shows, from its address. "Back", a reload and a link on another device show the same.

use kartaro_core::Status;
use serde::{Deserialize, Serialize};

/// The number of cards that a column shows first, and that "Show more" adds. A browser is slow with
/// thousands of cards.
pub(crate) const CARDS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Params {
    /// The filter.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub q: String,
    /// The columns that show as a strip until the human opens them (G-50), with a comma between them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub open: String,
    /// The number of cards of a column.
    #[serde(skip_serializing_if = "first_cards")]
    pub cards: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self { q: String::new(), open: String::new(), cards: CARDS }
    }
}

fn first_cards(cards: &usize) -> bool {
    *cards == CARDS
}

impl Params {
    /// The address `path` with these values.
    pub(crate) fn href(&self, path: &str) -> String {
        match serde_urlencoded::to_string(self) {
            Ok(query) if !query.is_empty() => format!("{path}?{query}"),
            _ => path.to_string(),
        }
    }

    pub(crate) fn is_open(&self, status: Status) -> bool {
        self.open.split(',').any(|name| name == status.as_str())
    }

    /// The same page with the column `status` open or as a strip.
    pub(crate) fn with_open(&self, status: Status, open: bool) -> Self {
        let others = self.open.split(',').filter(|name| !name.is_empty() && *name != status.as_str());
        let names: Vec<&str> = others.chain(open.then_some(status.as_str())).collect();
        Self { open: names.join(","), ..self.clone() }
    }
}

/// The address of a project.
pub(crate) fn project(key: &str) -> String {
    format!("/p/{key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_has_only_the_values_that_are_not_the_first_ones() {
        let first = Params::default();
        assert_eq!(first.href("/p/api"), "/p/api");
        let p = Params { q: "tag:ux \"a&b\"".into(), cards: 100, ..first };
        assert_eq!(p.href("/p/api"), "/p/api?q=tag%3Aux+%22a%26b%22&cards=100");
    }

    #[test]
    fn a_column_opens_and_closes() {
        let p = Params::default().with_open(Status::Done, true).with_open(Status::Archived, true);
        assert_eq!(p.open, "done,archived");
        assert!(p.is_open(Status::Done) && !p.is_open(Status::Backlog));
        assert_eq!(p.with_open(Status::Done, true).open, "archived,done");
        assert_eq!(p.with_open(Status::Done, false).open, "archived");
    }
}
