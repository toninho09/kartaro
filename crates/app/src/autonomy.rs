//! The three presets of the autonomy of a project (P-84).

use kartaro_core::config::Config;
use kartaro_core::{Autonomy, Error, RuleKind, Service, Workflow};

use crate::marks::Names;

pub fn name(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Off => "Off",
        Autonomy::Assisted => "Assisted",
        Autonomy::Automatic => "Automatic",
    }
}

pub fn text(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Off => "No agent starts by itself. You can still run one on a card.",
        Autonomy::Assisted => "Agents write and review the code. You approve each card.",
        Autonomy::Automatic => "Agents write, review, approve and merge. Cards go to Done without you.",
    }
}

/// The agents of `wf` that can stop to ask for a permission: the ones that Kartaro can permit, and the others.
pub fn asking_agents(svc: &Service, config: &Config, wf: &Workflow) -> (Vec<String>, Vec<String>) {
    let mut wf = wf.clone();
    for kind in RuleKind::ALL {
        let choice = &mut wf.rule_mut(kind).choice;
        // A choice of a member has no agent until the core fills it (P-132).
        *choice = svc.expand_choice(choice.clone()).unwrap_or_else(|_| choice.clone());
    }
    config.asking_agents(&wf).into_iter().partition(|bin| config.can_skip_permissions(bin))
}

/// The names of agents, for example `Claude Code and Codex`.
/// The cards that start agents when the project `key` gets the preset `mode`. A stage that is on started its cards
/// already.
pub fn ready_cards(svc: &Service, key: &str, wf: &Workflow, mode: Autonomy) -> Result<usize, Error> {
    let starts = |kind: &RuleKind| mode != Autonomy::Off && !wf.rule(*kind).enabled;
    RuleKind::ALL.into_iter().filter(starts).try_fold(0, |sum, kind| Ok(sum + svc.count_rule_cards(key, kind)?))
}

pub fn agent_names(names: &Names, bins: &[String]) -> String {
    bins.iter().map(|bin| names.cli(bin)).collect::<Vec<_>>().join(" and ")
}
