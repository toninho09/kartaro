//! The policy of the sandbox of an agent: what it can write, only read, or not read. All the other files
//! are read only. `platform` turns the policy into the sandbox of the system.
//!
//! The check and setup commands of a project use the same policy (A-41).
//!
//! It is a barrier against a hostile agent, with the limits in `docs/architecture.md`, "Ways out of the sandbox".
//! Doc: docs/architecture/sandbox.md

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::platform::{env_path, real_path, service_sockets, session_bus};
use crate::worktree::git_dir;

/// The secrets in the home folder that an agent cannot read.
pub const SECRETS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".config/glab-cli",
    ".kube",
    ".docker/config.json",
    ".netrc",
    ".git-credentials",
];

/// The caches of the toolchains in the home folder.
const CACHES: &[&str] =
    &[".cargo", ".rustup", ".npm", ".cache", ".bun", ".gradle", ".m2", "go/pkg", ".local/share/pnpm"];

/// The variables that move a cache.
const CACHE_VARIABLES: &[&str] = &["CARGO_HOME", "RUSTUP_HOME", "XDG_CACHE_HOME"];

/// The CLIs that keep their login in the keyring.
pub const KEYRING: &[&str] = &["agy", "copilot", "junie"];

/// The files in the home folder that a CLI or a toolchain runs, or reads to run a command, also in a later
/// run with no sandbox. They stay read only also in a writable folder. A variable can move the first part:
/// the second field. `~/.claude.json` is not here, because Claude Code writes it.
const PERSISTENT: &[(&str, Option<&str>, &str)] = &[
    (".claude", Some("CLAUDE_CONFIG_DIR"), "settings.json"),
    (".claude", Some("CLAUDE_CONFIG_DIR"), "settings.local.json"),
    (".claude", Some("CLAUDE_CONFIG_DIR"), "hooks"),
    (".codex", Some("CODEX_HOME"), "config.toml"),
    (".codex", Some("CODEX_HOME"), "hooks.json"),
    (".pi/agent", Some("PI_CODING_AGENT_DIR"), "settings.json"),
    (".pi/agent", Some("PI_CODING_AGENT_DIR"), "extensions"),
    (".pi/agent", Some("PI_CODING_AGENT_DIR"), "bin"),
    (".config", Some("XDG_CONFIG_HOME"), "opencode/opencode.json"),
    (".config", Some("XDG_CONFIG_HOME"), "opencode/opencode.jsonc"),
    (".config", Some("XDG_CONFIG_HOME"), "opencode/plugin"),
    (".config", Some("XDG_CONFIG_HOME"), "opencode/plugins"),
    (".gemini", None, "settings.json"),
    (".gemini", None, "antigravity-cli/settings.json"),
    (".gemini", None, "antigravity-cli/bin"),
    (".gemini", None, "config/mcp_config.json"),
    (".gemini", None, "config/plugins"),
    (".copilot", Some("COPILOT_HOME"), "settings.json"),
    (".copilot", Some("COPILOT_HOME"), "mcp-config.json"),
    (".copilot", Some("COPILOT_HOME"), "hooks"),
    (".copilot", Some("COPILOT_HOME"), "installed-plugins"),
    (".commandcode", None, "mcp.json"),
    (".commandcode", None, "mods"),
    (".junie", Some("JUNIE_HOME"), "settings.json"),
    (".junie", Some("JUNIE_HOME"), "mcp"),
    (".junie", Some("JUNIE_HOME"), "versions"),
    (".grok", Some("GROK_HOME"), "config.toml"),
    (".grok", Some("GROK_HOME"), "hooks"),
    (".grok", Some("GROK_HOME"), "bin"),
    (".grok", Some("GROK_HOME"), "downloads"),
    (".cargo", Some("CARGO_HOME"), "bin"),
    (".cargo", Some("CARGO_HOME"), "config.toml"),
    (".cargo", Some("CARGO_HOME"), "config"),
    ("", None, ".npmrc"),
];

/// The variables that give access to a service or to an account outside the sandbox. The keys that a CLI
/// uses for its own API stay.
const UNSET: &[&str] =
    &["DBUS_SESSION_BUS_ADDRESS", "SSH_AUTH_SOCK", "DISPLAY", "WAYLAND_DISPLAY", "GH_TOKEN", "GITLAB_TOKEN"];

/// All the paths are absolute, with no symbolic link, and exist.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    pub writable: Vec<PathBuf>,
    /// These stay read only also in a writable folder.
    pub read_only: Vec<PathBuf>,
    /// The agent cannot read or run these.
    pub hidden: Vec<PathBuf>,
    /// The paths in a hidden folder that the agent can use.
    #[serde(default)]
    pub shown: Vec<PathBuf>,
    /// The working folder.
    pub dir: PathBuf,
    /// The ACP conversation of the agent. The MCP server outside the sandbox gets it from here (M-41).
    #[serde(default)]
    pub talk: Option<i64>,
    /// The project of the agent. The MCP server outside the sandbox is limited to it (M-42). Empty: the
    /// project of the folder.
    #[serde(default)]
    pub project: String,
    /// The data folder of Kartaro. The agent sees in it only the paths of `writable` and `read_only`.
    #[serde(default)]
    pub private: Option<PathBuf>,
    /// The variables that the command does not get.
    #[serde(default)]
    pub unset: Vec<String>,
    /// The socket of this server, from `kartaro sandbox-exec`. It is not in the file.
    #[serde(skip)]
    pub socket: Option<PathBuf>,
    /// The log of the run, from `kartaro sandbox-exec`. The agent sees its metadata only. It is not in the file.
    #[serde(skip)]
    pub log: Option<PathBuf>,
    /// The CLI uses its own sandbox with these rules, not the one of the system (A-45).
    #[serde(default)]
    pub own: bool,
}

/// The name of the permission profile that Kartaro gives to Codex (A-45).
pub(crate) const CODEX_PROFILE: &str = "kartaro";

/// The file that says in the sandbox of Linux that the data folder is hidden.
pub const HIDDEN_MARK: &str = ".kartaro-sandbox";

/// A file next to the MCP socket that only a process outside the sandbox can see (macOS, A-47).
pub const OUTSIDE_MARK: &str = "outside";

/// `true` when `home` is the data folder that the sandbox of this process hides. Linux shows an empty
/// folder with a mark. macOS refuses the read.
pub fn hidden_data(home: &Path) -> bool {
    let refused = |e: std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied;
    home.join(HIDDEN_MARK).symlink_metadata().is_ok() || fs::File::open(home.join("kartaro.db")).is_err_and(refused)
}

impl Policy {
    /// Hides the data folder `data`. The git data of the other worktrees in it becomes read only: their
    /// folders are not there, so `git worktree prune` would remove it.
    pub fn hide_data(&mut self, data: &Path) -> Result<(), Error> {
        let data = real_path(data).map_err(|e| cannot(data, e))?;
        let other = |git: &&PathBuf| {
            git.parent().is_some_and(|p| p.ends_with("worktrees"))
                && fs::read_to_string(git.join("gitdir")).is_ok_and(|link| {
                    Path::new(link.trim()).starts_with(&data) && !Path::new(link.trim()).starts_with(&self.dir)
                })
        };
        let others: Vec<PathBuf> = self.writable.iter().filter(other).cloned().collect();
        self.read_only.extend(others);
        self.read_only.sort();
        self.private = Some(data);
        Ok(())
    }

    /// Reads the JSON file that `sandbox-exec` gets.
    pub fn read(file: &Path) -> Result<Self, Error> {
        let invalid = |e: String| Error::Invalid(format!("cannot read the sandbox policy {}: {e}", file.display()));
        let text = fs::read_to_string(file).map_err(|e| invalid(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))
    }
}

/// The policy of an agent of the CLI `agent` that works in `run_dir`. `writable` and `hidden` are added
/// to the defaults. `hidden` carries the files of the programs that the project blocks (A-44). `allowed`
/// removes default secrets, each one as `~/` and an entry of `SECRETS`. In a git repository, it makes the
/// protected files of git that do not exist (A-35).
pub fn policy(
    run_dir: &Path,
    agent: &str,
    writable: &[PathBuf],
    hidden: &[PathBuf],
    allowed: &[String],
) -> Result<Policy, Error> {
    policy_with(env_path, run_dir, agent, writable, hidden, allowed)
}

/// `policy` with the environment `var`.
pub fn policy_with(
    var: impl Fn(&str) -> Option<PathBuf>,
    run_dir: &Path,
    agent: &str,
    writable: &[PathBuf],
    hidden: &[PathBuf],
    allowed: &[String],
) -> Result<Policy, Error> {
    let home = var("HOME").ok_or_else(|| Error::Invalid("the sandbox needs HOME".into()))?;
    let dir = real_path(run_dir).map_err(|e| cannot(run_dir, e))?;
    let mut policy = Policy { dir: dir.clone(), ..Policy::default() };

    policy.writable.push(dir.clone());
    // `pi-acp` cannot make its folder: the home folder is read only in the sandbox.
    if agent == "pi" {
        let folder = home.join(".pi/pi-acp");
        fs::create_dir_all(&folder).map_err(|e| cannot(&folder, e))?;
    }
    let state = state_folders(&var, &home, agent);
    let caches = CACHES.iter().map(|c| home.join(c)).chain(CACHE_VARIABLES.iter().filter_map(|v| var(v)));
    // A path that does not exist is not an error.
    policy
        .writable
        .extend(state.into_iter().chain(caches).chain(writable.iter().cloned()).filter_map(|p| real_path(&p).ok()));
    let secrets = SECRETS.iter().filter(|s| !allowed.contains(&format!("~/{s}"))).map(|s| home.join(s));
    let secrets = secrets.chain(hidden.iter().cloned());
    let secrets = secrets.chain(service_sockets(&var, &home));
    policy.hidden.extend(secrets.filter_map(|p| real_path(&p).ok()));
    let persistent = PERSISTENT
        .iter()
        .map(|(folder, variable, file)| variable.and_then(&var).unwrap_or_else(|| home.join(folder)).join(file));
    policy.read_only.extend(persistent.filter_map(|p| real_path(&p).ok()));
    // These CLIs read their login from the keyring, through the session D-Bus (A-42).
    let keyring = KEYRING.contains(&agent);
    if keyring {
        policy.shown.extend(session_bus(&var, &home).iter().filter_map(|p| real_path(p).ok()));
        policy.shown.sort();
        policy.shown.dedup();
    }
    // Copilot can also log in to its own API with `GH_TOKEN`.
    let kept =
        |name: &str| (keyring && name == "DBUS_SESSION_BUS_ADDRESS") || (agent == "copilot" && name == "GH_TOKEN");
    let unset = UNSET.iter().filter(|name| !kept(name));
    policy.unset = unset.map(|name| name.to_string()).collect();

    protect_git(&dir, &mut policy)?;

    // A folder comes before the folders in it, so its mount does not cover theirs.
    for list in [&mut policy.writable, &mut policy.read_only, &mut policy.hidden] {
        list.sort();
        list.dedup();
    }
    // A hidden folder hides what is in it. `bwrap` cannot mount in a hidden folder.
    policy.hidden.dedup_by(|path, folder| path.starts_with(folder));
    Ok(policy)
}

/// Where the CLI keeps its login, settings and conversations. See `session::Stores` and `connect`.
fn state_folders(var: &impl Fn(&str) -> Option<PathBuf>, home: &Path, agent: &str) -> Vec<PathBuf> {
    let dir = |name: &str, default: &str| var(name).unwrap_or_else(|| home.join(default));
    match agent {
        "claude" => {
            let mut list = vec![dir("CLAUDE_CONFIG_DIR", ".claude"), home.join(".local/state/claude")];
            if var("CLAUDE_CONFIG_DIR").is_none() {
                list.push(home.join(".claude.json"));
            }
            list
        }
        "codex" => vec![dir("CODEX_HOME", ".codex")],
        // The ACP adapter of Pi keeps its own list of conversations.
        "pi" => vec![dir("PI_CODING_AGENT_DIR", ".pi/agent"), home.join(".pi/pi-acp")],
        "opencode" => vec![
            dir("XDG_DATA_HOME", ".local/share").join("opencode"),
            dir("XDG_CONFIG_HOME", ".config").join("opencode"),
            home.join(".local/state/opencode"),
        ],
        "agy" => vec![home.join(".gemini")],
        "gemini" => vec![var("GEMINI_CLI_HOME").unwrap_or_else(|| home.to_path_buf()).join(".gemini")],
        "cursor-agent" => vec![
            home.join(".cursor"),
            dir("XDG_CONFIG_HOME", ".config").join("cursor"),
            dir("CURSOR_CONFIG_DIR", ".cursor"),
        ],
        "commandcode" => vec![home.join(".commandcode")],
        "copilot" => vec![dir("COPILOT_HOME", ".copilot")],
        "junie" => vec![dir("JUNIE_HOME", ".junie")],
        "grok" => vec![dir("GROK_HOME", ".grok")],
        _ => Vec::new(),
    }
}

/// Git outside the sandbox runs the hooks and reads the configuration of the repository. The agent writes
/// in the common git folder, but not in these files.
fn protect_git(dir: &Path, policy: &mut Policy) -> Result<(), Error> {
    let link = dir.join(".git");
    let Some(common) = git_dir(dir) else {
        return match link.exists() {
            true => Err(Error::Invalid(format!("the sandbox cannot read the git repository in {}", dir.display()))),
            false => Ok(()),
        };
    };
    // The `.git` file of a worktree or a submodule says where git is.
    if link.is_file() {
        policy.read_only.push(link);
    }
    protect_repository(&common, policy)
}

/// A git folder: the common one or the one of a submodule.
fn protect_repository(git: &Path, policy: &mut Policy) -> Result<(), Error> {
    policy.writable.push(git.to_path_buf());
    let hooks = git.join("hooks");
    // The agent must not make the folder later.
    if !hooks.exists() {
        fs::create_dir(&hooks).map_err(|e| cannot(&hooks, e))?;
    }
    protect(&hooks, "", policy)?;
    protect(&git.join("config"), "", policy)?;
    protect(&git.join("config.worktree"), "", policy)?;
    // `.` is the folder itself. With no file, the agent can make one that sends git to another folder.
    protect(&git.join("commondir"), ".\n", policy)?;
    for worktree in folders(&git.join("worktrees"))? {
        // A folder with a mount in it can move. A mount point cannot.
        policy.writable.extend([git.join("worktrees"), worktree.clone()]);
        protect(&worktree.join("commondir"), ".\n", policy)?;
        protect(&worktree.join("config.worktree"), "", policy)?;
        protect_modules(&worktree.join("modules"), policy)?;
    }
    protect_modules(&git.join("modules"), policy)
}

/// The name of a submodule can have `/`, and a submodule can have submodules.
fn protect_modules(modules: &Path, policy: &mut Policy) -> Result<(), Error> {
    let list = folders(modules)?;
    if !list.is_empty() {
        policy.writable.push(modules.to_path_buf());
    }
    for folder in list {
        if folder.join("HEAD").exists() {
            protect_repository(&folder, policy)?;
        } else {
            policy.writable.push(folder.clone());
            protect_modules(&folder, policy)?;
        }
    }
    Ok(())
}

/// Makes `path` read only. A file that does not exist gets `content`. A symbolic link is an error: the
/// agent can replace the link.
fn protect(path: &Path, content: &str, policy: &mut Policy) -> Result<(), Error> {
    match fs::symlink_metadata(path) {
        Ok(data) if data.is_symlink() => {
            return Err(Error::Invalid(format!("the sandbox cannot protect the symbolic link {}", path.display())));
        }
        Ok(_) => {}
        Err(_) => fs::write(path, content).map_err(|e| cannot(path, e))?,
    }
    policy.read_only.push(path.to_path_buf());
    Ok(())
}

/// The folders in `dir`. No folder `dir` gives none.
fn folders(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(cannot(dir, e)),
    };
    let mut list = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| cannot(dir, e))?;
        if entry.file_type().map_err(|e| cannot(dir, e))?.is_dir() {
            list.push(entry.path());
        }
    }
    Ok(list)
}

fn cannot(path: &Path, e: std::io::Error) -> Error {
    Error::Invalid(format!("the sandbox cannot use {}: {e}", path.display()))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;
    use std::process::Command;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-sandbox-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch folder");
        dir.canonicalize().expect("scratch folder")
    }

    fn build(home: &Path, dir: &Path, agent: &str) -> Result<Policy, Error> {
        policy_with(|name| (name == "HOME").then(|| home.to_path_buf()), dir, agent, &[], &[], &[])
    }

    #[test]
    fn defaults_hide_the_secrets_and_skip_what_does_not_exist() {
        let root = scratch("defaults");
        let (home, run) = (root.join("home"), root.join("run"));
        for folder in ["home/.cargo", "home/.codex/auth", "home/keys/deep", "run", "extra"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        // A secret that is a link: the sandbox hides its target.
        symlink(home.join("keys"), home.join(".ssh")).unwrap();
        let policy = policy_with(
            |name| (name == "HOME").then(|| home.clone()),
            &run,
            "codex",
            &[root.join("extra"), root.join("no")],
            // A folder and what is in it: only the folder stays.
            &[root.join("extra"), home.join("keys/deep"), home.join(".codex"), home.join(".codex/auth")],
            &[],
        )
        .unwrap();
        assert_eq!(policy.writable, [root.join("extra"), home.join(".cargo"), home.join(".codex"), run.clone()]);
        // The sockets of the system depend on the computer.
        let own = |hidden: &[PathBuf]| hidden.iter().filter(|p| p.starts_with(&root)).cloned().collect::<Vec<_>>();
        assert_eq!(own(&policy.hidden), [root.join("extra"), home.join(".codex"), home.join("keys")]);
        assert!(policy.read_only.is_empty() && policy.dir == run);
        let var = |name: &str| (name == "HOME").then(|| home.clone());
        let allowed = policy_with(var, &run, "other", &[], &[], &["~/.ssh".into()]).unwrap();
        assert!(own(&allowed.hidden).is_empty());
        let file = root.join("policy.json");
        fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
        assert_eq!(Policy::read(&file).unwrap(), policy);
        assert!(Policy::read(&root.join("no")).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn each_cli_has_its_state_folder() {
        let root = scratch("state");
        let agents = [
            ("claude", ".claude"),
            ("codex", ".codex"),
            ("pi", ".pi/agent"),
            ("opencode", ".config/opencode"),
            ("agy", ".gemini"),
            ("gemini", ".gemini"),
            ("cursor-agent", ".cursor"),
            ("commandcode", ".commandcode"),
            ("copilot", ".copilot"),
            ("junie", ".junie"),
            ("grok", ".grok"),
        ];
        for (agent, folder) in agents {
            fs::create_dir_all(root.join(folder)).unwrap();
            assert!(build(&root, &root, agent).unwrap().writable.contains(&root.join(folder)), "{agent}");
        }
        assert_eq!(build(&root, &root, "other").unwrap().writable, [root.as_path()]);
        assert!(build(&root, &root.join("no"), "other").is_err());
        assert!(policy_with(|_| None, &root, "other", &[], &[], &[]).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pi_gets_the_folder_of_its_adapter_also_before_the_first_run() {
        let root = scratch("pi");
        assert!(build(&root, &root, "pi").unwrap().writable.contains(&root.join(".pi/pi-acp")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn protects_git_and_refuses_what_it_cannot_protect() {
        let root = scratch("git");
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let init = Command::new("git").current_dir(&repo).args(["init", "-q", "--template="]).status().unwrap();
        assert!(init.success());
        // A submodule with `/` in its name, and a worktree.
        let module = repo.join(".git/modules/libs/sub");
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join("HEAD"), "").unwrap();
        fs::create_dir_all(repo.join(".git/worktrees/card")).unwrap();
        fs::create_dir_all(module.join("worktrees/other")).unwrap();
        let policy = build(&root, &repo, "other").unwrap();
        let git = repo.join(".git");
        for path in
            ["hooks", "config", "config.worktree", "commondir", "modules/libs/sub/config", "worktrees/card/commondir"]
        {
            assert!(policy.read_only.contains(&git.join(path)), "{path}");
        }
        for path in ["modules/libs/sub/worktrees/other/commondir", "modules/libs/sub/worktrees/other/config.worktree"] {
            assert!(policy.read_only.contains(&git.join(path)), "{path}");
        }
        for path in ["", "modules", "modules/libs", "modules/libs/sub", "worktrees", "worktrees/card"] {
            assert!(policy.writable.contains(&git.join(path)), "{path}");
        }
        fs::remove_dir(git.join("hooks")).unwrap();
        symlink(&root, git.join("hooks")).unwrap();
        assert!(build(&root, &repo, "other").unwrap_err().to_string().contains("symbolic link"));
        // A `.git` that git cannot read.
        let broken = root.join("broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join(".git"), "gitdir: /no/such/folder").unwrap();
        assert!(build(&root, &broken, "other").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
