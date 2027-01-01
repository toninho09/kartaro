//! The options of the autonomous mode: what the coordinator of a project can decide with no human.
//! Doc: docs/gui/agents/coordinator.md

use crate::Error;
use crate::workflow::AgentChoice;
use serde::{Deserialize, Serialize};

/// The part of the context, in percent, that starts a new conversation.
pub const CONTEXT_LIMIT: i64 = 70;
/// How many times the coordinator can start a card again before the human gets it.
pub const MAX_STEERS: i64 = 2;
pub const STEERS_RANGE: std::ops::RangeInclusive<i64> = 0..=20;
/// 0 = the context does not start a new conversation.
pub const CONTEXT_RANGE: std::ops::RangeInclusive<i64> = 0..=95;

/// Who approves the draft of a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanApproval {
    /// The coordinator, after the reviewer of the draft approves the same revision.
    #[default]
    Reviewed,
    /// The coordinator, with no review.
    Alone,
    Human,
}

/// Who decides a change of an approved plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeApproval {
    /// The coordinator decides the proposals of the other agents. A reviewer decides its own proposals.
    #[default]
    Others,
    /// The coordinator decides all the proposals.
    All,
    Human,
}

/// Which questions of the cards the coordinator answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionPolicy {
    /// The ones with an answer in the goal, the docs or the memory. A new business rule goes to the human.
    #[default]
    Known,
    All,
    Human,
}

/// What the coordinator does with the team.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamPolicy {
    /// It creates and edits members. It does not archive a member that the human made.
    #[default]
    Edit,
    Full,
    /// The human confirms each change in the conversation.
    Suggest,
}

/// A model that the coordinator can select, with one effort. The same model can have more than one row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowedModel {
    pub agent: String,
    pub model: String,
    /// Empty = all the efforts. The first version of the list saved it as `max_effort`.
    #[serde(alias = "max_effort", skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

impl AllowedModel {
    pub fn text(&self) -> String {
        let effort = if self.effort.is_empty() { "any effort".into() } else { format!("effort {}", self.effort) };
        format!("{} {} ({effort})", self.agent, self.model)
    }

    /// `true` when `choice` has the agent, the model and the effort of this row.
    pub fn is(&self, choice: &AgentChoice) -> bool {
        self.agent == choice.agent && self.model == choice.model && self.effort == choice.effort
    }
}

/// The autonomous mode of a project. Off = only the human controls the plans and the team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoordinatorSettings {
    pub on: bool,
    /// The agent of the conversation.
    pub agent: AgentChoice,
    /// The agent that continues at a usage limit. Empty = wait for the reset.
    pub reserve: AgentChoice,
    pub plans: PlanApproval,
    pub changes: ChangeApproval,
    pub questions: QuestionPolicy,
    pub team: TeamPolicy,
    pub models: Vec<AllowedModel>,
    /// The plans and the loose cards merge into the base branch with no human.
    pub auto_merge: bool,
    pub max_steers: i64,
    /// The coordinator can also start work from the Backlog.
    pub backlog: bool,
    /// The coordinator writes the memory of the project. Off = it suggests notes.
    pub write_memory: bool,
    /// Only the human starts a new conversation: not a failure, a usage limit or a full context.
    pub keep_conversation: bool,
    pub context_limit: i64,
}

impl Default for CoordinatorSettings {
    fn default() -> Self {
        Self {
            on: false,
            agent: AgentChoice::default(),
            reserve: AgentChoice::default(),
            plans: PlanApproval::default(),
            changes: ChangeApproval::default(),
            questions: QuestionPolicy::default(),
            team: TeamPolicy::default(),
            models: Vec::new(),
            auto_merge: false,
            max_steers: MAX_STEERS,
            backlog: false,
            write_memory: true,
            keep_conversation: false,
            context_limit: CONTEXT_LIMIT,
        }
    }
}

impl CoordinatorSettings {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The options with clean texts, or an error.
    pub fn checked(mut self) -> Result<Self, Error> {
        if self.agent.member.is_some() || self.reserve.member.is_some() {
            return Err(Error::Invalid("the coordinator is an agent, not a member of the team".into()));
        }
        self.agent = if self.on { self.agent.checked()? } else { self.agent.cleaned()? };
        self.reserve = self.reserve.cleaned()?;
        if !STEERS_RANGE.contains(&self.max_steers) {
            return Err(Error::Invalid("the coordinator can start a card again 0 to 20 times".into()));
        }
        if !CONTEXT_RANGE.contains(&self.context_limit) {
            return Err(Error::Invalid("the context limit is 0 to 95 percent".into()));
        }
        let mut models: Vec<AllowedModel> = Vec::new();
        for AllowedModel { agent, model, effort } in self.models {
            let choice = AgentChoice { agent, model, effort, ..Default::default() }.checked()?;
            if choice.model.is_empty() {
                return Err(Error::Invalid(format!("select a model of {} for the permitted list", choice.agent)));
            }
            let model = AllowedModel { agent: choice.agent, model: choice.model, effort: choice.effort };
            if models.contains(&model) {
                return Err(Error::Invalid(format!("{} is already in the list", model.text())));
            }
            models.push(model);
        }
        self.models = models;
        if !self.reserve.agent.is_empty() {
            self.check_allowed(&self.reserve)?;
        }
        Ok(self)
    }

    /// The first list for a project that uses `choices`: each model and effort in use, one time.
    /// Kartaro cannot see the model of a profile.
    pub fn suggested_models(choices: impl IntoIterator<Item = AgentChoice>) -> Vec<AllowedModel> {
        let mut models: Vec<AllowedModel> = Vec::new();
        for c in choices.into_iter().filter(|c| !c.model.is_empty() && c.profile.is_empty()) {
            if !models.iter().any(|m| m.is(&c)) {
                models.push(AllowedModel { agent: c.agent, model: c.model, effort: c.effort });
            }
        }
        models
    }

    /// Returns an error when the coordinator cannot select `choice`. Give the choice after `Config::resolve`,
    /// so that the model and the effort are the ones that the CLI gets.
    pub fn check_allowed(&self, choice: &AgentChoice) -> Result<(), Error> {
        let refuse = |why: String| {
            let list: Vec<String> = self.models.iter().map(AllowedModel::text).collect();
            let list = if list.is_empty() { "none".into() } else { list.join(", ") };
            Err(Error::Forbidden(format!("{why}; permitted models: {list}")))
        };
        // A profile can select its own model, and Kartaro cannot see which one.
        if !choice.profile.is_empty() {
            return refuse(format!("the coordinator cannot use the agent profile '{}'", choice.profile));
        }
        if choice.model.is_empty() {
            return refuse(format!("name a model of {}", choice.agent));
        }
        let mut rows = self.models.iter().filter(|m| m.agent == choice.agent && m.model == choice.model).peekable();
        if rows.peek().is_none() {
            return refuse(format!("{} {} is not in the permitted list", choice.agent, choice.model));
        }
        if rows.any(|m| m.effort.is_empty() || m.effort == choice.effort) {
            return Ok(());
        }
        if choice.effort.is_empty() {
            // The CLI then selects its default effort, and Kartaro cannot see which one.
            return refuse(format!("name an effort of {} {}", choice.agent, choice.model));
        }
        refuse(format!(
            "the effort {} of {} {} is not in the permitted list",
            choice.effort, choice.agent, choice.model
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(model: &str, effort: &str) -> AgentChoice {
        AgentChoice { model: model.into(), effort: effort.into(), ..AgentChoice::of("claude") }
    }

    #[test]
    fn the_first_list_has_the_models_in_use() {
        let profile = AgentChoice { profile: "big".into(), ..choice("opus", "low") };
        let list = [
            choice("sonnet", "medium"),
            choice("sonnet", "high"),
            choice("sonnet", "medium"),
            choice("haiku", "low"),
            choice("haiku", ""),
            choice("", "high"),
            profile,
        ];
        let models = CoordinatorSettings::suggested_models(list);
        let text: Vec<_> = models.iter().map(AllowedModel::text).collect();
        assert_eq!(
            text,
            [
                "claude sonnet (effort medium)",
                "claude sonnet (effort high)",
                "claude haiku (effort low)",
                "claude haiku (any effort)"
            ]
        );
    }

    fn settings() -> CoordinatorSettings {
        let model = |model: &str, effort: &str| AllowedModel {
            agent: "claude".into(),
            model: model.into(),
            effort: effort.into(),
        };
        CoordinatorSettings {
            on: true,
            agent: choice("opus", ""),
            models: vec![model("sonnet", "low"), model("sonnet", "high"), model("haiku", "")],
            ..Default::default()
        }
    }

    #[test]
    fn the_list_limits_the_model_and_the_effort() {
        let s = settings().checked().unwrap();
        s.check_allowed(&choice("sonnet", "high")).unwrap();
        s.check_allowed(&choice("sonnet", "low")).unwrap();
        s.check_allowed(&choice("haiku", "")).unwrap();
        s.check_allowed(&choice("haiku", "max")).unwrap();
        for (bad, why) in [
            (choice("sonnet", "medium"), "the effort medium of claude sonnet is not in"),
            (choice("sonnet", ""), "name an effort"),
            (choice("", "low"), "name a model"),
            (choice("opus", "low"), "not in the permitted list"),
            (AgentChoice { profile: "review".into(), ..choice("haiku", "") }, "agent profile"),
        ] {
            let error = s.check_allowed(&bad).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
            assert!(
                error.contains("claude sonnet (effort low), claude sonnet (effort high), claude haiku (any effort)"),
                "{error}"
            );
        }
        let error = CoordinatorSettings::default().check_allowed(&choice("sonnet", "low")).unwrap_err();
        assert!(error.to_string().contains("permitted models: none"));
    }

    #[test]
    fn the_options_are_checked() {
        let bad = |change: fn(&mut CoordinatorSettings)| {
            let mut s = settings();
            change(&mut s);
            s.checked().unwrap_err().to_string()
        };
        assert!(bad(|s| s.agent = AgentChoice::default()).contains("select an agent"));
        assert!(bad(|s| s.agent.member = Some(1)).contains("not a member"));
        assert!(bad(|s| s.max_steers = 21).contains("0 to 20"));
        assert!(bad(|s| s.context_limit = 96).contains("0 to 95"));
        assert!(bad(|s| s.models[0].model.clear()).contains("select a model"));
        assert!(
            bad(|s| s.models[1].effort = "low".into()).contains("claude sonnet (effort low) is already in the list")
        );
        assert!(bad(|s| s.reserve = choice("opus", "")).contains("not in the permitted list"));
        // An agent is necessary only when the mode is on.
        CoordinatorSettings::default().checked().unwrap();
    }

    #[test]
    fn a_saved_text_without_an_option_uses_its_default() {
        let s: CoordinatorSettings = serde_json::from_str(r#"{"on": true}"#).unwrap();
        assert_eq!(s, CoordinatorSettings { on: true, ..Default::default() });
        let old = r#"{"models": [{"agent": "claude", "model": "sonnet", "max_effort": "high"}]}"#;
        let old: CoordinatorSettings = serde_json::from_str(old).unwrap();
        assert_eq!(old.models[0].text(), "claude sonnet (effort high)");
        assert!(serde_json::from_str::<CoordinatorSettings>("{}").unwrap().is_default());
    }
}
