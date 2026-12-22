//! The default prompts of the agents. The user can change each one in `[prompts]` of
//! `config.toml` (G-112).

/// A default prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// "Run agent" and "Send to agent" for a card.
    Task,
    /// The workflow rules.
    Work,
    Changes,
    Review,
    /// The text after the prompt of a workflow run that starts again.
    Resume,
    /// "Plan with agent".
    Plan,
    /// "Ask for changes" of a plan.
    PlanChanges,
}

impl PromptKind {
    pub const ALL: [PromptKind; 7] =
        [Self::Task, Self::Work, Self::Changes, Self::Review, Self::Resume, Self::Plan, Self::PlanChanges];

    /// The key in `[prompts]`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Work => "work",
            Self::Changes => "changes",
            Self::Review => "review",
            Self::Resume => "resume",
            Self::Plan => "plan",
            Self::PlanChanges => "plan_changes",
        }
    }

    /// The text of Kartaro.
    pub fn builtin(self) -> &'static str {
        match self {
            Self::Task => "Work on {ref} in Kartaro. Read the task with get_task, then move it to doing.",
            Self::Work => {
                "Work on {ref} in Kartaro. Read the task with get_task, then move it to doing. When the work is done, \
                 commit it and move the task to review with update_task and the code."
            }
            Self::Changes => {
                "The review of {ref} in Kartaro asks for changes. Read the task and its latest comments with get_task, \
                 move it to doing and make the changes. Then commit and move the task to review with the code."
            }
            Self::Review => {
                "Review the code of {ref} in Kartaro. Read the task with get_task and look at the commits of its latest \
                 code round. Do not change files. Then call review_task with the verdict approve or changes, and a \
                 comment that gives the file and the line of each problem."
            }
            Self::Resume => {
                "You worked on this task before: continue from its current state and read the latest comments."
            }
            Self::Plan => {
                "Make a plan for the project {project} in Kartaro. The goal:\n\n{goal}\n\n\
                 Read the repository first. If something important is not clear, ask me here. \
                 Do not change files and do not create tasks. \
                 Then call the Kartaro tool propose_plan with plan {plan} and the list of tasks. \
                 Make each task small: one agent can finish it and one person can review it. \
                 In the description, write what to do and how to check it. \
                 Use waits_on for a task that needs the code of an earlier task. \
                 I review the draft in Kartaro. If I ask for a change here, call propose_plan again with the whole list \
                 and give in was the old position of each task that you keep."
            }
            Self::PlanChanges => {
                "I reviewed the draft of plan {plan} in Kartaro. Call get_plan with plan {plan}: it has my changes and \
                 my comments. Keep my changes, do what the comments ask, then call propose_plan with the whole list \
                 and give in was the old position of each task that you keep. Do not change files."
            }
        }
    }

    /// The fields that the text must have. Without them, the agent does not know its work.
    pub fn required(self) -> &'static [&'static str] {
        match self {
            Self::Resume => &[],
            Self::Plan => &["{goal}", "{plan}"],
            Self::PlanChanges => &["{plan}"],
            _ => &["{ref}"],
        }
    }
}
