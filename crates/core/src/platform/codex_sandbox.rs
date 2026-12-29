//! A `Policy` as a permission profile of Codex. macOS refuses a sandbox in another one, so there Codex uses
//! its own sandbox with the rules of Kartaro (A-45). This file only makes the settings, so its tests also run
//! on Linux.
//! Doc: docs/architecture/sandbox.md

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::sandbox::Policy;

/// The files that SQLite makes later. A rule for a path that does not exist is not an error.
const DATABASE: [&str; 4] = ["kartaro.db", "kartaro.db-wal", "kartaro.db-shm", "kartaro.db-journal"];

/// The start of the name of the folder of an MCP server (M-41).
const SERVER_FOLDER: &str = "kartaro-mcp-";

/// The settings of Codex for `policy`. `exe` is the `kartaro` binary. All the paths must be real paths.
pub(super) fn settings(policy: &Policy, exe: &Path) -> Result<Map<String, Value>, String> {
    let mut rules: BTreeMap<PathBuf, &str> = BTreeMap::new();
    // The more specific path wins in Codex, so a path in a hidden folder must have no rule.
    let hidden = |path: &Path| policy.hidden.iter().any(|h| path.starts_with(h));
    let shown = |paths: &[PathBuf]| paths.iter().filter(|p| !hidden(p)).cloned().collect::<Vec<_>>();
    if let Some(data) = &policy.private {
        // Git reads the metadata of the folders above the worktree. A profile of Codex has no rule for only
        // the metadata, so the data folder stays visible and all the other content of it is closed.
        rules.insert(data.clone(), "read");
        rules.extend(DATABASE.map(|name| (data.join(name), "deny")));
        let open: Vec<&PathBuf> = policy.writable.iter().chain(&policy.read_only).collect();
        close(data, &open, &mut rules)?;
    }
    rules.extend(shown(&policy.writable).into_iter().map(|p| (p, "write")));
    rules.extend(shown(&policy.read_only).into_iter().map(|p| (p, "read")));
    rules.extend(policy.hidden.iter().map(|p| (p.clone(), "deny")));
    if let Some(folder) = policy.socket.as_ref().and_then(|socket| socket.parent()) {
        rules.extend(other_servers(folder).into_iter().map(|p| (p, "deny")));
        rules.insert(folder.to_path_buf(), "read");
    }
    let mut files = Map::new();
    for (name, access) in [(":root", "read"), (":slash_tmp", "write"), (":tmpdir", "write")] {
        files.insert(name.into(), access.into());
    }
    for (path, access) in rules {
        let path = path.to_str().ok_or_else(|| format!("the path {} is not UTF-8", path.display()))?;
        files.insert(path.into(), access.into());
    }
    // The proxy of Codex gives the network and closes the Unix sockets, for example the one of Docker.
    let network = json!({"enabled": true, "mode": "full", "allow_local_binding": true, "domains": {"*": "allow"}});
    let server = json!({
        "command": exe,
        "args": ["mcp"],
        // Codex removes the other variables of an MCP server.
        "env_vars": ["KARTARO_MCP_SOCKET", "KARTARO_HOME"],
        "default_tools_approval_mode": "approve",
    });
    let all = json!({
        "default_permissions": crate::sandbox::CODEX_PROFILE,
        // Codex does not ask to run a command outside its sandbox.
        "approval_policy": "never",
        "features": {"network_proxy": true},
        "permissions": {crate::sandbox::CODEX_PROFILE: {"filesystem": files, "network": network}},
        "mcp_servers": {"kartaro": server},
    });
    match all {
        Value::Object(all) => Ok(all),
        _ => Err("the settings of Codex are not an object".into()),
    }
}

/// Patterns for the folders of the MCP servers of the other sandboxes, also of the ones that start later. `/tmp`
/// is writable, and a pattern wins over the path of the own folder. So each pattern has the start of the own
/// name and then another character. The name ends with a random hexadecimal number.
fn other_servers(own: &Path) -> Vec<PathBuf> {
    let name = own.file_name().unwrap_or_default().to_string_lossy();
    let Some(id) = name.strip_prefix(SERVER_FOLDER) else { return Vec::new() };
    let other = |(at, c): (usize, char)| own.with_file_name(format!("{SERVER_FOLDER}{}[!{c}]*/**", &id[..at]));
    id.char_indices().map(other).collect()
}

/// The MCP servers for the ACP adapter, as the JSON of `CODEX_CONFIG`. The adapter gives them to the session, and
/// they replace the ones of the arguments. The server of the conversation comes through ACP, so here it has
/// only its approval.
pub(super) fn adapter_servers(settings: &Map<String, Value>) -> String {
    let mut servers = settings["mcp_servers"].clone();
    servers[crate::acp::form::SERVER] = json!({"default_tools_approval_mode": "approve"});
    json!({"mcp_servers": servers}).to_string()
}

/// Denies all that is in `folder`, except the paths of `open` and the folders above them.
fn close(folder: &Path, open: &[&PathBuf], rules: &mut BTreeMap<PathBuf, &str>) -> Result<(), String> {
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", folder.display());
    for entry in fs::read_dir(folder).map_err(cannot)? {
        let path = entry.map_err(cannot)?.path();
        if open.iter().any(|p| **p == path) {
            continue;
        }
        if open.iter().any(|p| p.starts_with(&path)) {
            close(&path, open, rules)?;
        } else {
            rules.insert(path, "deny");
        }
    }
    Ok(())
}

/// The settings as arguments of the Codex CLI.
pub(super) fn arguments(settings: &Map<String, Value>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut add = |key: String, value: &Value| {
        let value = toml::Value::try_from(value).map_err(|e| e.to_string())?;
        args.extend(["-c".to_string(), format!("{key}={value}")]);
        Ok::<(), String>(())
    };
    for (key, value) in settings {
        match value {
            // One argument for each entry: a full table can replace the one of the user.
            Value::Object(table) => {
                for (name, value) in table {
                    add(format!("{key}.{name}"), value)?;
                }
            }
            value => add(key.clone(), value)?,
        }
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_has_the_rules_of_the_policy() {
        let root = std::env::temp_dir().join(format!("kartaro-codex-{}", std::process::id()));
        for folder in ["data/runs", "data/worktrees/a", "data/worktrees/b", "data/backups"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let data = root.join("data");
        let policy = Policy {
            writable: vec![data.join("worktrees/a"), "/repo/.git".into(), "/home/.ssh/in".into()],
            read_only: vec!["/repo/.git/hooks".into()],
            hidden: vec!["/home/.ssh".into()],
            private: Some(data.clone()),
            socket: Some("/private/tmp/kartaro-mcp-ab/mcp.sock".into()),
            ..Policy::default()
        };
        let settings = settings(&policy, Path::new("/bin/kartaro")).unwrap();
        fs::remove_dir_all(&root).unwrap();
        let files = &settings["permissions"]["kartaro"]["filesystem"];
        let access = |path: &Path| files[path.to_str().unwrap()].as_str();
        for (path, expected) in [
            ("runs", Some("deny")),
            ("backups", Some("deny")),
            ("kartaro.db-wal", Some("deny")),
            ("worktrees/b", Some("deny")),
            ("worktrees/a", Some("write")),
            ("worktrees", None),
            ("", Some("read")),
        ] {
            let path = if path.is_empty() { data.clone() } else { data.join(path) };
            assert_eq!(access(&path), expected, "{}", path.display());
        }
        for (path, expected) in [
            (":root", Some("read")),
            ("/repo/.git", Some("write")),
            ("/repo/.git/hooks", Some("read")),
            ("/home/.ssh", Some("deny")),
            ("/home/.ssh/in", None),
            ("/private/tmp/kartaro-mcp-ab", Some("read")),
            ("/private/tmp/kartaro-mcp-[!a]*/**", Some("deny")),
            ("/private/tmp/kartaro-mcp-a[!b]*/**", Some("deny")),
        ] {
            assert_eq!(access(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn the_arguments_are_toml() {
        let settings = settings(&Policy::default(), Path::new("/a \"b\"")).unwrap();
        let servers: Value = serde_json::from_str(&adapter_servers(&settings)).unwrap();
        assert_eq!(servers["mcp_servers"]["kartaro"], settings["mcp_servers"]["kartaro"]);
        assert_eq!(servers["mcp_servers"]["kartaro-chat"], json!({"default_tools_approval_mode": "approve"}));
        let args = arguments(&settings).unwrap();
        assert!(args.contains(&r#"approval_policy="never""#.to_string()), "{args:?}");
        assert!(args.contains(&"features.network_proxy=true".to_string()), "{args:?}");
        for text in args.iter().filter(|a| *a != "-c") {
            let (key, value) = text.split_once('=').unwrap();
            assert!(!value.contains('\n'), "{text}");
            let table: toml::Table = toml::from_str(&format!("v = {value}")).unwrap();
            if key == "mcp_servers.kartaro" {
                assert_eq!(table["v"]["command"].as_str(), Some("/a \"b\""));
            }
        }
    }
}
