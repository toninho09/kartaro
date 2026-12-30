use super::*;

#[test]
fn the_windows_shell_is_optional() {
    let cfg: Config = toml::from_str("").unwrap();
    assert_eq!(cfg.windows.shell, WindowsShell::GitBash);
    assert!(!toml::to_string(&cfg).unwrap().contains("windows"));
    let cfg: Config = toml::from_str("[windows]\nshell = \"powershell\"\n").unwrap();
    assert_eq!(cfg.windows.shell, WindowsShell::Powershell);
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
    assert_eq!(WindowsShell::ALL.map(WindowsShell::label), ["Git Bash", "PowerShell 7"]);
}

#[test]
fn agent_prompts_with_and_without_section() {
    let cfg: Config = toml::from_str("").unwrap();
    assert!(cfg.agent_prompts.is_empty());
    let cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
    assert!(cfg.agent_prompts.is_empty());
    let cfg: Config = toml::from_str("[agent_prompts]\npi = \"Start {ref}\"\n").unwrap();
    assert_eq!(cfg.agent_prompts.get("pi").map(String::as_str), Some("Start {ref}"));
}

#[test]
fn the_user_changes_a_default_prompt() {
    let mut cfg = Config::default();
    for kind in PromptKind::ALL {
        assert_eq!(cfg.prompt(kind), kind.builtin());
        assert!(kind.required().iter().all(|f| kind.builtin().contains(f)));
    }
    cfg.set_prompt(PromptKind::Task, " Do {ref} ").unwrap();
    assert_eq!(cfg.prompt_for("pi"), "Do {ref}");
    cfg.agent_prompts.insert("pi".into(), "Pi {ref}".into());
    assert_eq!(cfg.prompt_for("pi"), "Pi {ref}");
    let e = cfg.set_prompt(PromptKind::Plan, "Plan {goal}").unwrap_err();
    assert_eq!(e.to_string(), "the prompt needs {plan}");
    let saved: Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(saved, cfg);
    cfg.set_prompt(PromptKind::Task, PromptKind::Task.builtin()).unwrap();
    assert!(cfg.prompts.is_empty());
}

#[test]
fn prompt_uses_the_default_when_empty() {
    let mut cfg = Config::default();
    assert_eq!(cfg.prompt_for("pi"), PromptKind::Task.builtin());
    cfg.agent_prompts.insert("pi".into(), "  ".into());
    assert_eq!(cfg.prompt_for("pi"), PromptKind::Task.builtin());
    cfg.agent_prompts.insert("pi".into(), "Do {ref}".into());
    assert_eq!(cfg.prompt_for("pi"), "Do {ref}");
    assert_eq!(fill_prompt("Do {ref} now", "api#1", ""), "Do api#1 now");
}

#[test]
fn project_instructions_fill_the_field_or_disappear() {
    let field = "{project_instructions}";
    assert_eq!(
        fill_prompt(&format!("Do {{ref}} now\n\n{field}"), "api#1", "Run the tests."),
        "Do api#1 now\n\nInstructions of the project:\nRun the tests."
    );
    assert_eq!(fill_prompt(&format!("Do {{ref}} now\n\n{field}"), "api#1", ""), "Do api#1 now");
    assert_eq!(fill_prompt(&format!("Do {{ref}} now\n\n{field}"), "api#1", "  \n "), "Do api#1 now");
    // The field in the middle: only the blank line before it goes away.
    let middle = format!("A {{ref}}\n\n{field}\n\nB");
    assert_eq!(fill_prompt(&middle, "api#1", "X"), "A api#1\n\nInstructions of the project:\nX\n\nB");
    assert_eq!(fill_prompt(&middle, "api#1", ""), "A api#1\n\nB");
    // The field two times, and no field.
    let twice = format!("X{field}Y{field}Z");
    assert_eq!(fill_prompt(&twice, "api#1", "X"), "XInstructions of the project:\nXYInstructions of the project:\nXZ");
    assert_eq!(fill_prompt(&twice, "api#1", ""), "XYZ");
    assert_eq!(fill_prompt("Do {ref}", "api#1", "X"), "Do api#1");
}

#[test]
fn project_instructions_are_literal() {
    let template = "Do {ref}\n\n{project_instructions}";
    let text = fill_prompt(template, "api#1", "Edit {ref}; goal {goal}.");
    assert_eq!(text, "Do api#1\n\nInstructions of the project:\nEdit {ref}; goal {goal}.");
    // A field in the value of another field stays literal too.
    let template = "Goal {goal}\n\n{project_instructions}";
    let filled = |part: &str| part.replace("{goal}", "Ship {project_instructions}");
    assert_eq!(
        fill_project_instructions(template, "Use {goal} and {project_instructions}.", filled),
        "Goal Ship {project_instructions}\n\nInstructions of the project:\nUse {goal} and {project_instructions}."
    );
    assert_eq!(fill_project_instructions(template, "", filled), "Goal Ship {project_instructions}");
}

#[test]
fn commands_use_the_default_when_empty() {
    let mut cfg = Config::default();
    assert_eq!(cfg.command_for("claude", RunMode::Terminal), "claude {prompt}");
    assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p {prompt}");
    assert_eq!(cfg.command_for("codex", RunMode::Headless), "codex exec {prompt}");
    assert_eq!(cfg.command_for("agy", RunMode::Terminal), "agy -i {prompt}");
    assert_eq!(cfg.command_for("agy", RunMode::Headless), "agy -p {prompt}");
    assert_eq!(cfg.command_for("gemini", RunMode::Terminal), "gemini -i {prompt}");
    assert_eq!(cfg.command_for("gemini", RunMode::Kartaro), "gemini -i {prompt}");
    assert_eq!(cfg.command_for("opencode", RunMode::Terminal), "opencode --prompt {prompt}");
    assert_eq!(cfg.command_for("opencode", RunMode::Headless), "opencode run {prompt}");
    assert_eq!(cfg.command_for("commandcode", RunMode::Kartaro), "commandcode {prompt}");
    assert_eq!(cfg.command_for("commandcode", RunMode::Headless), "commandcode -p {prompt}");
    assert_eq!(cfg.command_for("copilot", RunMode::Kartaro), "copilot -i {prompt}");
    assert_eq!(cfg.command_for("copilot", RunMode::Headless), "copilot --allow-tool=kartaro -p {prompt}");
    assert_eq!(cfg.command_for("copilot", RunMode::Acp), "copilot --acp");
    assert_eq!(cfg.command_for("junie", RunMode::Terminal), "junie --prompt {prompt}");
    assert_eq!(cfg.command_for("junie", RunMode::Headless), "junie --task {prompt}");
    assert_eq!(cfg.command_for("junie", RunMode::Acp), "junie --acp=true");
    assert_eq!(cfg.command_for("pi", RunMode::Terminal), "pi {prompt}");
    assert_eq!(cfg.command_for("pi", RunMode::Headless), "pi -p {prompt}");
    assert_eq!(cfg.command_for("aider", RunMode::Headless), "aider {prompt}");
    cfg.agent_commands.insert(
        "claude".into(),
        AgentCommands { terminal: " ".into(), headless: "claude -p --verbose {prompt}".into(), ..Default::default() },
    );
    assert_eq!(cfg.command_for("claude", RunMode::Terminal), "claude {prompt}");
    assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p --verbose {prompt}");
    let text = toml::to_string(&cfg).unwrap();
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back, cfg);
}

#[test]
fn an_empty_choice_gets_the_defaults() {
    use RunMode::{Headless, Kartaro};
    let choice = |agent: &str, profile: &str, model: &str, effort: &str| AgentChoice {
        agent: agent.into(),
        model: model.into(),
        effort: effort.into(),
        profile: profile.into(),
        member: None,
    };
    let mut cfg = Config::default();
    assert_eq!(cfg.resolve(AgentChoice::default(), Headless), AgentChoice::of("claude"));
    cfg.default_agent = "opencode".into();
    let text = "[agent_defaults.opencode]\nprofile = \"build\"\nmodel = \"m\"\neffort = \"high\"\n";
    cfg.agent_defaults = toml::from_str::<Config>(text).unwrap().agent_defaults;
    for (given, mode, result) in [
        (choice("", "", "", ""), Headless, choice("opencode", "build", "m", "high")),
        // The terminal of OpenCode takes no effort.
        (choice("", "", "", ""), Kartaro, choice("opencode", "build", "m", "")),
        // The default effort is for the default model (P-148).
        (choice("", "", "x", ""), Headless, choice("opencode", "", "x", "")),
        (choice("", "", "m", ""), Headless, choice("opencode", "", "m", "high")),
        (choice("", "review", "", ""), Headless, choice("opencode", "review", "", "")),
        (choice("claude", "", "", "max"), Kartaro, choice("claude", "", "", "max")),
        (choice("aider", "", "", "max"), Kartaro, choice("aider", "", "", "max")),
    ] {
        assert_eq!(cfg.resolve(given, mode), result);
    }
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
    cfg.show_agent("opencode", false);
    assert_eq!(cfg.default_agent(), "claude");
    for (bin, _) in RUN_AGENTS {
        cfg.show_agent(bin, false);
    }
    assert_eq!(cfg.default_agent(), "claude");

    cfg.custom_agent = "aider".into();
    assert_eq!(cfg.default_agent(), "aider");
    assert!(!cfg.takes("aider", AgentOption::Model, None));
    let commands = AgentCommands { headless: "aider -m {model} {prompt}".into(), ..Default::default() };
    cfg.agent_commands.insert("aider".into(), commands);
    assert!(cfg.takes("aider", AgentOption::Model, None));
    assert!(!cfg.takes("aider", AgentOption::Model, Some(Kartaro)));
    cfg.default_agent = "aider".into();
    cfg.agent_defaults.insert("aider".into(), AgentDefaults::default());
    cfg.remove_custom_agent();
    assert!(cfg.default_agent.is_empty() && !cfg.agent_defaults.contains_key("aider"));
}

#[test]
fn remove_custom_agent_removes_its_commands() {
    let commands = AgentCommands { terminal: "x {prompt}".into(), ..Default::default() };
    let mut cfg = Config::default();
    for name in ["aider", "claude"] {
        cfg.agent_commands.insert(name.into(), commands.clone());
    }
    cfg.custom_agent = "aider".into();
    cfg.remove_custom_agent();
    assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len());
    assert!(!cfg.agent_commands.contains_key("aider"));
    cfg.custom_agent = "claude".into();
    cfg.remove_custom_agent();
    assert!(cfg.custom_agent.is_empty() && cfg.agent_commands.contains_key("claude"));
}

#[test]
fn a_hidden_agent_is_not_in_the_lists() {
    let mut cfg = Config { custom_agent: "aider".into(), ..Default::default() };
    cfg.show_agent("codex", false);
    cfg.show_agent("aider", false);
    cfg.show_agent("aider", false);
    assert!(!cfg.run_agents().iter().any(|(bin, _)| bin == "codex" || bin == "aider"));
    assert_eq!(cfg.all_agents().len(), RUN_AGENTS.len() + 1);
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
    // A custom agent that comes back shows again.
    cfg.remove_custom_agent();
    assert_eq!(cfg.hidden_agents, ["codex"]);
    cfg.show_agent("codex", true);
    assert_eq!(cfg.run_agents(), cfg.all_agents());
}

#[test]
fn an_agent_that_is_not_installed_is_not_in_the_menus() {
    let mut cfg = Config::default();
    cfg.find_agents("");
    // The connections of this computer do not count here.
    cfg.unconnected_agents.clear();
    assert_eq!(cfg.missing_agents.len(), RUN_AGENTS.len());
    assert!(cfg.run_agents().is_empty());
    assert_eq!(cfg.default_agent(), "claude", "with no CLI, the first visible one");

    cfg.missing_agents.retain(|bin| bin != "codex" && bin != "pi");
    let bins = |cfg: &Config| cfg.run_agents().into_iter().map(|(bin, _)| bin).collect::<Vec<_>>();
    assert_eq!(bins(&cfg), ["codex", "pi"]);
    assert_eq!(cfg.visible_agents().len(), RUN_AGENTS.len());
    assert_eq!(cfg.default_agent(), "codex");
    assert_eq!(cfg.resolve(AgentChoice::default(), RunMode::Headless), AgentChoice::of("codex"));
    cfg.show_agent("codex", false);
    assert_eq!(cfg.default_agent(), "pi");

    // The choice of the user, a command of the user and the custom agent stay.
    cfg.default_agent = "gemini".into();
    assert_eq!(cfg.default_agent(), "gemini");
    cfg.agent_commands.insert("claude".into(), AgentCommands::default());
    cfg.custom_agent = "aider".into();
    assert_eq!(bins(&cfg), ["claude", "pi", "aider"]);
    assert!(!toml::to_string(&cfg).unwrap().contains("missing_agents"));
}

#[test]
fn the_proposed_headless_command_needs_a_click() {
    let mut cfg = Config::default();
    assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p {prompt}");
    assert_eq!(cfg.proposed_headless("codex"), None);
    cfg.permit_headless("codex");
    assert!(cfg.agent_commands.is_empty());

    cfg.permit_headless("claude");
    let command = cfg.command_for("claude", RunMode::Headless);
    assert!(command.starts_with("claude -p {prompt} --allowedTools") && command.contains("\"Bash(git:*)\""));
    assert_eq!(cfg.command_for("claude", RunMode::Terminal), "claude {prompt}");
    // The options of a run do not become names of tools.
    let choice = AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") };
    let command = session::with_choice(&command, &choice).unwrap();
    assert!(command.find("--model").unwrap() < command.find("--allowedTools").unwrap(), "{command}");

    // A command of the user does not change.
    cfg.agent_commands.get_mut("claude").unwrap().headless = "claude -p {prompt} --x".into();
    assert_eq!(cfg.proposed_headless("claude"), None);
    cfg.permit_headless("claude");
    assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p {prompt} --x");
}

#[test]
fn custom_agent_comes_after_the_known_agents() {
    let mut cfg = Config::default();
    assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len());
    cfg.custom_agent = " claude ".into();
    assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len(), "a known CLI is not added again");
    cfg.custom_agent = "aider".into();
    assert_eq!(cfg.run_agents().last(), Some(&("aider".to_string(), "aider".to_string())));
    let text = toml::to_string(&cfg).unwrap();
    assert!(text.starts_with("custom_agent = \"aider\""));
    assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);
}

#[test]
fn saved_views_have_unique_names() {
    let mut gui = GuiConfig::default();
    gui.save_view(None, " Bugs ", "tag:bug").unwrap();
    assert!(gui.save_view(None, "Bugs", "x").is_err());
    assert!(gui.save_view(None, "  ", "x").is_err());
    gui.save_view(Some("Bugs"), "Bugs", "tag:bug is:open").unwrap();
    gui.save_view(Some("Bugs"), "All bugs", "tag:bug").unwrap();
    assert_eq!(gui.views, vec![SavedView { name: "All bugs".into(), query: "tag:bug".into() }]);
    let cfg: Config = toml::from_str(
        "[gui]
terminal_app = \"ghostty\"\n[[gui.views]]\nname = \"A\"\nquery = \"is:open\"\n",
    )
    .unwrap();
    assert_eq!(cfg.gui.terminal_app, TerminalApp::Ghostty);
    assert_eq!(cfg.gui.views.len(), 1);
}

#[test]
fn celebration_is_off_by_default() {
    let cfg: Config = toml::from_str("").unwrap();
    assert!(!cfg.gui.celebrations);
    let cfg: Config = toml::from_str("[gui]\nsounds = true\n").unwrap();
    assert!(!cfg.gui.celebrations);
    let cfg: Config = toml::from_str("[gui]\ncelebrations = true\n").unwrap();
    assert!(cfg.gui.celebrations);
}

#[test]
fn saved_views_rename_closed() {
    assert_eq!(rename_closed("tag:a -status:done,closed status:closed"), "tag:a -status:done,archived status:archived");
    assert_eq!(rename_closed("closed status:todo"), "closed status:todo");
}

#[test]
fn project_groups_and_pins() {
    let mut gui = GuiConfig::default();
    gui.save_group(None, " Work ").unwrap();
    gui.save_group(None, "Home").unwrap();
    assert!(gui.save_group(None, "Work").unwrap_err().to_string().contains("exists"));
    assert!(gui.save_group(None, " ").is_err());
    gui.set_group("api", Some("Work"));
    gui.set_group("api", Some("Home"));
    assert_eq!(gui.group_of("api"), Some("Home"));
    assert!(gui.groups[0].projects.is_empty());
    gui.save_group(Some("Home"), "Personal").unwrap();
    assert!(gui.save_group(Some("Home"), "Other").unwrap_err().to_string().contains("does not exist"));
    assert_eq!(gui.group_of("api"), Some("Personal"));
    gui.move_group("Personal", -1);
    assert_eq!(gui.groups[0].name, "Personal");
    gui.move_group("Personal", -1);
    assert_eq!(gui.groups[0].name, "Personal");
    gui.toggle_pin("api");
    assert!(gui.is_pinned("api"));
    gui.columns.insert("api".into(), vec![Status::Todo]);
    gui.forget_project("api");
    assert!(!gui.is_pinned("api") && gui.group_of("api").is_none() && gui.columns.is_empty());
    gui.set_group("web", Some("Work"));
    gui.remove_group("Work");
    assert_eq!(gui.group_of("web"), None);
    assert_eq!(gui.groups.len(), 1);
}

#[test]
fn activity_is_seen_for_each_project() {
    let mut gui = GuiConfig { activity_seen_at: Some(10), ..Default::default() };
    gui.see_activity(Some("api"), 20);
    assert_eq!(gui.activity_seen("api"), Some(20));
    assert_eq!(gui.activity_seen("web"), Some(10), "the other projects do not change");
    let read: GuiConfig = toml::from_str(&toml::to_string(&gui).unwrap()).unwrap();
    assert_eq!(read.activity_seen("api"), Some(20));
    gui.see_activity(None, 30);
    assert_eq!(gui.activity_seen("api"), Some(30));
    assert_eq!(gui.activity_seen("web"), Some(30));
    gui.see_activity(Some("api"), 40);
    gui.forget_project("api");
    assert!(gui.activity_seen.is_empty());
}

#[test]
fn notification_and_terminal_settings() {
    // An old file has none of the keys: the defaults apply.
    let cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
    assert!(!cfg.gui.backlog_collapsed);
    assert!(cfg.gui.notifications && cfg.gui.dock_badge && cfg.gui.menubar_counters);
    assert!(cfg.gui.close_finished_terminals);
    assert_eq!(cfg.gui.zoom(), 100);
    assert_eq!(cfg.gui.terminal_font_size(), 13.);
    assert_eq!(cfg.gui.code_font_size(), 13.);
    assert_eq!(GuiConfig::default().code_font_size(), 13.);
    assert_eq!(cfg.gui.terminal_idle().as_secs(), 5);
    assert_eq!(cfg.gui, GuiConfig { theme: ThemeChoice::Dark, notify_statuses: None, ..GuiConfig::default() });
    // A bad hand edit is clamped.
    let mut gui = GuiConfig { zoom: 999, terminal_font_size: 99., terminal_idle_s: 0, ..GuiConfig::default() };
    assert_eq!(gui.zoom(), 200);
    assert_eq!(gui.terminal_font_size(), 20.);
    assert_eq!(gui.terminal_idle().as_secs(), 2);
    gui.terminal_font_size = f32::NAN;
    assert_eq!(gui.terminal_font_size(), 13.);
    // The code font has the same rule.
    let cfg: Config = toml::from_str("[gui]\ncode_font_size = 18.0\n").unwrap();
    assert_eq!(cfg.gui.code_font_size(), 18.);
    let mut gui = GuiConfig { code_font_size: 99., ..GuiConfig::default() };
    assert_eq!(gui.code_font_size(), 20.);
    gui.code_font_size = 1.;
    assert_eq!(gui.code_font_size(), 10.);
    gui.code_font_size = f32::NAN;
    assert_eq!(gui.code_font_size(), 13.);
}

#[test]
fn load_groups_and_pins() {
    let text = "[gui]\npinned = [\"api\"]\n\n[[gui.groups]]\nname = \"Work\"\nprojects = [\"web\"]\ncollapsed = true\n";
    let cfg: Config = toml::from_str(text).unwrap();
    assert_eq!(cfg.gui.pinned, vec!["api".to_string()]);
    assert_eq!(
        cfg.gui.groups,
        vec![ProjectGroup { name: "Work".into(), projects: vec!["web".into()], collapsed: true }]
    );
}

#[test]
fn load_save_and_bad_file() {
    let dir = std::env::temp_dir().join(format!("kartaro-config-{}-{}", std::process::id(), unique()));
    std::fs::create_dir_all(&dir).unwrap();
    // A missing file gives the default config.
    let cfg = load(&dir).unwrap();
    assert_eq!(cfg.gui.theme, ThemeChoice::default());
    // Save, then load.
    let mut cfg = Config::default();
    cfg.gui.theme = ThemeChoice::Dark;
    cfg.agent_prompts.insert("pi".into(), "Do {ref}".into());
    save(&dir, &cfg).unwrap();
    assert_eq!(load(&dir).unwrap().gui.theme, ThemeChoice::Dark);
    assert!(!dir.join(format!("config.toml.{}.tmp", std::process::id())).exists());
    // A bad file gives an error and moves to `config.toml.bad`. The next load gives the default.
    std::fs::write(dir.join(FILE), "[gui]\ntheme = \\").unwrap();
    let err = load(&dir).unwrap_err().to_string();
    assert!(err.contains("config.toml.bad"), "{err}");
    assert!(dir.join("config.toml.bad").exists());
    assert!(!dir.join(FILE).exists());
    assert_eq!(load(&dir).unwrap().gui.theme, ThemeChoice::default());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A different text for each test run.
fn unique() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
}

#[test]
fn a_trusted_agent_runs_without_permission_questions() {
    use RunMode::{Acp, Headless, Kartaro, Terminal};
    let mut cfg = Config::default();
    for (bin, _) in RUN_AGENTS {
        assert_eq!(cfg.command_for(bin, Headless), default_command(bin, Headless));
        assert_eq!(cfg.can_skip_permissions(bin), bin != "pi");
        cfg.set_skip_permissions(bin, true);
    }
    for (bin, terminal, headless) in [
        (
            "claude",
            "claude --dangerously-skip-permissions {prompt}",
            "claude --dangerously-skip-permissions -p {prompt}",
        ),
        (
            "codex",
            "codex --dangerously-bypass-approvals-and-sandbox {prompt}",
            "codex exec --dangerously-bypass-approvals-and-sandbox {prompt}",
        ),
        ("agy", "agy --dangerously-skip-permissions -i {prompt}", "agy --dangerously-skip-permissions -p {prompt}"),
        ("gemini", "gemini --yolo -i {prompt}", "gemini --yolo -p {prompt}"),
        ("opencode", "opencode --auto --prompt {prompt}", "opencode run --auto {prompt}"),
        ("pi", "pi {prompt}", "pi -p {prompt}"),
        ("cursor-agent", "cursor-agent --force {prompt}", "cursor-agent --force -p --trust {prompt}"),
        ("commandcode", "commandcode --yolo {prompt}", "commandcode --yolo -p {prompt}"),
        ("copilot", "copilot --yolo -i {prompt}", "copilot --yolo --allow-tool=kartaro -p {prompt}"),
        ("junie", "junie --brave --prompt {prompt}", "junie --task {prompt}"),
        ("grok", "grok --always-approve {prompt}", "grok --always-approve --allow mcp__kartaro -p {prompt}"),
    ] {
        assert_eq!(cfg.command_for(bin, Terminal), terminal);
        assert_eq!(cfg.command_for(bin, Kartaro), terminal);
        assert_eq!(cfg.command_for(bin, Headless), headless);
        assert_eq!(cfg.skips_permissions(bin, Headless), !["pi", "junie"].contains(&bin));
    }
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);

    assert_eq!(default_command("cursor-agent", Acp), "cursor-agent acp --trust");
    assert_eq!(default_command("grok", Acp), "grok acp");

    // The saved text stays, so the command comes back without the check.
    cfg.permit_headless("claude");
    let saved = cfg.agent_commands["claude"].headless.clone();
    assert!(
        cfg.command_for("claude", Headless).starts_with("claude --dangerously-skip-permissions -p {prompt} --allowed")
    );
    cfg.set_skip_permissions("claude", false);
    assert_eq!(cfg.command_for("claude", Headless), saved);

    // An option of the user with the same result stays alone. A conflict or another program gets no option.
    for text in ["codex exec --yolo {prompt}", "codex -a never exec {prompt}", "env A=1 codex exec {prompt}"] {
        cfg.agent_commands.insert("codex".into(), AgentCommands { headless: text.into(), ..Default::default() });
        assert_eq!(cfg.command_for("codex", Headless), text);
        assert_eq!(cfg.skips_permissions("codex", Headless), text.contains("--yolo"));
    }
    assert!(!cfg.can_skip_permissions("aider"));
    assert!(!toml::to_string(&Config::default()).unwrap().contains("skip_permissions"));
}

#[test]
fn an_old_file_has_no_choice_for_the_guide() {
    let mut cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
    assert_eq!(cfg.gui.guide_open, None);
    assert!(!toml::to_string(&cfg).unwrap().contains("guide_open"));
    cfg.gui.guide_open = Some(false);
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
}

#[test]
fn favorite_models_are_saved_per_agent() {
    let mut cfg = Config::default();
    assert!(cfg.favorite_models("codex").is_empty());
    cfg.set_favorite_model("codex", "gpt-5", true);
    assert_eq!(cfg.favorite_models("codex"), ["gpt-5".to_string()]);
    cfg.set_favorite_model("codex", "gpt-5", true);
    assert_eq!(cfg.favorite_models("codex"), ["gpt-5".to_string()], "no duplicate");
    cfg.set_favorite_model("codex", "o3", true);
    assert_eq!(cfg.favorite_models("codex"), ["gpt-5".to_string(), "o3".to_string()]);
    cfg.set_favorite_model("claude", "opus", true);
    assert_eq!(cfg.favorite_models("codex"), ["gpt-5".to_string(), "o3".to_string()]);
    assert_eq!(cfg.favorite_models("claude"), ["opus".to_string()]);
    cfg.set_favorite_model("codex", "gpt-5", false);
    assert_eq!(cfg.favorite_models("codex"), ["o3".to_string()]);
    assert_eq!(cfg.favorite_models("claude"), ["opus".to_string()]);

    let dir = std::env::temp_dir().join(format!("kartaro-config-{}-{}", std::process::id(), unique()));
    std::fs::create_dir_all(&dir).unwrap();
    save(&dir, &cfg).unwrap();
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert!(text.contains("favorite_models"));
    let loaded = load(&dir).unwrap();
    assert_eq!(loaded, cfg);
    assert_eq!(loaded.favorite_models("codex"), ["o3".to_string()]);

    let mut empty = Config::default();
    empty.set_favorite_model("codex", "gpt-5", true);
    empty.set_favorite_model("codex", "gpt-5", false);
    assert!(empty.agent_defaults.is_empty());
    save(&dir, &empty).unwrap();
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert!(!text.contains("favorite_models"));
    assert!(!text.contains("[agent_defaults.codex]"));
    assert_eq!(load(&dir).unwrap(), empty);

    // A CLI with another default keeps its section.
    let mut kept = Config::default();
    kept.set_favorite_model("codex", "gpt-5", true);
    kept.agent_defaults.get_mut("codex").unwrap().model = "o3".into();
    kept.set_favorite_model("codex", "gpt-5", false);
    assert!(kept.agent_defaults.contains_key("codex"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn acp_is_on_until_the_user_turns_it_off() {
    let mut cfg: Config = toml::from_str("[agent_defaults.claude]\nmodel = \"opus\"\n").unwrap();
    let claude = AgentChoice::of("claude");
    assert_eq!(cfg.run_mode(&claude, None), RunMode::Acp);
    assert_eq!(cfg.run_mode(&AgentChoice::of("codex"), None), RunMode::Acp);
    assert_eq!(cfg.run_mode(&claude, Some(RunMode::Headless)), RunMode::Headless);
    // A conversation cannot use a profile.
    let profile = AgentChoice { profile: "review".into(), ..claude.clone() };
    assert_eq!(cfg.run_mode(&profile, None), RunMode::Kartaro);
    assert!(!toml::to_string(&cfg).unwrap().contains("acp"));
    cfg.agent_defaults.get_mut("claude").unwrap().acp = false;
    assert_eq!(cfg.run_mode(&claude, None), RunMode::Kartaro);
    assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
}

#[test]
fn an_agent_with_no_acp_program_opens_in_a_terminal() {
    let mut cfg = Config::default();
    cfg.find_agents("");
    assert!(cfg.wants_acp("claude"));
    assert_eq!(cfg.run_mode(&AgentChoice::of("claude"), None), RunMode::Kartaro);
    assert_eq!(cfg.schedule_mode(&AgentChoice::of("claude"), None), RunMode::Headless);
}

#[test]
fn only_a_connected_agent_shows_until_the_user_selects() {
    let mut cfg = Config { unconnected_agents: vec!["claude".into(), "pi".into()], ..Default::default() };
    cfg.custom_agent = "aider".into();
    assert!(!cfg.shows_agent("claude") && cfg.shows_agent("codex") && cfg.shows_agent("aider"));
    assert_eq!(cfg.default_agent(), "codex");
    // The choice of the user is stronger than the connection.
    cfg.show_agent("pi", true);
    cfg.show_agent("codex", false);
    assert!(cfg.shows_agent("pi") && !cfg.shows_agent("codex"));
    cfg.default_agent = "claude".into();
    assert_eq!(cfg.default_agent(), "claude");
    let text = toml::to_string(&cfg).unwrap();
    assert!(text.contains("shown_agents") && !text.contains("unconnected_agents"));
}
