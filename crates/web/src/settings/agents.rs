//! The page "Agents" of the settings (G-86, G-89, G-104, P-44): the connection of the CLIs, their defaults, and
//! when Kartaro stops them. The commands only show.

use axum::Extension;
use axum::extract::{Form, State};
use axum::response::Response;
use kartaro_app::clis::{AgentCli, CONNECT_NOTE};
use kartaro_app::guide as texts;
use kartaro_core::config::{AgentDefaults, AgentOption, Config, RunMode};
use kartaro_core::{Error, acp, session};
use maud::{Html, html};
use serde::Deserialize;

use super::{Setting, Who, block, choices, group, is_on, pick, row, switch};
use crate::actions::{Reply, write};
use crate::address;
use crate::agents::with_agents;
use crate::guide::{cli_row, default_agents};
use crate::shell::Page;
use crate::{App, Shared};

/// The seconds before Kartaro kills a cancelled agent.
const GRACE: [u64; 4] = [5, 10, 30, 60];
/// The minutes with no output before the warning. 0 = no warning.
const QUIET: [(u32, &str); 5] = [(5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "1 hour"), (0, "Never")];
/// The days that the changes from the check of a merge stay. 0 = always.
const STASH: [(u32, &str); 4] = [(1, "1 day"), (7, "7 days"), (30, "30 days"), (0, "Never")];

pub(super) const ONLY_APP_NOTE: &str = "The browser only shows these settings, because they decide which commands \
    run on the computer. Change them in the Kartaro app.";

pub(super) fn content(page: &Page, app: &App) -> Html {
    let config = with_agents(page.config);
    let clis = (app.computer.clis)();
    html! {
        (group("server", "Connect", &html! {
            p.muted.small { (CONNECT_NOTE) }
            ul.clis { @for cli in &clis { (cli_row(cli)) } }
        }))
        (group("bot", "Defaults", &defaults(&config, &clis)))
        (group("eye", "Shown agents", &html! {
            p.muted.small { "The menus and the lists show these agents. A CLI that is not connected starts hidden." }
            @for (bin, name) in config.all_agents() {
                (row(&name, "", &switch(&name, "show-agent", &bin, config.shows_agent(&bin))))
            }
        }))
        (group("clock", "Stop and clean up", &html! {
            (row("Force stop after", "A cancelled headless agent has this time to end. Then Kartaro kills it.",
                &choices("Force stop after", "stop-grace", GRACE.map(|n| (n.to_string(), format!("{n} s"), config.stop_grace_s == n)))))
            (row("Warn when quiet for", "A headless agent of the workflow with no output and no change on its card. It does not stop.",
                &choices("Warn when quiet for", "quiet-minutes", QUIET.map(|(n, label)| (n.to_string(), label.to_string(), config.quiet_minutes == n)))))
            (row("Delete stashed changes after", "Changes in a worktree during the check of a merge go to git stash. Your own entries stay.",
                &choices("Delete stashed changes after", "stash-days", STASH.map(|(n, label)| (n.to_string(), label.to_string(), config.merge_stash_days == n)))))
        }))
        (group("shield", "Commands", &commands(&config)))
    }
}

fn defaults(config: &Config, clis: &[AgentCli]) -> Html {
    let custom = config.custom_agent.trim();
    html! {
        @let shown = config.visible_agents();
        (block("Default agent", texts::DEFAULT_AGENT, &html! {
            @if shown.is_empty() { p { "No agent shows. Connect a CLI above, or show one below." } }
            @else { (default_agents(config, &shown)) }
        }))
        p.muted.small {
            "The options of each CLI. The plans, the workflows and \"Run agent\" use them. A profile is an agent that \
             you made in the CLI, for example with \"opencode agent create\"."
        }
        @for (bin, name) in config.visible_agents() {
            (options(config, &bin, &name, clis))
        }
        @if !custom.is_empty() {
            form.setting id="set-custom-models" data-post="/do/setting" {
                div.about {
                    label for="custom-models" { strong { "Models of " (custom) } }
                    p.muted.small { "Optional. The names for the list, with commas. Kartaro cannot ask this CLI." }
                }
                div.control {
                    input type="hidden" name="field" value="custom-models";
                    input #custom-models type="text" name="text" autocomplete="off" spellcheck="false" data-draft="setting-custom-models"
                        value=(config.agent_defaults.get(custom).map(|d| d.models.join(", ")).unwrap_or_default());
                    button.button { "Save" }
                }
            }
        }
    }
}

/// The profile, the model and the effort of a CLI, and if it opens as a conversation.
fn options(config: &Config, bin: &str, name: &str, clis: &[AgentCli]) -> Html {
    let saved = config.agent_defaults.get(bin).cloned().unwrap_or_default();
    let takes = |option| config.takes(bin, option, None);
    let any = [AgentOption::Profile, AgentOption::Model, AgentOption::Effort].into_iter().any(takes);
    let field = |what: &str, label: &str, value: &str, hint: &str| {
        let list = format!("{what}-names-{bin}");
        html! {
            input type="text" name=(what) value=(value) placeholder=(hint) aria-label={ (label) " of " (name) } list=(list)
                autocomplete="off" spellcheck="false" data-draft={ "setting-" (what) "-" (bin) };
            datalist id=(list) data-fill=(address::with("/layer/agent-list", &[("name", what), ("project", ""), ("agent", bin)])) {}
        }
    };
    // Only a program that is missing on this computer needs the note. The browser does not install programs.
    let installed = clis.iter().any(|cli| cli.target.bin == bin && cli.path.is_some());
    let adapter = config.missing_adapters.iter().any(|b| b == bin) && installed;
    let install = acp::install_hint(bin).filter(|_| adapter && config.wants_acp(bin));
    html! {
        form.setting.agent-options id={ "set-options-" (bin) } data-post="/do/agent-options" {
            input type="hidden" name="agent" value=(bin);
            strong.name { (name) }
            @if takes(AgentOption::Profile) { (field("profile", "Profile", &saved.profile, "No profile")) }
            @if takes(AgentOption::Model) { (field("model", "Model", &saved.model, "Default model")) }
            @if takes(AgentOption::Effort) {
                select name="effort" aria-label={ "Effort of " (name) } {
                    option value="" { "Default effort" }
                    @for effort in session::efforts(bin) {
                        option value=(effort) selected[*effort == saved.effort] { (effort) }
                    }
                }
            }
            @if any { button.button { "Save" } }
            @else { span.muted.small { "Its command has no {agent}, {model} or {effort}." } }
            @if config.can_talk(bin) {
                span.line.acp { span.small { "Use ACP" } (switch(&format!("Use ACP for {name}"), "acp", bin, config.wants_acp(bin))) }
            }
        }
        @if let Some(hint) = install {
            div.setting.wide.warning-note {
                p.small { "ACP needs one more program. The agent opens in a terminal until you install it on the computer:" }
                div.line {
                    code.name { (hint) }
                    button.button type="button" data-run="copy-command" data-value=(hint) { "Copy command" }
                }
            }
        }
    }
}

fn commands(config: &Config) -> Html {
    let skips = |bin: &str| config.skip_permissions.iter().any(|b| b == bin);
    let modes = [(RunMode::Kartaro, "Terminal"), (RunMode::Headless, "Headless"), (RunMode::Acp, "Conversation")];
    html! {
        p.muted.small { (ONLY_APP_NOTE) }
        @for (bin, name) in config.visible_agents() {
            details.setting.wide id={ "commands-" (bin) } {
                summary { strong { (name) } @if skips(&bin) { span.pill.c-danger { "Skips the permissions" } } }
                dl.commands {
                    @for (mode, label) in modes {
                        @let command = config.command_for(&bin, mode);
                        @if !command.is_empty() { dt.muted.small { (label) } dd { code { (command) } } }
                    }
                }
            }
        }
        (row("Custom agent", "The program of an agent that Kartaro does not know.",
            &html! { @if config.custom_agent.trim().is_empty() { span.muted { "None" } } @else { code { (config.custom_agent) } } }))
    }
}

/// Changes a setting of this page. `false`: the field is of another page.
pub(super) fn apply(config: &mut Config, s: &Setting) -> Result<bool, Error> {
    let text = s.text.trim();
    let known = |config: &Config| match config.all_agents().iter().any(|(bin, _)| *bin == s.item) {
        true => Ok(()),
        false => Err(Error::Invalid(format!("unknown agent '{}'", s.item))),
    };
    match s.field.as_str() {
        "stop-grace" => config.stop_grace_s = pick(&GRACE, text, |n| n.to_string())?,
        "quiet-minutes" => config.quiet_minutes = pick(&QUIET, text, |(n, _)| n.to_string())?.0,
        "stash-days" => config.merge_stash_days = pick(&STASH, text, |(n, _)| n.to_string())?.0,
        "show-agent" => {
            known(config)?;
            config.show_agent(&s.item, is_on(text)?);
        }
        "acp" => {
            known(config)?;
            let on = is_on(text)?;
            change_defaults(config, &s.item, |d| d.acp = on);
        }
        "custom-models" => {
            let bin = config.custom_agent.trim().to_string();
            if bin.is_empty() {
                return Err(Error::Invalid("there is no custom agent".into()));
            }
            let models = kartaro_app::text::split_list(text);
            change_defaults(config, &bin, |d| d.models = models);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The file has only the CLIs whose options are not the default ones.
fn change_defaults(config: &mut Config, bin: &str, f: impl FnOnce(&mut AgentDefaults)) {
    let d = config.agent_defaults.entry(bin.to_string()).or_default();
    f(d);
    if *d == AgentDefaults::default() {
        config.agent_defaults.remove(bin);
    }
}

#[derive(Deserialize)]
pub(super) struct Options {
    agent: String,
    #[serde(default)]
    profile: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    effort: String,
}

pub(super) async fn save_options(State(app): Shared, Extension(who): Who, Form(form): Form<Options>) -> Response {
    write(app, who, move |h| {
        h.change_config(|config| {
            if !config.all_agents().iter().any(|(bin, _)| *bin == form.agent) {
                return Err(Error::Invalid(format!("unknown agent '{}'", form.agent)));
            }
            let text = |text: &str| text.trim().to_string();
            change_defaults(config, &form.agent, |d| {
                (d.profile, d.model, d.effort) = (text(&form.profile), text(&form.model), text(&form.effort));
            });
            Ok(())
        })?;
        Ok(Reply::toast("Saved the options".into()))
    })
    .await
}
