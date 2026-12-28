//! The steps of "Getting started" (G-155).

use kartaro_core::journal::OrLog;
use kartaro_core::{PlanState, Project, Service};

use crate::clis::AgentCli;

/// The number of steps of the guide.
pub const STEPS: usize = 3;

/// The first plan of the project of the guide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FirstPlan {
    #[default]
    None,
    /// The newest plan that is not approved, with its state.
    Open(i64, PlanState),
    /// A plan has cards.
    Created,
}

impl FirstPlan {
    /// `plans`: the plans of the project, newest first (`Service::project_plans`).
    pub fn of(plans: impl IntoIterator<Item = (i64, PlanState)>) -> Self {
        let mut first = FirstPlan::None;
        for (id, state) in plans {
            if state == PlanState::Approved {
                return FirstPlan::Created;
            }
            if first == FirstPlan::None && state != PlanState::Discarded {
                first = FirstPlan::Open(id, state);
            }
        }
        first
    }
}

/// The names of the steps, in order.
pub const NAMES: [&str; STEPS] = ["Connect an agent", "Create a project", "Make the first plan"];
pub const DEFAULT_AGENT: &str = "Default agent: it makes your plans when you select no other agent.";
/// The texts of the step "Create a project" with no project.
pub const NEW_PROJECT: [&str; 2] = [
    "Select the folder of your code. The project gets its name, and the agents that start there find the board.",
    "You also select how the agents work. Off: you start each agent. Assisted: the agents write and review, and you \
     approve. Automatic: the agents also approve and merge.",
];
/// Where the human finds the work after the first plan.
pub const BOARD_TEXT: &str = "The cards and their status.";
pub const INBOX_TEXT: &str = "The questions of the agents and the drafts of the plans.";
pub const REVIEW_TEXT: &str = "The cards that wait for your approval.";

/// The project of the guide.
#[derive(Clone, Debug, Default)]
pub struct Guide {
    pub project: Option<Project>,
    /// The project has a folder that exists.
    pub linked: bool,
    pub plan: FirstPlan,
}

impl Guide {
    /// `chosen`: the ID of a project. With no such project, the guide has the newest one.
    pub fn read(svc: &Service, projects: &[Project], chosen: Option<i64>) -> Self {
        let saved = projects.iter().find(|p| Some(p.id) == chosen);
        let Some(p) = saved.or_else(|| projects.iter().max_by_key(|p| p.id)) else { return Self::default() };
        let plans = svc.project_plans(p.id).or_log("read.project_plans").unwrap_or_default();
        Self {
            linked: svc.repo_path(&p.key).or_log("read.repo_path").flatten().is_some(),
            plan: FirstPlan::of(plans.iter().map(|p| (p.plan.id, p.plan.state))),
            project: Some(p.clone()),
        }
    }

    pub fn steps(&self, clis: &[AgentCli]) -> [bool; STEPS] {
        steps(clis.iter().any(AgentCli::connected), self.linked, self.plan)
    }
}

/// The title of the page and its text.
pub fn heading(done: bool) -> (&'static str, &'static str) {
    if done {
        ("You are ready", "Your first plan has its cards. This is how the work continues.")
    } else {
        ("Getting started", "One board for you and your agents. Three steps to your first plan.")
    }
}

/// The text of the step "Connect an agent".
pub fn agent_text(clis: &[AgentCli]) -> String {
    let names: Vec<&str> = clis.iter().filter(|cli| cli.connected()).map(AgentCli::name).collect();
    if !names.is_empty() {
        format!("Connected: {}.", names.join(", "))
    } else if clis.iter().all(|cli| cli.path.is_none()) {
        "No agent CLI is on the PATH. Install one, for example Claude Code or Codex, and sign in to it. Then select \
         \"Check again\"."
            .to_string()
    } else {
        "Kartaro found these agent CLIs. \"Connect\" gives them the tools of the board. Start each CLI one time in a \
         terminal to sign in."
            .to_string()
    }
}

/// The text of the step "Make the first plan" and its button. `ready`: the steps before it are done.
pub fn plan_text(plan: FirstPlan, ready: bool) -> (&'static str, Option<&'static str>) {
    match plan {
        FirstPlan::Created => ("The cards of the plan are on the board.", None),
        FirstPlan::Open(_, PlanState::Planning) => {
            ("The agent reads your code and makes the plan. It can ask you questions.", Some("Show the agent"))
        }
        FirstPlan::Open(_, PlanState::Failed) => ("The agent stopped before it sent a plan.", Some("Open the plan")),
        FirstPlan::Open(..) => (
            "The draft is ready. Read the cards, then create them. No agent works on them before that.",
            Some("Review the draft"),
        ),
        FirstPlan::None if !ready => ("First connect an agent and link the folder of a project.", None),
        FirstPlan::None => (
            "Write what you want to build or change. The agent reads the code and sends a draft with the cards. You \
             approve the draft.",
            Some("Plan with agent…"),
        ),
    }
}

/// The steps that are done, in order.
fn steps(agent: bool, linked: bool, plan: FirstPlan) -> [bool; STEPS] {
    [agent, linked, plan == FirstPlan::Created]
}

/// `true` when the guide opens by itself at the start: the user has no project (G-155, G-159).
pub fn opens_by_itself(projects: usize) -> bool {
    projects == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_user_has_no_step() {
        assert_eq!(steps(false, false, FirstPlan::of([])), [false; STEPS]);
        assert_eq!(steps(true, false, FirstPlan::None), [true, false, false]);
    }

    #[test]
    fn the_newest_open_plan_is_the_first_plan() {
        for state in [PlanState::Planning, PlanState::Ready, PlanState::Failed] {
            let plan = FirstPlan::of([(3, PlanState::Discarded), (2, state), (1, PlanState::Failed)]);
            assert_eq!(plan, FirstPlan::Open(2, state));
            assert_eq!(steps(true, true, plan), [true, true, false]);
        }
        assert_eq!(FirstPlan::of([(1, PlanState::Discarded)]), FirstPlan::None);
    }

    #[test]
    fn an_approved_plan_ends_the_guide() {
        let plan = FirstPlan::of([(2, PlanState::Planning), (1, PlanState::Approved)]);
        assert_eq!(steps(true, true, plan), [true; STEPS]);
    }

    #[test]
    fn each_state_has_its_text() {
        assert_eq!((heading(false).0, heading(true).0), ("Getting started", "You are ready"));
        let target = kartaro_core::connect::targets("kartaro").remove(0);
        let mut cli = AgentCli { target, path: None, state: kartaro_core::connect::ConnectState::NotConnected };
        assert!(agent_text(&[]).starts_with("No agent CLI"));
        assert!(agent_text(std::slice::from_ref(&cli)).starts_with("No agent CLI"));
        cli.path = Some("/bin/claude".into());
        assert!(agent_text(std::slice::from_ref(&cli)).starts_with("Kartaro found"));
        cli.state = kartaro_core::connect::ConnectState::Connected;
        assert_eq!(agent_text(std::slice::from_ref(&cli)), "Connected: Claude Code.");
        assert_eq!(Guide::default().steps(&[cli]), [true, false, false]);
        for (plan, ready, button) in [
            (FirstPlan::Created, true, None),
            (FirstPlan::None, false, None),
            (FirstPlan::None, true, Some("Plan with agent…")),
            (FirstPlan::Open(1, PlanState::Planning), true, Some("Show the agent")),
            (FirstPlan::Open(1, PlanState::Failed), true, Some("Open the plan")),
            (FirstPlan::Open(1, PlanState::Ready), true, Some("Review the draft")),
        ] {
            assert_eq!(plan_text(plan, ready).1, button);
        }
    }

    #[test]
    fn the_guide_has_the_chosen_or_the_newest_project() {
        let dir = std::env::temp_dir().join(format!("kartaro-app-guide-{}", std::process::id()));
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        assert!(Guide::read(&svc, &[], None).project.is_none());
        svc.create_project("one", "One").unwrap();
        svc.create_project("two", "Two").unwrap();
        svc.link_repo("one", "path:one", Some(&dir)).unwrap();
        let projects = svc.list_projects().unwrap();
        let one = projects.iter().find(|p| p.key == "one").unwrap().id;
        let guide = Guide::read(&svc, &projects, Some(one));
        assert_eq!((guide.project.unwrap().key.as_str(), guide.linked), ("one", true));
        let guide = Guide::read(&svc, &projects, Some(99));
        assert_eq!((guide.project.unwrap().key.as_str(), guide.linked), ("two", false));
        drop(svc);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_guide_opens_only_without_a_project() {
        assert!(opens_by_itself(0));
        assert!(!opens_by_itself(1));
    }
}
