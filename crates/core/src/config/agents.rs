//! The agent CLIs: their commands, prompts and defaults.
//! Doc: docs/architecture/config.md

use super::*;
use crate::connect::ConnectState;
use crate::workflow::{Autonomy, AutonomySetup, RuleKind, Workflow};

impl Config {
    /// Removes the custom agent and its commands (G-97). The commands of a known agent stay.
    pub fn remove_custom_agent(&mut self) {
        let custom = std::mem::take(&mut self.custom_agent);
        let custom = custom.trim();
        if !RUN_AGENTS.iter().any(|(bin, _)| *bin == custom) {
            self.agent_commands.remove(custom);
            self.agent_defaults.remove(custom);
            if self.default_agent == custom {
                self.default_agent.clear();
            }
            self.hidden_agents.retain(|b| b != custom);
            self.shown_agents.retain(|b| b != custom);
        }
    }

    /// Shows or hides an agent in the lists and the commands (G-104).
    pub fn show_agent(&mut self, bin: &str, show: bool) {
        self.hidden_agents.retain(|b| b != bin);
        self.shown_agents.retain(|b| b != bin);
        let list = if show { &mut self.shown_agents } else { &mut self.hidden_agents };
        list.push(bin.to_string());
    }

    /// `true` when the lists show `bin`: the choice of the user, else only a connected agent (G-156).
    /// The custom agent has no connection that Kartaro knows, so it shows.
    pub fn shows_agent(&self, bin: &str) -> bool {
        let has = |list: &[String]| list.iter().any(|b| b == bin);
        !has(&self.hidden_agents) && (has(&self.shown_agents) || !has(&self.unconnected_agents))
    }

    /// Sets if `bin` runs without permission questions (P-79). The saved commands do not change.
    pub fn set_skip_permissions(&mut self, bin: &str, skip: bool) {
        self.skip_permissions.retain(|b| b != bin);
        if skip {
            self.skip_permissions.push(bin.to_string());
        }
    }

    /// `true` when a command of `bin` can take the option that skips the permissions (P-79).
    pub fn can_skip_permissions(&self, bin: &str) -> bool {
        [RunMode::Kartaro, RunMode::Headless]
            .into_iter()
            .any(|mode| session::with_skip(bin, &self.template(bin, mode)).is_some())
    }

    /// `true` when the command of `bin` in `mode` has the option that skips the permissions.
    pub fn skips_permissions(&self, bin: &str, mode: RunMode) -> bool {
        self.command_for(bin, mode).split(' ').any(|w| session::skips(bin, w))
    }

    /// Looks for the known CLIs and the ACP programs in the folders of `path` (P-74, P-88), and reads
    /// which CLIs are connected (G-156).
    pub fn find_agents(&mut self, path: &str) {
        let missing = RUN_AGENTS.iter().filter(|(bin, _)| connect::find_on_path(bin, path).is_none());
        self.missing_agents = missing.map(|(bin, _)| bin.to_string()).collect();
        let unconnected =
            connect::targets("kartaro").into_iter().filter(|t| connect::state(t) != ConnectState::Connected);
        self.unconnected_agents = unconnected.map(|t| t.bin.to_string()).collect();
        let no_adapter = |bin: &String| {
            let command = self.template(bin, RunMode::Acp);
            command.split(' ').next().is_none_or(|program| connect::find_on_path(program, path).is_none())
        };
        self.missing_adapters = self.all_agents().into_iter().map(|(bin, _)| bin).filter(no_adapter).collect();
    }

    /// `all_agents` without the ones that do not show (G-104, G-156), for Settings.
    pub fn visible_agents(&self) -> Vec<(String, String)> {
        self.all_agents().into_iter().filter(|(bin, _)| self.shows_agent(bin)).collect()
    }

    /// The agents that the menus and the commands show: `visible_agents` without the CLIs that are
    /// not installed (P-74). A CLI with a command of the user stays: the command can start another file.
    pub fn run_agents(&self) -> Vec<(String, String)> {
        let missing = |bin: &String| self.missing_agents.contains(bin) && !self.agent_commands.contains_key(bin);
        self.visible_agents().into_iter().filter(|(bin, _)| !missing(bin)).collect()
    }

    /// The agents of "Run agent": `RUN_AGENTS`, then the custom agent when it is set (G-89).
    /// The custom agent has its binary as its name.
    pub fn all_agents(&self) -> Vec<(String, String)> {
        let mut agents: Vec<(String, String)> =
            RUN_AGENTS.iter().map(|(bin, name)| (bin.to_string(), name.to_string())).collect();
        let custom = self.custom_agent.trim();
        if !custom.is_empty() && !agents.iter().any(|(bin, _)| bin == custom) {
            agents.push((custom.to_string(), custom.to_string()));
        }
        agents
    }

    /// The default prompt `kind`: the text of the user, or the text of Kartaro (G-112).
    pub fn prompt(&self, kind: PromptKind) -> &str {
        self.prompts.get(kind.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or(kind.builtin())
    }

    /// Changes the default prompt `kind`. An empty text, or the text of Kartaro, removes the change.
    pub fn set_prompt(&mut self, kind: PromptKind, text: &str) -> Result<(), Error> {
        let text = text.trim();
        if text.is_empty() || text == kind.builtin() {
            self.prompts.remove(kind.as_str());
            return Ok(());
        }
        if let Some(field) = kind.required().iter().find(|f| !text.contains(**f)) {
            return Err(Error::Invalid(format!("the prompt needs {field}")));
        }
        self.prompts.insert(kind.as_str().into(), text.into());
        Ok(())
    }

    /// The prompt template for `agent`: the saved text, or the default when it is missing or empty.
    pub fn prompt_for(&self, agent: &str) -> String {
        self.agent_prompts
            .get(agent)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(self.prompt(PromptKind::Task))
            .to_string()
    }

    /// The CLI that works when the user selects no other one (P-44): the saved one, else the first
    /// installed one (P-74), else the first visible one. A hidden agent does not count.
    pub fn default_agent(&self) -> String {
        let (visible, installed) = (self.visible_agents(), self.run_agents());
        // The user selected the saved one, so it stays when it is not connected.
        let all = self.all_agents();
        let saved = all.iter().find(|(bin, _)| *bin == self.default_agent && !self.hidden_agents.contains(bin));
        saved
            .or(installed.first())
            .or(visible.first())
            .map_or_else(|| RUN_AGENTS[0].0.to_string(), |(bin, _)| bin.clone())
    }

    /// Fills the empty parts of `choice` with the defaults (P-44). An agent profile can have its own
    /// model, so a selected profile gets no default. The default profile is only for a choice with no
    /// options. An effort that the CLI cannot take in `mode` goes away.
    pub fn resolve(&self, mut choice: AgentChoice, mode: RunMode) -> AgentChoice {
        if choice.agent.is_empty() {
            choice.agent = self.default_agent();
        }
        if let Some(d) = self.agent_defaults.get(&choice.agent).filter(|_| choice.profile.is_empty()) {
            if choice.model.is_empty() && choice.effort.is_empty() {
                choice.profile = d.profile.clone();
            }
            // Another model can refuse the default effort (P-148).
            let effort = if choice.model.is_empty() || choice.model == d.model { d.effort.as_str() } else { "" };
            for (value, default) in [(&mut choice.model, d.model.as_str()), (&mut choice.effort, effort)] {
                if value.is_empty() {
                    *value = default.into();
                }
            }
        }
        let known = RUN_AGENTS.iter().any(|(bin, _)| *bin == choice.agent);
        if known && !self.takes(&choice.agent, AgentOption::Effort, Some(mode)) {
            choice.effort.clear();
        }
        choice
    }

    /// `true` when `bin` can take the option: Kartaro knows its argument, or the command of the user
    /// has the field of the option. `None` = in one of the modes.
    pub fn takes(&self, bin: &str, option: AgentOption, mode: Option<RunMode>) -> bool {
        let modes = mode.map_or(vec![RunMode::Kartaro, RunMode::Headless], |m| vec![m]);
        modes.into_iter().any(|mode| {
            // The agent has its own list of models and efforts, but no profiles.
            if mode == RunMode::Acp {
                return option != AgentOption::Profile;
            }
            let command = self.command_for(bin, mode);
            command.contains(option.field()) || session::argument(bin, &command, option).is_some()
        })
    }

    /// The headless command that Kartaro can propose for `bin` (P-75). `None`: Kartaro knows none, or
    /// the user has a headless command.
    pub fn proposed_headless(&self, bin: &str) -> Option<&'static str> {
        let saved = self.agent_commands.get(bin).is_some_and(|c| !c.headless.trim().is_empty());
        (bin == "claude" && !saved).then_some(CLAUDE_PERMITTED)
    }

    /// Saves the proposed headless command of `bin`. The human decides it: the agent gets more permissions.
    pub fn permit_headless(&mut self, bin: &str) {
        if let Some(command) = self.proposed_headless(bin) {
            self.agent_commands.entry(bin.into()).or_default().headless = command.into();
        }
    }

    /// The command template of `bin` in `mode` (G-86), with the option that skips the permissions
    /// when the human selected it (P-79).
    pub fn command_for(&self, bin: &str, mode: RunMode) -> String {
        let template = self.template(bin, mode);
        // In a conversation, Kartaro answers the permission requests itself.
        if mode == RunMode::Acp || !self.skip_permissions.iter().any(|b| b == bin) {
            return template;
        }
        session::with_skip(bin, &template).unwrap_or(template)
    }

    /// A preset with the CLIs of this computer (P-84). `author` is the agent of the stage `work`.
    pub fn autonomy_setup(&self, mode: Autonomy, author: &AgentChoice) -> AutonomySetup {
        let author = if author.agent.is_empty() { self.default_agent() } else { author.agent.clone() };
        AutonomySetup { mode, author, installed: self.run_agents().into_iter().map(|(bin, _)| bin).collect() }
    }

    /// The agents of the stages of `wf` that can stop to ask for a permission (P-84). Pi has no permissions.
    pub fn asking_agents(&self, wf: &Workflow) -> Vec<String> {
        let mut found = Vec::new();
        for kind in RuleKind::ALL {
            let choice = &wf.rule(wf.agent_rule(kind)).choice;
            let mode = self.run_mode(choice, wf.rule(kind).mode);
            let agent = self.resolve(choice.clone(), mode).agent;
            let skips = self.skip_permissions.contains(&agent) || self.skips_permissions(&agent, mode);
            if agent != "pi" && !skips && !found.contains(&agent) {
                found.push(agent);
            }
        }
        found
    }

    /// The mode of `choice` when a stage has the mode `selected` (P-80). `None`: the default of the agent.
    pub fn run_mode(&self, choice: &AgentChoice, selected: Option<RunMode>) -> RunMode {
        selected.unwrap_or_else(|| {
            // A conversation cannot use a profile, so a choice with a profile opens in a terminal.
            let choice = self.resolve(choice.clone(), RunMode::Acp);
            let agent = &choice.agent;
            let ready = self.can_talk(agent) && !self.missing_adapters.contains(agent);
            if self.wants_acp(agent) && ready && choice.profile.is_empty() { RunMode::Acp } else { RunMode::Kartaro }
        })
    }

    /// "Use ACP" of `bin`. It is on until the user turns it off (P-88).
    pub fn wants_acp(&self, bin: &str) -> bool {
        self.agent_defaults.get(bin).is_none_or(|d| d.acp)
    }

    /// The mode of an agent of a schedule. It has no terminal, so the default is headless.
    pub fn schedule_mode(&self, choice: &AgentChoice, selected: Option<RunMode>) -> RunMode {
        match self.run_mode(choice, selected) {
            RunMode::Acp => RunMode::Acp,
            _ => RunMode::Headless,
        }
    }

    /// `true` when Kartaro knows a command that starts `bin` as an ACP server.
    pub fn can_talk(&self, bin: &str) -> bool {
        !self.template(bin, RunMode::Acp).is_empty()
    }

    /// The saved text of the command, or the default.
    fn template(&self, bin: &str, mode: RunMode) -> String {
        let saved = self.agent_commands.get(bin).map(|c| match mode {
            RunMode::Terminal | RunMode::Kartaro => c.terminal.trim(),
            RunMode::Headless => c.headless.trim(),
            RunMode::Acp => c.acp.trim(),
        });
        match saved {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => default_command(bin, mode),
        }
    }

    /// The favorite models of the CLI `bin`. Empty when the config has none.
    pub fn favorite_models(&self, bin: &str) -> &[String] {
        self.agent_defaults.get(bin).map_or(&[], |d| d.favorite_models.as_slice())
    }

    /// Marks or unmarks `model` as a favorite of the CLI `bin`. With `on`, the model goes at the end
    /// when it is not there. Without `on`, the model goes away.
    pub fn set_favorite_model(&mut self, bin: &str, model: &str, on: bool) {
        if on {
            let favorites = &mut self.agent_defaults.entry(bin.to_string()).or_default().favorite_models;
            if !favorites.iter().any(|m| m == model) {
                favorites.push(model.to_string());
            }
        } else if let Some(d) = self.agent_defaults.get_mut(bin) {
            d.favorite_models.retain(|m| m != model);
            if *d == AgentDefaults::default() {
                self.agent_defaults.remove(bin);
            }
        }
    }
}

/// The options of one agent CLI when the user selects nothing else (P-44). An empty text: the CLI decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentDefaults {
    pub profile: String,
    pub model: String,
    pub effort: String,
    /// The agent opens as an ACP conversation, not in a terminal, when a stage selects no mode (P-80).
    /// On by default (P-88), so the file has only `false`.
    #[serde(skip_serializing_if = "Clone::clone")]
    pub acp: bool,
    /// The models that the lists show for the custom agent. Kartaro cannot ask its CLI.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// The models that the user marks as favorites for the CLI. The lists show them first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub favorite_models: Vec<String>,
}

impl Default for AgentDefaults {
    fn default() -> Self {
        Self {
            profile: String::new(),
            model: String::new(),
            effort: String::new(),
            acp: true,
            models: Vec::new(),
            favorite_models: Vec::new(),
        }
    }
}

/// An option of an agent CLI (P-44).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentOption {
    Profile,
    Model,
    Effort,
}

impl AgentOption {
    /// The field of a command template. Kartaro puts the value there.
    pub fn field(self) -> &'static str {
        match self {
            AgentOption::Profile => "{agent}",
            AgentOption::Model => "{model}",
            AgentOption::Effort => "{effort}",
        }
    }
}

/// The command templates of one agent CLI (G-86). `{prompt}` becomes the quoted prompt.
/// An empty text gives the default command.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommands {
    #[serde(default)]
    pub terminal: String,
    #[serde(default)]
    pub headless: String,
    /// The command that starts the agent as an ACP server (P-80). It has no prompt.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub acp: String,
}

/// The mode of "Run agent" (G-86).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunMode {
    /// The agent runs in a terminal window, and the user can talk to it.
    Terminal,
    /// The agent runs with no window. Its output goes to a log file.
    Headless,
    /// The agent runs in a terminal in the Kartaro window (G-87). It uses the terminal command.
    Kartaro,
    /// Kartaro talks to the agent with the Agent Client Protocol and shows the conversation (P-80).
    Acp,
}

impl RunMode {
    /// The mode of a saved text. An unknown text is a terminal in Kartaro, as before the modes had names.
    pub(crate) fn parse(text: &str) -> Self {
        let all = [RunMode::Terminal, RunMode::Headless, RunMode::Acp];
        all.into_iter().find(|m| m.as_str() == text).unwrap_or(RunMode::Kartaro)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::Terminal => "terminal",
            RunMode::Headless => "headless",
            RunMode::Kartaro => "kartaro",
            RunMode::Acp => "acp",
        }
    }
}

/// The agent CLIs of "Run agent": the binary and the name in the UI (G-86, G-89).
// decisions (G-114)
pub const RUN_AGENTS: [(&str, &str); 11] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("agy", "Antigravity CLI"),
    ("gemini", "Gemini CLI"),
    ("opencode", "OpenCode"),
    ("pi", "Pi"),
    ("cursor-agent", "Cursor CLI"),
    // The short name `cmd` is the shell of Windows (P-78).
    ("commandcode", "Command Code"),
    ("copilot", "Copilot CLI"),
    ("junie", "Junie"),
    ("grok", "Grok"),
];

/// Claude Code with the permissions for the files, git and the tools of Kartaro (P-75).
const CLAUDE_PERMITTED: &str = r#"claude -p {prompt} --allowedTools "mcp__kartaro" "Edit" "Write" "Bash(git:*)""#;

/// The default command of `bin` in `mode` (G-86). An unknown CLI gets `<bin> {prompt}`.
pub fn default_command(bin: &str, mode: RunMode) -> String {
    let text = match (bin, mode) {
        ("claude", RunMode::Headless) => "claude -p {prompt}",
        ("codex", RunMode::Headless) => "codex exec {prompt}",
        ("agy", RunMode::Terminal | RunMode::Kartaro) => "agy -i {prompt}",
        ("agy", RunMode::Headless) => "agy -p {prompt}",
        ("gemini", RunMode::Terminal | RunMode::Kartaro) => "gemini -i {prompt}",
        ("gemini", RunMode::Headless) => "gemini -p {prompt}",
        ("opencode", RunMode::Terminal | RunMode::Kartaro) => "opencode --prompt {prompt}",
        ("opencode", RunMode::Headless) => "opencode run {prompt}",
        ("pi", RunMode::Headless) => "pi -p {prompt}",
        // Without `--trust`, a headless run stops in each new folder, for example a worktree (P-46).
        ("cursor-agent", RunMode::Headless) => "cursor-agent -p --trust {prompt}",
        ("commandcode", RunMode::Headless) => "commandcode -p {prompt}",
        ("copilot", RunMode::Terminal | RunMode::Kartaro) => "copilot -i {prompt}",
        // A headless run cannot ask, so Copilot refuses each tool without a rule, also the board (P-86).
        ("copilot", RunMode::Headless) => "copilot --allow-tool=kartaro -p {prompt}",
        ("junie", RunMode::Terminal | RunMode::Kartaro) => "junie --prompt {prompt}",
        ("junie", RunMode::Headless) => "junie --task {prompt}",
        // A headless run cannot ask, so Grok refuses the tools of the board without this rule (P-147).
        ("grok", RunMode::Headless) => "grok --allow mcp__kartaro -p {prompt}",
        // Without `--trust`, Cursor CLI refuses a conversation in each new folder (P-147).
        ("cursor-agent", RunMode::Acp) => "cursor-agent acp --trust",
        ("claude", RunMode::Acp) => "claude-agent-acp",
        ("codex", RunMode::Acp) => "codex-acp",
        ("pi", RunMode::Acp) => "pi-acp",
        ("gemini", RunMode::Acp) => "gemini --acp",
        ("copilot", RunMode::Acp) => "copilot --acp",
        ("junie", RunMode::Acp) => "junie --acp=true",
        ("agy" | "opencode" | "commandcode" | "grok", RunMode::Acp) => return format!("{bin} acp"),
        (_, RunMode::Acp) => "",
        _ => return format!("{bin} {{prompt}}"),
    };
    text.to_string()
}

/// Fills `{project_instructions}` in `template` with `instructions`, and fills the other fields
/// of each part with `fill` (P-69). It does not fill `instructions` again.
pub fn fill_project_instructions(template: &str, instructions: &str, fill: impl Fn(&str) -> String) -> String {
    const FIELD: &str = "{project_instructions}";
    let instructions = instructions.trim();
    if instructions.is_empty() {
        let template = template.replace(&format!("\n\n{FIELD}"), "");
        let template = template.replace(FIELD, "");
        return fill(&template);
    }
    let block = format!("Instructions of the project:\n{instructions}");
    template.split(FIELD).map(fill).collect::<Vec<_>>().join(&block)
}

/// Replaces `{ref}` and `{project_instructions}` in a prompt (G-46, P-69).
pub fn fill_prompt(template: &str, reference: &str, instructions: &str) -> String {
    fill_project_instructions(template, instructions, |part| part.replace("{ref}", reference))
}
