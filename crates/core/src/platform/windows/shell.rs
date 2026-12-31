//! The shell that the user selects: Git Bash or PowerShell 7.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::super::posix_script;
use super::program_in;
use crate::config::WindowsShell;
use crate::connect::{find_on_path, output_with_limit};
use crate::run::{RunRequest, ToolProfile, command_line, pid_file};

/// `true` when the user selected PowerShell.
#[cfg(not(test))]
static POWERSHELL: AtomicBool = AtomicBool::new(false);
// The tests run at the same time, so each thread has its own value.
#[cfg(test)]
thread_local!(static POWERSHELL: AtomicBool = const { AtomicBool::new(false) });

/// Selects the shell of the agents and of the checks for this process.
pub fn use_shell(shell: WindowsShell) {
    let value = shell == WindowsShell::Powershell;
    #[cfg(not(test))]
    POWERSHELL.store(value, Ordering::Relaxed);
    #[cfg(test)]
    POWERSHELL.with(|p| p.store(value, Ordering::Relaxed));
}

fn powershell() -> bool {
    #[cfg(not(test))]
    return POWERSHELL.load(Ordering::Relaxed);
    #[cfg(test)]
    POWERSHELL.with(|p| p.load(Ordering::Relaxed))
}

/// `sh.exe` of Git for Windows. It is not `bash.exe` of `System32`, which starts WSL.
fn git_bash() -> Option<&'static Path> {
    static SH: OnceLock<Option<PathBuf>> = OnceLock::new();
    SH.get_or_init(|| {
        let git = find_on_path("git", login_shell_path());
        // `git.exe` is in `cmd`, `bin` or `mingw64\bin` of the folder of Git.
        let near = git.iter().flat_map(|git| git.ancestors().skip(2).take(2)).map(Path::to_path_buf);
        let usual = ["ProgramFiles", "LocalAppData"].into_iter().filter_map(super::env_path);
        let usual = usual.flat_map(|dir| [dir.join("Git"), dir.join("Programs").join("Git")]);
        near.chain(usual).find_map(|dir| program_in(&dir.join("bin"), "sh"))
    })
    .as_deref()
}

/// The path of a small POSIX program of Git for the tests, for example `true`. `sh` is Git Bash, which has
/// the other programs on its PATH.
#[doc(hidden)]
pub fn posix_program(name: &str) -> PathBuf {
    let sh = git_bash().map(Path::to_path_buf).unwrap_or_default();
    if name == "sh" { sh } else { sh.with_file_name(format!("..\\usr\\bin\\{name}.exe")) }
}

/// PowerShell 7.3 or later. The older versions change the quotes in the arguments of a program.
fn pwsh() -> Option<&'static Path> {
    static PWSH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PWSH.get_or_init(|| {
        let path = find_on_path("pwsh", login_shell_path())?;
        let mut command = Command::new(&path);
        command.arg("--version");
        let out = output_with_limit(command, Duration::from_secs(20))?;
        new_enough(&String::from_utf8_lossy(&out.stdout)).then_some(path)
    })
    .as_deref()
}

/// `text` is for example `PowerShell 7.4.6`.
fn new_enough(text: &str) -> bool {
    let mut numbers = text.trim().trim_start_matches("PowerShell ").split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0)) >= (7, 3)
}

/// `Ok` when the shell that the user selected exists. Kartaro does not use the other one by itself, because
/// the commands of the user can be for one shell only.
pub(crate) fn shell_ready() -> Result<(), String> {
    match powershell() {
        true if pwsh().is_none() => {
            Err("PowerShell 7.3 or later was not found; install it, or select Git Bash in Settings".into())
        }
        false if git_bash().is_none() => {
            Err("Git Bash was not found; install Git for Windows, or select PowerShell in Settings".into())
        }
        _ => Ok(()),
    }
}

fn shell_program(powershell: bool) -> PathBuf {
    match powershell {
        true => pwsh().map_or_else(|| "pwsh.exe".into(), Path::to_path_buf),
        false => git_bash().map_or_else(|| "sh.exe".into(), Path::to_path_buf),
    }
}

/// The command that runs `text` with the shell.
pub fn shell_command(text: &str) -> Command {
    let mut command = Command::new(shell_program(powershell()));
    if powershell() {
        // Without the last line, each failure gives the exit code 1.
        let text = format!("{text}\nif (!$?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}");
        command.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &text]);
    } else {
        command.args(["-c", text]);
    }
    command
}

/// Quotes a shell word when it has characters that are not plain.
pub(crate) fn quote(word: &str) -> String {
    if powershell() { quote_powershell(word) } else { posix_script::quote(word) }
}

/// Quotes a word of a command when it has characters that are not plain.
fn quote_powershell(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./\\=:+".contains(c)) {
        return word.to_string();
    }
    powershell_string(word)
}

/// A string for an expression, for example the right side of `=`, where a word without quotes is a command.
/// PowerShell reads the typographic quotes as `'` too.
fn powershell_string(word: &str) -> String {
    let mut text = String::from("'");
    for c in word.chars() {
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            text.push(c);
        }
        text.push(c);
    }
    text + "'"
}

/// The script with the name `stem` in the folder `runs`. A script that exists keeps its shell, so an agent
/// that works stays in the lists when the user selects the other shell.
pub(crate) fn script_path(runs: &Path, stem: &str) -> PathBuf {
    let [sh, ps1] = ["sh", "ps1"].map(|extension| runs.join(format!("{stem}.{extension}")));
    match powershell() {
        true if sh.is_file() => sh,
        false if ps1.is_file() => ps1,
        true => ps1,
        false => sh,
    }
}

/// The path to write the script of a new start. It has the selected shell, so the script of the start before
/// goes away when it has the other one.
pub(crate) fn new_script_path(runs: &Path, stem: &str) -> PathBuf {
    let [own, other] = if powershell() { ["ps1", "sh"] } else { ["sh", "ps1"] };
    let _ = std::fs::remove_file(runs.join(format!("{stem}.{other}")));
    runs.join(format!("{stem}.{own}"))
}

/// The program that runs `script`, and its arguments.
pub fn script_program(script: &Path) -> (String, Vec<String>) {
    let is_powershell = script.extension().is_some_and(|e| e == "ps1");
    let mut args: Vec<String> = Vec::new();
    if is_powershell {
        args.extend(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File"].map(String::from));
    }
    args.push(script.to_string_lossy().into_owned());
    (shell_program(is_powershell).to_string_lossy().into_owned(), args)
}

/// The text of the script that runs the agent. Windows has no sandbox: `Service::sandbox_policy` refuses
/// the start.
pub(crate) fn script_text(req: &RunRequest, log: Option<&Path>, _policy: Option<&Path>) -> String {
    if powershell() {
        return powershell_text(req, log);
    }
    // `$$` of Git Bash is not the process ID of Windows.
    let text = posix_script::text(req, log, None, "\"$(cat /proc/$$/winpid)\"", None);
    if !req.prompt.starts_with('/') {
        return text;
    }
    // Git Bash changes an argument such as `/review` to a path. The agent gets this variable too, so the
    // script sets it only for such a prompt.
    text.replacen("#!/bin/sh\n", "#!/bin/sh\nexport MSYS_NO_PATHCONV=1\n", 1)
}

fn powershell_text(req: &RunRequest, log: Option<&Path>) -> String {
    let path = |path: &Path| quote_powershell(&path.to_string_lossy());
    let exe = path(req.exe);
    // An error of a cmdlet, or a program that does not exist, stops the script with the exit code 1.
    let mut text = String::from("$ErrorActionPreference = 'Stop'\n");
    text += "[Console]::OutputEncoding = $OutputEncoding = [Text.UTF8Encoding]::new($false)\n";
    if let Some(home) = std::env::var_os("KARTARO_HOME") {
        text += &format!("$env:KARTARO_HOME = {}\n", powershell_string(&home.to_string_lossy()));
    }
    text += &match req.member {
        Some(id) => format!("$env:KARTARO_MEMBER = '{id}'\n"),
        None => "Remove-Item Env:KARTARO_MEMBER -ErrorAction Ignore\n".into(),
    };
    text += &match req.profile {
        ToolProfile::All => "Remove-Item Env:KARTARO_TOOLS -ErrorAction Ignore\n".into(),
        profile => format!("$env:KARTARO_TOOLS = '{}'\n", profile.as_str()),
    };
    text += &format!("Set-Location -LiteralPath {}\n", path(req.repo));
    let pid_file = req.session.map(|id| path(&pid_file(req.runs, id)));
    if let Some(file) = &pid_file {
        text += &format!("Set-Content -LiteralPath {file} -Value $PID\n");
    }
    let end = req.session.zip(pid_file).map_or_else(String::new, |(id, file)| {
        format!("Remove-Item -LiteralPath {file} -ErrorAction Ignore\n& {exe} session-end {id} *> $null\n")
    });
    if let Some(id) = req.session.filter(|_| req.setup) {
        text += &format!("& {exe} session-setup {id}\nif ($LASTEXITCODE -ne 0) {{\n{end}exit 1\n}}\n");
    }
    let command = command_line(req.template, req.prompt);
    match log {
        None => text += &format!("& {command}\n$code = $LASTEXITCODE\n"),
        Some(log) => {
            text += &format!("$null | & {command} *> {}\n$code = $LASTEXITCODE\n", path(log));
            text += &format!(
                "& {exe} log {} ({} + $code + {})\n",
                quote_powershell(req.reference),
                powershell_string(&format!("run of {} ended (exit ", req.bin)),
                powershell_string(&format!("), log: {}", log.to_string_lossy()))
            );
        }
    }
    text + &end + "exit $code\n"
}

/// The PATH of the process. A program that Windows starts has the full PATH of the user.
pub fn login_shell_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| std::env::var("PATH").unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{RunMode, TerminalApp};

    fn with_each_shell(test: impl Fn(&str)) {
        for (shell, name) in [(WindowsShell::Powershell, "powershell"), (WindowsShell::GitBash, "git-bash")] {
            use_shell(shell);
            shell_ready().unwrap();
            test(name);
        }
    }

    #[test]
    fn versions_of_powershell() {
        assert!(new_enough("PowerShell 7.4.6\r\n") && new_enough("PowerShell 7.3.0") && new_enough("PowerShell 8.0.0"));
        assert!(!new_enough("PowerShell 7.2.24") && !new_enough("PowerShell 5.1") && !new_enough(""));
    }

    #[test]
    fn a_string_of_an_expression_always_has_quotes() {
        assert_eq!(quote_powershell(r"C:\kt"), r"C:\kt");
        assert_eq!(powershell_string(r"C:\kt"), r"'C:\kt'");
        assert_eq!(powershell_string("it's \u{2019}"), "'it''s \u{2019}\u{2019}'");
    }

    #[test]
    fn a_check_gives_its_exit_code() {
        with_each_shell(|name| {
            let run = |text: &str| shell_command(text).output().unwrap().status.code();
            assert_eq!(run("exit 3"), Some(3), "{name}");
            assert_eq!(run("git --version"), Some(0), "{name}");
            assert_ne!(run("git no-such-command"), Some(0), "{name}");
            assert_ne!(run("no-such-program-of-kartaro"), Some(0), "{name}");
        });
    }

    /// A program gets each prompt with no change, and the log has its output.
    #[test]
    fn a_program_gets_the_prompt_as_it_is() {
        with_each_shell(|name| {
            let dir = std::env::temp_dir().join(format!("kartaro shell {name} {}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            for (i, prompt) in [
                "Do api#1. Don't wait.",
                "say \"hi\" and \\\"this\\\" C:\\dir\\",
                "line one\nline two\n\n- `code` $HOME $(whoami) %PATH% & | < > ^ !",
                "ação “aspas” ‘simples’ 日本",
                "/review api#1",
            ]
            .into_iter()
            .enumerate()
            {
                let request = RunRequest {
                    member: None,
                    reference: "api#1",
                    bin: "git",
                    mode: RunMode::Headless,
                    // Git prints the value as it is.
                    template: "git config --file values --add kartaro.prompt {prompt}",
                    prompt,
                    repo: &dir,
                    runs: &dir,
                    exe: Path::new("git"),
                    terminal: TerminalApp::Terminal,
                    session: Some(i as i64),
                    setup: false,
                    sandbox: None,
                    profile: Default::default(),
                };
                let script = script_path(&dir, &format!("s{i}"));
                std::fs::write(&script, script_text(&request, None, None)).unwrap();
                let (program, args) = script_program(&script);
                let out = Command::new(program).args(args).output().unwrap();
                let read = ["config", "--file", "values", "--get", "kartaro.prompt"];
                let value = Command::new("git").args(read).current_dir(&dir).output().unwrap().stdout;
                let value = String::from_utf8(value).unwrap();
                assert_eq!(value.strip_suffix('\n'), Some(prompt), "{name}: {out:?}");
                assert!(!pid_file(&dir, i as i64).exists(), "{name}: the script deletes the file");
                std::fs::remove_file(dir.join("values")).unwrap();
            }
            std::fs::remove_dir_all(&dir).unwrap();
        });
    }

    #[test]
    fn the_script_of_a_run_keeps_its_shell() {
        with_each_shell(|name| {
            let dir = std::env::temp_dir().join(format!("kartaro-ext-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let own = script_path(&dir, "run-1");
            let other = own.with_extension(if name == "powershell" { "sh" } else { "ps1" });
            std::fs::write(&other, "").unwrap();
            assert_eq!(script_path(&dir, "run-1"), other);
            // A new start of the same run uses the selected shell.
            assert_eq!(new_script_path(&dir, "run-1"), own);
            assert_eq!(script_path(&dir, "run-1"), own);
            std::fs::remove_dir_all(&dir).unwrap();
        });
    }
}
