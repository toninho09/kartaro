use super::*;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kartaro-connect-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The state of `target` with its config file under `home`.
fn status(target: &ConnectTarget, home: &Path) -> ConnectState {
    super::status(target, &home.join(target.config))
}

fn target(config: &'static str) -> ConnectTarget {
    targets("/usr/local/bin/kartaro").into_iter().find(|t| t.config == config).unwrap()
}

#[test]
fn an_appimage_gives_its_own_file() {
    let exe = Path::new("/tmp/.mount_kartaro/usr/bin/kartaro");
    let file = Some(OsString::from("/home/me/Kartaro.AppImage"));
    assert_eq!(
        appimage(exe, Some("/tmp/.mount_kartaro".into()), file.clone()),
        Some("/home/me/Kartaro.AppImage".into())
    );
    // The variables of another AppImage, for example an editor.
    assert_eq!(appimage(exe, Some("/tmp/.mount_editor".into()), file.clone()), None);
    assert_eq!(appimage(exe, Some("".into()), file), None);
    assert_eq!(appimage(exe, None, None), None);
    assert!(kartaro_exe().unwrap().is_absolute());
}

#[test]
fn commands_for_the_clis() {
    let all = targets("/Applications/Kartaro App/kartaro");
    assert_eq!(all.len(), 11);
    assert_eq!([all[9].bin, all[10].bin], ["cursor-agent", "junie"]);
    assert!(all[9].args.is_empty() && all[10].args.is_empty());
    assert_eq!(all[9].command, all[10].command);
    assert_eq!(all[9].command, r#""kartaro": {"command":"/Applications/Kartaro App/kartaro","args":["mcp"]}"#);
    assert!(all[8].args.is_empty());
    assert_eq!(all[7].command, "grok mcp add --scope user kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[6].command, "copilot mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(
        all[8].command,
        r#""kartaro": {"type":"local","command":["/Applications/Kartaro App/kartaro","mcp"],"enabled":true}"#
    );
    assert_eq!(all[0].bin, "claude");
    assert_eq!(all[0].command, "claude mcp add --scope user kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[1].command, "codex mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[2].command, "agy mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[3].command, "gemini mcp add --scope user kartaro '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[4].command, "pi mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    assert_eq!(all[5].command, "commandcode mcp add --scope user kartaro -- '/Applications/Kartaro App/kartaro' mcp");
}

#[test]
fn detects_the_state_of_each_config_file() {
    let home = dir("states");
    let claude = target(".claude.json");
    let codex = target(".codex/config.toml");
    let gemini = target(".gemini/settings.json");

    // No files: not connected.
    assert_eq!(status(&claude, &home), ConnectState::NotConnected);
    // Claude: JSON `mcpServers`.
    std::fs::write(home.join(".claude.json"), r#"{"numStartups": 3, "mcpServers": {"other": {}}}"#).unwrap();
    assert_eq!(status(&claude, &home), ConnectState::NotConnected);
    std::fs::write(
        home.join(".claude.json"),
        r#"{"numStartups": 3, "mcpServers": {"kartaro": {"command": "kartaro"}}}"#,
    )
    .unwrap();
    assert_eq!(status(&claude, &home), ConnectState::Connected);
    std::fs::write(home.join(".claude.json"), "{bad json").unwrap();
    assert_eq!(status(&claude, &home), ConnectState::Unknown);
    std::fs::write(home.join(".claude.json"), r#"{"mcpServers": []}"#).unwrap();
    assert_eq!(status(&claude, &home), ConnectState::Unknown);

    // Codex: TOML `mcp_servers`.
    let codex_dir = home.join(".codex");
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::write(codex_dir.join("config.toml"), "model = \"gpt-5\"\n").unwrap();
    assert_eq!(status(&codex, &home), ConnectState::NotConnected);
    std::fs::write(codex_dir.join("config.toml"), "[mcp_servers.kartaro]\ncommand = \"/bin/kartaro\"\n").unwrap();
    assert_eq!(status(&codex, &home), ConnectState::Connected);
    std::fs::write(codex_dir.join("config.toml"), "not = [valid").unwrap();
    assert_eq!(status(&codex, &home), ConnectState::Unknown);
    std::fs::write(codex_dir.join("config.toml"), "mcp_servers = \"oops\"\n").unwrap();
    assert_eq!(status(&codex, &home), ConnectState::Unknown);

    // Antigravity CLI: an empty file, then JSON `mcpServers`.
    let agy = target(".gemini/config/mcp_config.json");
    let agy_file = home.join(agy.config);
    std::fs::create_dir_all(agy_file.parent().unwrap()).unwrap();
    std::fs::write(&agy_file, "").unwrap();
    assert_eq!(status(&agy, &home), ConnectState::NotConnected);
    std::fs::write(&agy_file, r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
    assert_eq!(status(&agy, &home), ConnectState::Connected);
    // Gemini: JSON `mcpServers` in settings.json.
    let gemini_dir = home.join(".gemini");
    std::fs::create_dir_all(&gemini_dir).unwrap();
    std::fs::write(gemini_dir.join("settings.json"), r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
    assert_eq!(status(&gemini, &home), ConnectState::Connected);
    std::fs::write(gemini_dir.join("settings.json"), "[mcp_servers]\nkartaro = {}\n").unwrap();
    assert_eq!(status(&gemini, &home), ConnectState::Unknown);

    // Pi: JSON `mcpServers` in mcp.json.
    let pi = target(".pi/agent/mcp.json");
    assert_eq!(status(&pi, &home), ConnectState::NotConnected);
    std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
    std::fs::write(home.join(".pi/agent/mcp.json"), r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
    assert_eq!(status(&pi, &home), ConnectState::Connected);

    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn opencode_registration_keeps_the_other_keys() {
    let home = dir("opencode");
    let opencode = target(".config/opencode/opencode.json");
    let file = home.join(opencode.config);
    assert_eq!(status(&opencode, &home), ConnectState::NotConnected);
    // A missing file is created.
    add_server("opencode", &file, "/bin/kartaro").unwrap();
    assert_eq!(status(&opencode, &home), ConnectState::Connected);
    // The other keys and servers stay, in their order.
    std::fs::write(&file, r#"{"theme": "dark", "mcp": {"other": {"type": "remote"}}}"#).unwrap();
    assert_eq!(status(&opencode, &home), ConnectState::NotConnected);
    add_server("opencode", &file, "/bin/kartaro").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.find("theme").unwrap() < text.find("other").unwrap());
    assert!(text.contains("\"command\": [\n        \"/bin/kartaro\""));
    assert_eq!(status(&opencode, &home), ConnectState::Connected);
    // A file with comments does not change.
    std::fs::write(&file, "{ // comment\n}").unwrap();
    assert!(add_server("opencode", &file, "/bin/kartaro").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ // comment\n}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn cursor_registration_keeps_the_other_servers() {
    let home = dir("cursor");
    let cursor = target(".cursor/mcp.json");
    let file = home.join(cursor.config);
    add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
    assert_eq!(status(&cursor, &home), ConnectState::Connected);
    std::fs::write(&file, r#"{"mcpServers": {"other": {"url": "http://x"}}}"#).unwrap();
    assert_eq!(status(&cursor, &home), ConnectState::NotConnected);
    add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(json["mcpServers"]["other"]["url"], "http://x");
    assert_eq!(json["mcpServers"]["kartaro"], serde_json::json!({ "command": "/bin/kartaro", "args": ["mcp"] }));
    std::fs::write(&file, "").unwrap();
    add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
    assert_eq!(status(&cursor, &home), ConnectState::Connected);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn finds_a_binary_on_a_path() {
    let home = dir("path");
    let bin = home.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&bin, "").unwrap();
    #[cfg(unix)]
    assert_eq!(find_on_path("tool", &home.display().to_string()), None, "a file without the run bit");
    platform::make_executable(&bin).unwrap();
    let path = std::env::join_paths([home.as_path(), Path::new("/nonexistent")]).unwrap().into_string().unwrap();
    assert_eq!(find_on_path("tool", &path), Some(bin));
    assert_eq!(find_on_path("other", &path), None);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn state_labels() {
    assert_eq!(ConnectState::Connected.label(), "Connected");
    assert_eq!(ConnectState::NotConnected.label(), "Not connected");
    assert_eq!(ConnectState::Unknown.label(), "Unknown");
}

#[test]
fn config_file_follows_the_variables() {
    let vars = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| PathBuf::from(v))
    };
    let claude = target(".claude.json");
    let codex = target(".codex/config.toml");
    let gemini = target(".gemini/settings.json");
    let opencode = target(".config/opencode/opencode.json");
    let home = vars(&[("HOME", "/h")]);
    assert_eq!(config_file_with(&claude, home), Some(PathBuf::from("/h/.claude.json")));
    assert_eq!(config_file_with(&gemini, home), Some(PathBuf::from("/h/.gemini/settings.json")));
    let custom = vars(&[("HOME", "/h"), ("CLAUDE_CONFIG_DIR", "/c"), ("CODEX_HOME", "/x"), ("XDG_CONFIG_HOME", "/g")]);
    assert_eq!(config_file_with(&claude, custom), Some(PathBuf::from("/c/.claude.json")));
    assert_eq!(config_file_with(&codex, custom), Some(PathBuf::from("/x/config.toml")));
    assert_eq!(config_file_with(&opencode, custom), Some(PathBuf::from("/g/opencode/opencode.json")));
    assert_eq!(config_file_with(&gemini, custom), Some(PathBuf::from("/h/.gemini/settings.json")));
    let pi = target(".pi/agent/mcp.json");
    assert_eq!(config_file_with(&pi, home), Some(PathBuf::from("/h/.pi/agent/mcp.json")));
    assert_eq!(config_file_with(&pi, vars(&[("PI_CODING_AGENT_DIR", "/p")])), Some(PathBuf::from("/p/mcp.json")));
    let copilot = target(".copilot/mcp-config.json");
    assert_eq!(config_file_with(&copilot, vars(&[("COPILOT_HOME", "/p")])), Some("/p/mcp-config.json".into()));
    let junie = target(".junie/mcp/mcp.json");
    assert_eq!(config_file_with(&junie, home), Some("/h/.junie/mcp/mcp.json".into()));
    assert_eq!(config_file_with(&junie, vars(&[("JUNIE_HOME", "/j")])), Some("/j/mcp/mcp.json".into()));
    assert_eq!(config_file_with(&claude, vars(&[])), None);
}

#[test]
fn a_folder_as_config_file_is_unknown() {
    let home = dir("folder");
    let claude = target(".claude.json");
    std::fs::create_dir_all(home.join(".claude.json")).unwrap();
    assert_eq!(status(&claude, &home), ConnectState::Unknown);
    // A config file that is not a JSON object.
    std::fs::remove_dir_all(home.join(".claude.json")).unwrap();
    std::fs::write(home.join(".claude.json"), "[1]").unwrap();
    assert_eq!(status(&claude, &home), ConnectState::Unknown);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn opencode_config_with_an_unexpected_format() {
    let home = dir("opencode-format");
    let file = home.join("opencode.json");
    std::fs::write(&file, "[]").unwrap();
    assert!(add_server("opencode", &file, "/bin/kartaro").unwrap_err().contains("unexpected format"));
    std::fs::write(&file, r#"{"mcp": []}"#).unwrap();
    assert!(add_server("opencode", &file, "/bin/kartaro").unwrap_err().contains("unexpected format"));
    // A folder in the place of the file cannot be read.
    let folder = home.join("folder.json");
    std::fs::create_dir_all(&folder).unwrap();
    assert!(add_server("opencode", &folder, "/bin/kartaro").is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

#[cfg(unix)]
#[test]
fn add_server_keeps_the_link_and_the_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("kartaro-connect-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (real, link) = (dir.join("real.json"), dir.join("link.json"));
    std::fs::write(&real, r#"{"key": 1}"#).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    add_server("opencode", &link, "/bin/kartaro").unwrap();
    assert!(link.is_symlink());
    let text = std::fs::read_to_string(&real).unwrap();
    assert!(text.contains("\"key\": 1") && text.contains("kartaro"), "{text}");
    assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn add_server_keeps_a_link_to_a_file_that_does_not_exist() {
    let dir = std::env::temp_dir().join(format!("kartaro-connect-dangling-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (real, link) = (dir.join("real.json"), dir.join("link.json"));
    // The target is relative, as most managers of the dot files make it.
    std::os::unix::fs::symlink("real.json", &link).unwrap();
    add_server("opencode", &link, "/bin/kartaro").unwrap();
    assert!(link.is_symlink());
    let text = std::fs::read_to_string(&real).unwrap();
    assert!(text.contains("kartaro"), "{text}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Writes an executable shell script `name` in `dir`. A shell writes it: when this process has the file
/// open, a process that another test starts can keep it open, and Linux then refuses to run it
/// (`Text file busy`).
#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let file = dir.join(name);
    let write = "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"";
    let status = Command::new("/bin/sh").args(["-c", write, "sh"]).arg(&file).arg(body).status();
    assert!(status.unwrap().success());
    file
}

#[cfg(unix)]
#[test]
fn register_runs_the_cli_and_gives_its_error() {
    let home = dir("register");
    let claude = target(".claude.json");
    let ok = script(&home, "ok", "exit 0");
    assert_eq!(register(&claude, &ok, "/bin/kartaro", "/usr/bin:/bin"), Ok(()));
    let failed = script(&home, "failed", "echo 'kartaro exists' >&2\necho 'second line' >&2\nexit 1");
    assert_eq!(register(&claude, &failed, "/bin/kartaro", "/usr/bin:/bin"), Err("kartaro exists".into()));
    let silent = script(&home, "silent", "exit 3");
    let error = register(&claude, &silent, "/bin/kartaro", "/usr/bin:/bin").unwrap_err();
    assert!(error.contains('3'), "{error}");
    assert!(register(&claude, &home.join("missing"), "/bin/kartaro", "").is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

#[cfg(unix)]
#[test]
fn install_adapter_runs_npm_and_uses_the_home_folder_without_permission() {
    let home = dir("adapter");
    let path = format!("{}:/usr/bin:/bin", home.display());
    let log = home.join("log");
    let install = |body: &str, path: &str| {
        script(&home, "npm", &format!("echo \"$@\" >> {}\n{body}", log.display()));
        install_adapter("codex", path)
    };
    let command = "install -g @agentclientprotocol/codex-acp";
    assert_eq!(install("exit 0", &path), Ok(()));
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), command);

    // The first line of npm is only a code.
    let failed = "echo 'npm error code E404' >&2\necho 'npm error Not found' >&2\nexit 1";
    assert_eq!(install(failed, &path), Err("Not found".into()));

    let denied = "case \"$*\" in *--prefix*) exit 0;; esac\necho 'npm error code EACCES' >&2\nexit 1";
    assert!(install(denied, &path).unwrap_err().contains("cannot write"));
    let local = platform::env_path("HOME").unwrap().join(".local");
    assert_eq!(install(denied, &format!("{path}:{}", local.join("bin").display())), Ok(()));
    let last = std::fs::read_to_string(&log).unwrap();
    assert!(last.trim().ends_with(&format!("{command} --prefix {}", local.display())), "{last}");

    assert!(install_adapter("codex", "/no/such/folder").unwrap_err().contains("npm is not installed"));
    assert!(install_adapter("opencode", &path).is_err());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn output_with_limit_stops_a_slow_command() {
    let mut slow = Command::new(platform::posix_program("sleep"));
    slow.arg("5");
    let started = Instant::now();
    assert!(output_with_limit(slow, Duration::from_millis(50)).is_none());
    assert!(started.elapsed() < Duration::from_secs(2));
    let mut fast = Command::new(platform::posix_program("echo"));
    fast.arg("hi");
    assert_eq!(output_with_limit(fast, Duration::from_secs(5)).unwrap().stdout, b"hi\n");
    // More than the buffer of a pipe.
    let mut large = Command::new(platform::posix_program("sh"));
    large.args(["-c", "head -c 300000 /dev/zero"]);
    assert_eq!(output_with_limit(large, Duration::from_secs(5)).unwrap().stdout.len(), 300_000);
}
