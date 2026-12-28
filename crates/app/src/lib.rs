//! What each interface for a human needs: the content of the views, the flows and the notices (A-45).
//! It has no user interface. The business rules stay in `kartaro_core::Service`.

pub mod agents;
pub mod autonomy;
pub mod away;
pub mod board;
pub mod budget;
pub mod chart;
pub mod clis;
pub mod commands;
pub mod completion;
pub mod conversation;
pub mod copy;
pub mod costs;
pub mod diff;
pub mod draft;
pub mod edit;
pub mod filter;
pub mod first_commit;
pub mod guide;
pub mod integrations;
pub mod issues;
pub mod marks;
pub mod merge;
pub mod notices;
pub mod overview;
pub mod palette;
pub mod plans;
pub mod projects;
pub mod queue;
pub mod request;
pub mod revert;
pub mod review;
pub mod reviewers;
pub mod runs;
pub mod schedules;
pub mod settings;
pub mod shortcuts;
pub mod summary;
pub mod talks;
pub mod text;
pub mod undo;
pub mod work;
pub mod worker;
pub mod workflow;

#[cfg(test)]
mod tests {
    use kartaro_core::{Status, Task};

    /// A card in To do of the project `api`.
    pub(crate) fn task(id: i64, priority: Option<u8>, owner: Option<&str>, tags: &[&str]) -> Task {
        Task {
            id,
            reference: format!("api#{id}"),
            project: "api".into(),
            project_id: 1,
            number: id,
            title: format!("task {id}"),
            description: String::new(),
            status: Status::Todo,
            position: id as f64,
            priority,
            human: false,
            owner: owner.map(str::to_string),
            created_by: "human".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            waits_on: Vec::new(),
            waits_on_plans: Vec::new(),
            plan: None,
            steps: Vec::new(),
            parent: None,
            children: (0, 0),
            last_log: None,
            waiting: false,
            comments: 0,
            created_at: 0,
            updated_at: 0,
            status_at: 0,
            lease_at: None,
            code_stat: None,
            checked: false,
            agent: None,
            reviewers: None,
        }
    }
}
