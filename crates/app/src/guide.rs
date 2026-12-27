//! The steps of "Getting started" (G-155).

use kartaro_core::PlanState;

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

/// The steps that are done, in order.
pub fn steps(agent: bool, linked: bool, plan: FirstPlan) -> [bool; STEPS] {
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
    fn the_guide_opens_only_without_a_project() {
        assert!(opens_by_itself(0));
        assert!(!opens_by_itself(1));
    }
}
