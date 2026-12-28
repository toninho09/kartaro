//! What a page shows, from its address. "Back", a reload and a link on another device show the same.

use kartaro_app::board::GroupBy;
use kartaro_core::Status;
use serde::{Deserialize, Serialize};

/// The number of cards that a column shows first, and that "Show more" adds. A browser is slow with
/// thousands of cards.
pub(crate) const CARDS: usize = 50;
/// The value of `view` for "My tasks".
pub(crate) const MY_TASKS: &str = "my-tasks";
/// The value of `view` for "Waiting for me".
pub(crate) const INBOX: &str = "inbox";
/// The value of `view` for "To review".
pub(crate) const REVIEW: &str = "review";
/// The value of `view` for "Agents".
pub(crate) const AGENTS: &str = "agents";
/// The value of `view` for "Conversations".
pub(crate) const CHATS: &str = "chats";
/// The value of `view` for "Plans".
pub(crate) const PLANS: &str = "plans";
/// The value of `view` for "Schedules".
pub(crate) const SCHEDULES: &str = "schedules";
/// The value of `view` for "Costs".
pub(crate) const COSTS: &str = "costs";
/// The value of `view` for "Getting started".
pub(crate) const GUIDE: &str = "guide";
/// The value of `view` for "Settings".
pub(crate) const SETTINGS: &str = "settings";
/// The start of the value of `view` for a saved filter. Its name follows.
const FILTER: &str = "filter:";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Params {
    /// "Waiting for me", "To review", "My tasks", "Agents", "Conversations", "Plans", "Schedules",
    /// "Costs", "Getting started", "Settings" or a saved filter. Empty = the board.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub view: String,
    /// The view under the dialog of a card is of all the projects.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    /// The filter of the board, the search of the plans or of the log, or the tag of the quality in "Costs".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub q: String,
    /// The lanes of the columns: `priority`, `owner` or `tag` (G-29).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The columns that the human opened or collapsed (G-50), with a comma between them.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub columns: String,
    /// The text of the search of the column Archived (G-92).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub archive: String,
    /// The number of cards of a column.
    #[serde(skip_serializing_if = "first_cards")]
    pub cards: usize,
    /// The conversation that shows in place of the board, by the ID of its session.
    #[serde(skip_serializing_if = "is_zero")]
    pub talk: i64,
    /// The days of the usage in "Agents": the index in `USAGE_DAYS`. The level of the log, from 1.
    #[serde(skip_serializing_if = "is_first")]
    pub range: usize,
    /// The plan that shows in "Plans". 0 = the list.
    #[serde(skip_serializing_if = "is_zero")]
    pub plan: i64,
    /// The part of a page: `timeline`, `plan` or `agent` of a plan, `month` or `week` of the schedules, `week` or `all`
    /// of the costs, a page of the settings. Empty = the first one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tab: String,
    /// The scale of a chart: `hour`, `day` or `week`. Empty = the chart fits the page.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scale: String,
    /// The rows that are open, with a comma between their IDs: the plans whose cards show in the chart of all the
    /// plans, or the schedules whose history shows.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub open: String,
    /// The day of the calendar of the schedules, `2026-12-28`. Empty = today.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub day: String,
    /// The card of a draft in the panel, from 1. 0 = no card: a phone shows the stages. In the settings, the member
    /// whose memory shows.
    #[serde(skip_serializing_if = "is_first")]
    pub item: usize,
    /// The panel shows the fields of the card.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edit: bool,
    /// The revision of a draft whose changes the human closed.
    #[serde(skip_serializing_if = "is_zero")]
    pub seen: i64,
    /// The code round of the open card. 0 = the newest one, also when a new one comes.
    #[serde(skip_serializing_if = "is_zero")]
    pub round: i64,
    /// The part of the round: `since`, or the index of a commit. Empty = all.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub part: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            view: String::new(),
            all: false,
            q: String::new(),
            group: String::new(),
            columns: String::new(),
            archive: String::new(),
            cards: CARDS,
            talk: 0,
            range: 0,
            plan: 0,
            tab: String::new(),
            scale: String::new(),
            open: String::new(),
            day: String::new(),
            item: 0,
            edit: false,
            seen: 0,
            round: 0,
            part: String::new(),
        }
    }
}

fn first_cards(cards: &usize) -> bool {
    *cards == CARDS
}

fn is_zero(id: &i64) -> bool {
    *id == 0
}

fn is_first(range: &usize) -> bool {
    *range == 0
}

impl Params {
    /// The same view with a part of the code of the open card. `(0, "")` = the first part that a card shows.
    pub(crate) fn with_code(&self, round: i64, part: &str) -> Self {
        Self { round, part: part.into(), ..self.clone() }
    }

    /// The page of a saved filter.
    pub(crate) fn filter(name: &str) -> Self {
        Self { view: format!("{FILTER}{name}"), ..Self::default() }
    }

    /// The page of a view: `INBOX`, `REVIEW`, `MY_TASKS`, `AGENTS`, `CHATS`, `PLANS`,
    /// `SCHEDULES` or `COSTS`.
    pub(crate) fn view(name: &str) -> Self {
        Self { view: name.into(), ..Self::default() }
    }

    /// The name of the saved filter of the page.
    pub(crate) fn filter_name(&self) -> Option<&str> {
        self.view.strip_prefix(FILTER)
    }

    /// The address `path` with these values.
    pub(crate) fn href(&self, path: &str) -> String {
        match serde_urlencoded::to_string(self) {
            Ok(query) if !query.is_empty() => format!("{path}?{query}"),
            _ => path.to_string(),
        }
    }

    pub(crate) fn group_by(&self) -> GroupBy {
        GROUPS.into_iter().find(|(name, _)| *name == self.group).map_or(GroupBy::None, |(_, group)| group)
    }

    /// The rows that are open.
    pub(crate) fn open_rows(&self) -> impl Iterator<Item = i64> {
        self.open.split(',').filter_map(|id| id.parse().ok())
    }

    /// The same page after a click on the arrow of the row `id`.
    pub(crate) fn with_open(&self, id: i64) -> Self {
        let own = (!self.open_rows().any(|open| open == id)).then_some(id);
        let ids: Vec<String> =
            self.open_rows().filter(|open| *open != id).chain(own).map(|id| id.to_string()).collect();
        Self { open: ids.join(","), ..self.clone() }
    }

    /// The values of the page for a form that changes the value `own`.
    pub(crate) fn others(&self, own: &str) -> Vec<(String, String)> {
        let query = serde_urlencoded::to_string(self).unwrap_or_default();
        let mut pairs: Vec<(String, String)> = serde_urlencoded::from_str(&query).unwrap_or_default();
        pairs.retain(|(name, _)| name != own);
        pairs
    }

    /// `true` when the human opened a strip or collapsed a column.
    pub(crate) fn is_changed(&self, status: Status) -> bool {
        self.columns.split(',').any(|name| name == status.as_str())
    }

    /// The same page after a click that opens or collapses the column `status`.
    pub(crate) fn with_change(&self, status: Status) -> Self {
        let others = self.columns.split(',').filter(|name| !name.is_empty() && *name != status.as_str());
        let own = (!self.is_changed(status)).then_some(status.as_str());
        let names: Vec<&str> = others.chain(own).collect();
        Self { columns: names.join(","), ..self.clone() }
    }
}

/// The values of `group`, in the order of the menu.
pub(crate) const GROUPS: [(&str, GroupBy); 4] =
    [("", GroupBy::None), ("priority", GroupBy::Priority), ("owner", GroupBy::Owner), ("tag", GroupBy::Tag)];

/// The address of a project.
pub(crate) fn project(key: &str) -> String {
    format!("/p/{key}")
}

/// The address `path` with the values `query`.
pub(crate) fn with(path: &str, query: &[(&str, &str)]) -> String {
    format!("{path}?{}", serde_urlencoded::to_string(query).unwrap_or_default())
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
        let p = Params { all: true, ..Params::filter("My bugs") };
        assert_eq!(p.href("/p/api/1"), "/p/api/1?view=filter%3AMy+bugs&all=true");
        assert_eq!(serde_urlencoded::from_str::<Params>("view=filter%3AMy+bugs&all=true").unwrap(), p);
        assert_eq!(p.others("all"), [("view".to_string(), "filter:My bugs".to_string())]);
        assert_eq!((p.filter_name(), Params::view(MY_TASKS).filter_name()), (Some("My bugs"), None));
    }

    #[test]
    fn a_column_opens_and_collapses() {
        let p = Params::default().with_change(Status::Done).with_change(Status::Archived);
        assert_eq!(p.columns, "done,archived");
        assert!(p.is_changed(Status::Done) && !p.is_changed(Status::Backlog));
        assert_eq!(p.with_change(Status::Done).columns, "archived");
    }

    #[test]
    fn the_cards_of_a_plan_open_and_close() {
        let p = Params::view(PLANS).with_open(3).with_open(12);
        assert_eq!(p.href("/p/api"), "/p/api?view=plans&open=3%2C12");
        assert_eq!(p.with_open(3).open, "12");
        assert_eq!(Params { open: "x,,7".into(), ..p }.open_rows().collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn a_bad_group_shows_the_plain_board() {
        let group = |group: &str| Params { group: group.into(), ..Default::default() }.group_by();
        assert!(matches!(group("owner"), GroupBy::Owner) && matches!(group("x"), GroupBy::None));
    }
}
