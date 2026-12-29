//! The work log, the history and the events of a task.
//! Doc: docs/business-rules/tasks/details.md

use super::*;

/// One line of the work log of a task. The lines are append-only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkLogEntry {
    pub id: i64,
    pub author_kind: String,
    pub author: String,
    pub body: String,
    pub created_at: i64,
}

/// One change of a task from `update_task`: status, priority, tags, owner or title.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskChange {
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    pub actor_kind: String,
    pub actor_name: String,
    pub created_at: i64,
}

/// One item of the activity of the agents (G-44).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActivityItem {
    /// `moved`, `changed`, `comment`, `question` or `answer`.
    pub kind: String,
    pub reference: String,
    pub project: String,
    pub title: String,
    pub author: String,
    /// The field for `moved` and `changed`.
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    /// The current status of the task.
    pub status: Status,
    pub created_at: i64,
}

impl ActivityItem {
    /// One line without the age, for example `pi moved api#12 Todo→Doing` (G-44).
    pub fn text(&self) -> String {
        let status = |s: &str| Status::parse(s).map_or_else(|_| s.to_string(), |s| s.label().to_string());
        match self.kind.as_str() {
            "moved" => format!(
                "{} moved {} {}→{}",
                self.author,
                self.reference,
                status(&self.old_value),
                status(&self.new_value)
            ),
            "changed" => format!("{} changed {} on {}", self.author, self.field, self.reference),
            "question" => format!("{} asks you on {}", self.author, self.reference),
            "answer" => format!("{} answered on {}", self.author, self.reference),
            _ => format!("{} commented on {}", self.author, self.reference),
        }
    }
}

impl TaskChange {
    /// One line, for example `status todo→doing by claude · 2h ago`. A change with no old value
    /// shows only the new value, for example `code round 2 by claude · 1m ago`.
    pub fn line(&self, now: i64) -> String {
        let value = if self.old_value.is_empty() {
            self.new_value.clone()
        } else {
            format!("{}→{}", self.old_value, self.new_value)
        };
        format!("{} {value} by {} · {} ago", self.field, self.actor_name, age(self.created_at, now))
    }
}

/// A change record. The GUI and `wait_for_decision` follow this feed.
#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub seq: i64,
    pub kind: String,
    pub project_id: Option<i64>,
    pub task_id: Option<i64>,
    pub created_at: i64,
    #[serde(skip)]
    pub human_move: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_text_tells_what_the_author_did() {
        let text = |kind: &str| {
            let item = ActivityItem {
                kind: kind.into(),
                reference: "api#12".into(),
                project: "api".into(),
                title: "Login".into(),
                author: "pi".into(),
                field: "priority".into(),
                old_value: "todo".into(),
                new_value: "doing".into(),
                status: Status::Doing,
                created_at: 0,
            };
            item.text()
        };
        assert_eq!(text("moved"), "pi moved api#12 Todo→Doing");
        assert_eq!(text("changed"), "pi changed priority on api#12");
        assert_eq!(text("question"), "pi asks you on api#12");
        assert_eq!(text("answer"), "pi answered on api#12");
        assert_eq!(text("comment"), "pi commented on api#12");
    }
}
