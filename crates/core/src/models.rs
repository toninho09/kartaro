//! The models and the agent profiles that the agent CLIs know (P-44). Kartaro asks the CLI. The format
//! of an answer can change with a new version of the CLI: then the list is empty and the user writes the name.
//! Doc: docs/gui/settings/agents.md

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use serde_json::Value;

use crate::Error;
use crate::config::Config;
use crate::connect;
use crate::cursor;
use crate::platform;
use crate::session;
use crate::workflow::AgentChoice;

const LIMIT: Duration = Duration::from_secs(10);

/// The names for `--model` of Claude Code. It has no command that lists the models.
const CLAUDE_MODELS: [&str; 4] = ["fable", "opus", "sonnet", "haiku"];

/// The agents that OpenCode uses for its own work.
const OPENCODE_INTERNAL: [&str; 3] = ["compaction", "summary", "title"];

type Parse = fn(&str) -> Vec<String>;

/// The arguments that list the models of a CLI, and the reader of the answer.
fn model_command(bin: &str) -> Option<(&'static [&'static str], Parse)> {
    match bin {
        "opencode" => Some((&["models"], first_words)),
        "agy" => Some((&["models"], agy_models)),
        "pi" => Some((&["--list-models"], pi_models)),
        "codex" => Some((&["debug", "models"], codex_models)),
        "cursor-agent" => Some((&["models"], |text| cursor::short_names(&cursor_models(text)))),
        "commandcode" => Some((&["--list-models"], commandcode_models)),
        // Copilot CLI has no command that lists the models.
        "copilot" => Some((&["help", "config"], copilot_models)),
        "junie" => Some((&["list-models"], junie_models)),
        "grok" => Some((&["models"], grok_models)),
        _ => None,
    }
}

/// The arguments that list the profiles of OpenCode, and the reader of the answer.
fn opencode_agents(major: u32) -> (&'static [&'static str], Parse) {
    if major >= 2 { (&["debug", "agents"], opencode_2_profiles) } else { (&["agent", "list"], opencode_profiles) }
}

/// The names of the models of `bin`. Empty: the CLI has no list. It can take some seconds.
pub fn models(config: &Config, bin: &str) -> Result<Vec<String>, Error> {
    if bin == "claude" {
        return Ok(CLAUDE_MODELS.map(String::from).to_vec());
    }
    match model_command(bin) {
        Some((args, parse)) => Ok(parse(&ask(bin, args, &platform::root_dir())?)),
        None => Ok(config.agent_defaults.get(bin).map(|d| d.models.clone()).unwrap_or_default()),
    }
}

/// The agent profiles of `bin` that can do a task in `folder`. Empty: no profile, or no list.
pub fn profiles(bin: &str, folder: &Path) -> Result<Vec<String>, Error> {
    match bin {
        "opencode" => {
            let (args, parse) = opencode_agents(opencode_major());
            Ok(parse(&ask(bin, args, folder)?))
        }
        "agy" => Ok(first_words(&ask(bin, &["agents"], folder)?)),
        "claude" => {
            let home = platform::env_path("CLAUDE_CONFIG_DIR")
                .unwrap_or_else(|| platform::user_home().unwrap_or_default().join(".claude"));
            let mut names = claude_profiles(&home.join("agents"));
            names.extend(claude_profiles(&folder.join(".claude/agents")));
            Ok(unique(names))
        }
        "copilot" => {
            let home = platform::env_path("COPILOT_HOME")
                .unwrap_or_else(|| platform::user_home().unwrap_or_default().join(".copilot"));
            let folders = [home.join("agents"), folder.join(".github/agents"), folder.join(".claude/agents")];
            Ok(unique(folders.iter().flat_map(|f| copilot_profiles(f)).collect()))
        }
        "junie" => {
            let user = platform::user_home().unwrap_or_default();
            let home = platform::env_path("JUNIE_HOME").unwrap_or_else(|| user.join(".junie"));
            let folders =
                [home.join("agents"), user.join(".agents"), folder.join(".junie/agents"), folder.join(".agents")];
            Ok(unique(folders.iter().flat_map(|f| junie_profiles(f)).collect()))
        }
        _ => Ok(Vec::new()),
    }
}

fn unique(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}

/// All the names of Cursor CLI, with the effort (P-147). `models` gives the short names.
pub(crate) fn cursor_names() -> Result<Vec<String>, Error> {
    ask("cursor-agent", &["models"], &platform::root_dir()).map(|text| cursor_models(&text))
}

/// The major version of OpenCode. It updates itself, so each call asks (0.05 s). 0 = not known.
pub(crate) fn opencode_major() -> u32 {
    ask("opencode", &["--version"], &platform::root_dir()).map_or(0, |text| major(&text))
}

/// The first number of a text such as `opencode v2.6.6` or `1.19.5`.
fn major(text: &str) -> u32 {
    let start = text.trim_start_matches(|c: char| !c.is_ascii_digit());
    start.split('.').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

/// OpenCode 1 uses its default agent when it does not know the profile, or when the profile is a
/// subagent. A different agent would be a surprise, so this is an error. OpenCode 2 gives its own error.
pub(crate) fn check_profile(choice: &AgentChoice, folder: &Path) -> Result<(), String> {
    if choice.agent != "opencode" || choice.profile.is_empty() || opencode_major() >= 2 {
        return Ok(());
    }
    // Without a list, OpenCode decides.
    known_profile(&choice.profile, &profiles(&choice.agent, folder).unwrap_or_default())
}

fn known_profile(profile: &str, names: &[String]) -> Result<(), String> {
    if names.is_empty() || names.iter().any(|n| n == profile) {
        return Ok(());
    }
    let names = names.join(", ");
    Err(format!("OpenCode has no agent '{profile}' with the mode primary or all; it has {names}"))
}

/// The efforts that the lists show for a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Efforts {
    pub names: Vec<String>,
    /// `false`: the CLI does not tell the efforts of the model, so `names` are all the efforts of the CLI.
    pub exact: bool,
}

/// The efforts of `model` (P-148). An empty model is the one that the CLI selects. This can start the CLI,
/// but it sends no prompt to a model.
pub fn efforts(bin: &str, model: &str) -> Efforts {
    match model_efforts(bin, model) {
        Some(names) => Efforts { names, exact: true },
        None => Efforts { names: session::efforts(bin).iter().map(|e| e.to_string()).collect(), exact: false },
    }
}

fn model_efforts(bin: &str, model: &str) -> Option<Vec<String>> {
    let list = |args: &[&str]| ask(bin, args, &platform::root_dir()).ok();
    match bin {
        "claude" if model.is_empty() || CLAUDE_MODELS.contains(&model) => {
            Some(session::efforts(bin).iter().map(|e| e.to_string()).collect())
        }
        // Cursor CLI takes an effort only with a model.
        "cursor-agent" if model.is_empty() => Some(Vec::new()),
        "cursor-agent" => cursor::efforts(&cursor_names().ok()?, model),
        "codex" => codex_efforts(&list(&["debug", "models"])?, model),
        "junie" => junie_efforts(&list(&["list-models"])?, model),
        "opencode" if !model.is_empty() => opencode_efforts(&list(&["models", "--verbose"])?, model),
        "agy" => agy_efforts(&list(&["models"])?, model),
        "pi" => pi_efforts(&list(&["--list-models"])?, model),
        "grok" if model.is_empty() => grok_efforts(grok_default(&list(&["models"])?)?),
        "grok" => grok_efforts(model),
        "commandcode" => {
            // An effort that does not exist: the CLI gives the list and stops before it calls the model.
            let model = if model.is_empty() { vec![] } else { vec!["--model", model] };
            let args = [model, vec!["--effort", "kartaro", "-p", "x"]].concat();
            commandcode_efforts(&String::from_utf8_lossy(&output(bin, &args, &platform::root_dir()).ok()??.stderr))
        }
        _ => None,
    }
}

fn ask(bin: &str, args: &[&str], folder: &Path) -> Result<String, Error> {
    match output(bin, args, folder)? {
        Some(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        _ => Err(Error::Invalid(format!("{bin} {} gave no list", args.join(" ")))),
    }
}

/// `None` when the CLI does not stop in time.
fn output(bin: &str, args: &[&str], folder: &Path) -> Result<Option<Output>, Error> {
    let path = platform::login_shell_path();
    let program =
        connect::find_on_path(bin, path).ok_or_else(|| Error::Invalid(format!("{bin} is not on the PATH")))?;
    let mut command = Command::new(program);
    command.args(args).env("PATH", path).current_dir(folder);
    Ok(connect::output_with_limit(command, LIMIT))
}

/// The first word of each line.
fn first_words(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.split_whitespace().next()).map(String::from).collect()
}

/// A table with the columns `provider` and `model`.
fn pi_models(text: &str) -> Vec<String> {
    let rows = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>());
    let mut rows = rows.skip_while(|r| !r.starts_with(&["provider", "model"]));
    rows.next();
    rows.filter(|r| r.len() > 2).map(|r| format!("{}/{}", r[0], r[1])).collect()
}

/// The texts of a JSON list, in the order of the efforts.
fn sorted(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut names: Vec<String> = names.collect();
    names.sort_by_key(|n| cursor::EFFORTS.iter().position(|e| e == n).unwrap_or(usize::MAX));
    names
}

/// `{"slug": "…", "supported_reasoning_levels": [{"effort": "low"}]}` for each model.
fn codex_efforts(text: &str, model: &str) -> Option<Vec<String>> {
    let json: Value = serde_json::from_str(text).ok()?;
    let found = json["models"].as_array()?.iter().find(|m| m["slug"] == model)?;
    let levels = found["supported_reasoning_levels"].as_array()?.iter();
    Some(sorted(levels.filter_map(|l| l["effort"].as_str()).map(String::from)))
}

/// `{"id": "…", "efforts": ["low"]}` for each model.
fn junie_efforts(text: &str, model: &str) -> Option<Vec<String>> {
    let json: Value = serde_json::from_str(text).ok()?;
    let found = json["models"].as_array()?.iter().find(|m| m["id"] == model)?;
    Some(sorted(found["efforts"].as_array()?.iter().filter_map(|e| e.as_str()).map(String::from)))
}

/// The line `provider/model`, then JSON with `{"variants": {"low": {}}}`.
fn opencode_efforts(text: &str, model: &str) -> Option<Vec<String>> {
    let start = text.split_inclusive('\n').scan(0, |at, l| {
        *at += l.len();
        Some((*at, l.trim_end()))
    });
    let (start, _) = start.into_iter().find(|(_, l)| *l == model)?;
    let json: Value = serde_json::Deserializer::from_str(&text[start..]).into_iter().next()?.ok()?;
    Some(sorted(json["variants"].as_object()?.keys().cloned()))
}

/// Names such as `gemini-helium-high`: the lists show the model and the effort apart.
fn agy_models(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in first_words(text) {
        let short = cursor::split_effort(&name).0;
        if !names.iter().any(|n| n == short) {
            names.push(short.into());
        }
    }
    names
}

/// A name that has an effort takes no other effort.
fn agy_efforts(text: &str, model: &str) -> Option<Vec<String>> {
    let list = first_words(text);
    if list.iter().any(|n| n == model) {
        return Some(Vec::new());
    }
    let names = list.iter().map(|n| cursor::split_effort(n)).filter(|(m, _)| *m == model);
    let names = sorted(names.map(|(_, e)| e.to_string()));
    (!names.is_empty()).then_some(names)
}

/// The column `thinking` is `yes` or `no`. The list does not have the levels.
fn pi_efforts(text: &str, model: &str) -> Option<Vec<String>> {
    let rows = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>());
    let mut rows = rows.skip_while(|r| !r.starts_with(&["provider", "model"]));
    let column = rows.next()?.iter().position(|c| *c == "thinking")?;
    let row = rows.find(|r| r.len() > column && format!("{}/{}", r[0], r[1]) == model)?;
    (row[column] == "no").then(Vec::new)
}

fn grok_default(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.trim().strip_prefix("Default model:")).map(str::trim)
}

/// Grok gives no list. It ignores the effort of Grok 4.7 with a warning.
fn grok_efforts(model: &str) -> Option<Vec<String>> {
    (model == "grok-4.7").then(Vec::new)
}

/// `Unknown effort "x". Supported: low, high.` or `Kimi K2.5 has no adjustable reasoning effort.`
fn commandcode_efforts(text: &str) -> Option<Vec<String>> {
    if text.contains("has no adjustable reasoning effort") {
        return Some(Vec::new());
    }
    let (_, list) = text.split_once("Supported: ")?;
    Some(list.lines().next()?.trim().trim_end_matches('.').split(", ").map(String::from).collect())
}

/// Lines such as `gpt-5 - GPT-5 (default)`, between a title and a tip, with an empty line around them.
fn cursor_models(text: &str) -> Vec<String> {
    let rows = text.lines().map(str::trim).skip_while(|l| *l != "Available models").skip(2);
    first_words(&rows.take_while(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"))
}

/// Lines such as `  * grok-4.7 (default)`, after a title.
fn grok_models(text: &str) -> Vec<String> {
    let rows = text.lines().map(str::trim).skip_while(|l| *l != "Available models:").skip(1);
    let rows = rows.take_while(|l| !l.is_empty()).map(|l| l.trim_start_matches(['*', '-', ' ']));
    first_words(&rows.collect::<Vec<_>>().join("\n"))
}

/// Lines such as `gpt-5.5    latest model`, in groups with a title. Text about the CLI comes after them.
fn commandcode_models(text: &str) -> Vec<String> {
    let rows = text.lines().skip_while(|l| !l.starts_with("Available models")).skip(1);
    let rows = rows.take_while(|l| !l.starts_with("Pass the full id"));
    // A title has no description after two spaces.
    let names = rows.filter_map(|l| l.split_once("  ")).map(|(name, _)| name);
    names.filter(|n| !n.is_empty() && !n.contains(' ')).map(String::from).collect()
}

/// JSON: `{"models": [{"slug": "…", "visibility": "list"}]}`.
fn codex_models(text: &str) -> Vec<String> {
    let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let models = json["models"].as_array().into_iter().flatten();
    models.filter(|m| m["visibility"] != "hide").filter_map(|m| m["slug"].as_str()).map(String::from).collect()
}

/// JSON: `{"models": [{"id": "…"}]}`.
fn junie_models(text: &str) -> Vec<String> {
    let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let models = json["models"].as_array().into_iter().flatten();
    models.filter_map(|m| m["id"].as_str()).map(String::from).collect()
}

/// The help of the setting `model` has one line for each model, such as `- "gpt-5"`.
fn copilot_models(text: &str) -> Vec<String> {
    let rows = text.lines().map(str::trim).skip_while(|l| !l.starts_with("`model`:")).skip(1);
    rows.map_while(|l| l.strip_prefix("- \"")?.strip_suffix('"')).map(String::from).collect()
}

/// Lines such as `build (primary)`. The permissions of the agent come after each line, as JSON.
fn opencode_profiles(text: &str) -> Vec<String> {
    let names = text.lines().filter_map(|l| l.strip_suffix(" (primary)").or_else(|| l.strip_suffix(" (all)")));
    names.filter(|n| !n.starts_with(' ') && !OPENCODE_INTERNAL.contains(n)).map(String::from).collect()
}

/// JSON: `[{"id": "build", "mode": "primary", "hidden": false}]`.
fn opencode_2_profiles(text: &str) -> Vec<String> {
    let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let agents = json.as_array().into_iter().flatten();
    let shown = agents.filter(|a| a["hidden"] != true && a["mode"] != "subagent");
    shown.filter_map(|a| a["id"].as_str()).map(String::from).collect()
}

/// The `.md` files in `folder`.
fn agent_files(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    files.filter(|f| f.extension().is_some_and(|e| e == "md"))
}

/// The `name:` at the start of an agent file.
fn head_name(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut head = text.strip_prefix("---")?.lines().skip(1).take_while(|l| *l != "---");
    let name = head.find_map(|l| l.strip_prefix("name:"))?.trim().trim_matches(['"', '\'']).to_string();
    (!name.is_empty()).then_some(name)
}

/// The name of an agent file without `.md` or `.agent.md`.
fn file_name(file: &Path) -> Option<String> {
    let name = file.file_stem()?.to_str()?;
    Some(name.strip_suffix(".agent").unwrap_or(name).to_string())
}

fn claude_profiles(folder: &Path) -> Vec<String> {
    agent_files(folder).filter_map(|f| head_name(&f)).collect()
}

/// Copilot CLI uses the name of the file, not the `name:` in it.
fn copilot_profiles(folder: &Path) -> Vec<String> {
    agent_files(folder).filter_map(|f| file_name(&f)).collect()
}

/// Junie changes the name to lowercase, with `-` for each space.
fn junie_profiles(folder: &Path) -> Vec<String> {
    let names = agent_files(folder).filter_map(|f| head_name(&f).or_else(|| file_name(&f)));
    names.map(|n| n.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AgentDefaults;

    #[test]
    fn the_efforts_of_one_model() {
        let codex =
            r#"{"models": [{"slug": "a", "supported_reasoning_levels": [{"effort": "high"}, {"effort": "low"}]}]}"#;
        assert_eq!(codex_efforts(codex, "a").unwrap(), ["low", "high"]);
        assert_eq!(codex_efforts(codex, "b"), None);
        let junie = r#"{"models": [{"id": "a", "efforts": ["low", "max"]}, {"id": "b", "efforts": []}]}"#;
        assert_eq!(junie_efforts(junie, "a").unwrap(), ["low", "max"]);
        assert!(junie_efforts(junie, "b").unwrap().is_empty());
        let opencode = "p/a\n{\n  \"variants\": {\"high\": {}, \"low\": {}}\n}\np/b\n{\n  \"variants\": {}\n}\n";
        assert_eq!(opencode_efforts(opencode, "p/a").unwrap(), ["low", "high"]);
        assert!(opencode_efforts(opencode, "p/b").unwrap().is_empty());
        assert_eq!(opencode_efforts(opencode, "p/c"), None);
        let agy = "g-1-low\tG (Low)\ng-1-high\tG (High)\nx\tX\n";
        assert_eq!(agy_models(agy), ["g-1", "x"]);
        assert_eq!(agy_efforts(agy, "g-1").unwrap(), ["low", "high"]);
        assert!(agy_efforts(agy, "g-1-low").unwrap().is_empty() && agy_efforts(agy, "x").unwrap().is_empty());
        assert_eq!(agy_efforts(agy, "y"), None);
        let pi = "provider model context max-out thinking images\np a 1 1 yes no\np b 1 1 no no\n";
        assert_eq!((pi_efforts(pi, "p/a"), pi_efforts(pi, "p/b")), (None, Some(vec![])));
        assert_eq!(grok_default("x\n\nDefault model: grok-4.7\n"), Some("grok-4.7"));
        assert_eq!((grok_efforts("grok-4.7"), grok_efforts("grok-5")), (Some(vec![]), None));
        let command = commandcode_efforts("Unknown effort \"kartaro\". Supported: off, high.\n");
        assert_eq!(command.unwrap(), ["off", "high"]);
        assert!(commandcode_efforts("Kimi K2.5 has no adjustable reasoning effort.").unwrap().is_empty());
        assert_eq!(commandcode_efforts("Error: unknown model \"x\"."), None);
        assert_eq!(efforts("claude", "opus").names, ["low", "medium", "high", "xhigh", "max"]);
        assert!(!efforts("copilot", "gpt-5").exact && efforts("cursor-agent", "").exact);
    }

    #[test]
    fn the_lists_of_the_clis() {
        assert_eq!(first_words("opencode/big-pickle\nanthropic/x\n\n"), ["opencode/big-pickle", "anthropic/x"]);
        assert_eq!(first_words("gemini-4-low\tGemini 4 (Low)\n"), ["gemini-4-low"]);
        let pi = "provider       model     context  max-out\nclaude-bridge  fable-5   1M       128K\n";
        assert_eq!(pi_models(pi), ["claude-bridge/fable-5"]);
        assert!(pi_models("No models\n").is_empty());
        let cursor = "Available models\n\nauto - Auto (current, default)\ngpt-5 - GPT-5\nx\n\nTip: use --model <id>\n";
        assert_eq!(cursor_models(cursor), ["auto", "gpt-5", "x"]);
        assert!(cursor_models("No models available for this account.\n").is_empty());
        let grok =
            "You are logged in.\n\nDefault model: a\n\nAvailable models:\n  * a (default)\n  - b\n    c\n\nTip\n";
        assert_eq!(grok_models(grok), ["a", "b", "c"]);
        assert!(grok_models("Not logged in\n").is_empty());
        let commandcode = "\nAvailable models  ·  2 models\n\nOpen Source\n\nz-ai/glm-5  a  b\n\nOpenAI\n\ngpt-5.5   new\n\n\
                           Pass the full id, or the short name:\ncmd --model x\n\ntypesafe/jev  typed questions\n";
        assert_eq!(commandcode_models(commandcode), ["z-ai/glm-5", "gpt-5.5"]);
        let codex = r#"{"models": [{"slug": "a", "visibility": "list"}, {"slug": "b", "visibility": "hide"}]}"#;
        assert_eq!(codex_models(codex), ["a"]);
        assert!(codex_models("x").is_empty());
        assert_eq!(junie_models(r#"{"models": [{"id": "gpt-6", "efforts": ["low"]}, {"id": "b"}]}"#), ["gpt-6", "b"]);
        assert!(junie_models("x").is_empty());
        let copilot = "  `mode`: x\n    - \"no\"\n\n  `model`: AI model; see /model.\n    - \"gpt-6\"\n    - \"b\"\n\n  \
                       `mouse`: y\n    - \"no\"\n";
        assert_eq!(copilot_models(copilot), ["gpt-6", "b"]);
        assert!(copilot_models("x").is_empty());
        let agents = "build (primary)\n  [\n  {\n    \"a\": \"b (all)\"\n  }\n]\nexplore (subagent)\n\
                      title (primary)\nscout (all)\n";
        assert_eq!(opencode_profiles(agents), ["build", "scout"]);
        let agents = r#"[{"id": "review", "mode": "all", "hidden": false}, {"id": "explore", "mode": "subagent"},
            {"id": "title", "mode": "primary", "hidden": true}]"#;
        assert_eq!(opencode_2_profiles(agents), ["review"]);
        assert_eq!((major("opencode v2.6.6\n"), major("1.19.5\n"), major("x")), (2, 1, 0));
    }

    #[test]
    fn each_cli_has_its_command() {
        assert_eq!(model_command("codex").unwrap().0, ["debug", "models"]);
        assert_eq!(model_command("pi").unwrap().0, ["--list-models"]);
        assert!(model_command("agy").is_some() && model_command("gemini").is_none());
        assert_eq!((opencode_agents(1).0, opencode_agents(2).0), (&["agent", "list"][..], &["debug", "agents"][..]));
        let [echo, no] = ["echo", "false"].map(|n| platform::posix_program(n).display().to_string());
        assert_eq!(ask(&echo, &["a", "b"], Path::new("/")).unwrap(), "a b\n");
        assert_eq!(ask(&no, &["x"], Path::new("/")).unwrap_err().to_string(), format!("{no} x gave no list"));
    }

    #[test]
    fn a_known_list_must_have_the_profile() {
        let names = ["build".to_string(), "review".to_string()];
        assert!(known_profile("review", &names).is_ok() && known_profile("x", &[]).is_ok());
        assert!(known_profile("explore", &names).unwrap_err().ends_with("it has build, review"));
    }

    #[test]
    fn a_custom_agent_has_the_list_of_the_user() {
        let mut config = Config::default();
        assert!(models(&config, "aider").unwrap().is_empty());
        let defaults = AgentDefaults { models: vec!["a".into()], ..Default::default() };
        config.agent_defaults.insert("aider".into(), defaults);
        assert_eq!(models(&config, "aider").unwrap(), ["a"]);
        assert!(models(&config, "claude").unwrap().iter().any(|m| m == "opus"));
        assert!(profiles("aider", Path::new("/")).unwrap().is_empty());
        assert!(ask("no-such-cli", &[], Path::new("/")).is_err());
        assert!(check_profile(&AgentChoice::of("opencode"), Path::new("/")).is_ok());
    }

    #[test]
    fn claude_code_has_its_profiles_in_files() {
        let dir = std::env::temp_dir().join(format!("kartaro-profiles-{}", std::process::id()));
        let agents = dir.join(".claude/agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(agents.join("a.md"), "---\nname: kartaro-review\nmodel: opus\n---\nname: no\n").unwrap();
        std::fs::write(agents.join("b.md"), "no head").unwrap();
        std::fs::write(agents.join("c.txt"), "---\nname: text\n---\n").unwrap();
        assert_eq!(claude_profiles(&agents), ["kartaro-review"]);
        assert!(profiles("claude", &dir).unwrap().iter().any(|p| p == "kartaro-review"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copilot_and_junie_have_their_profiles_in_files() {
        let dir = std::env::temp_dir().join(format!("kartaro-agent-files-{}", std::process::id()));
        for folder in [".github/agents", ".junie/agents"] {
            let agents = dir.join(folder);
            std::fs::create_dir_all(&agents).unwrap();
            std::fs::write(agents.join("rev.agent.md"), "---\nname: Code Review\n---\n").unwrap();
            std::fs::write(agents.join("Plain.md"), "no head").unwrap();
        }
        let has = |bin: &str, names: [&str; 2]| {
            let found = profiles(bin, &dir).unwrap();
            names.iter().all(|n| found.iter().any(|f| f == n))
        };
        assert!(has("copilot", ["rev", "Plain"]));
        assert!(has("junie", ["code-review", "plain"]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
