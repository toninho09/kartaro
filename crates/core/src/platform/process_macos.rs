//! macOS: what the system knows of the processes. It calls the system and not `ps`: `ps` is a setuid program,
//! and macOS does not start such a program in a sandbox (A-d20261229).

use std::io;
use std::mem::size_of;

/// The size limit of the arguments and the variables of a process (`ARG_MAX`).
const ARGUMENTS: usize = 1024 * 1024;

/// `true` while the process `pid` exists and is not a zombie.
pub fn process_running(pid: u32) -> bool {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the system writes `size` bytes at most, which is the size of `info`.
    let read = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    // There is no information about a zombie. The process of another user gives EPERM, but it exists.
    read > 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// `true` while the process tree `pgid` has a process that is not a zombie.
pub fn tree_alive(pgid: u32) -> bool {
    let Some(pids) = pids() else { return true };
    // SAFETY: `getpgid` uses no memory of this process.
    pids.into_iter().any(|pid| unsafe { libc::getpgid(pid as i32) } == pgid as i32 && process_running(pid))
}

/// The command line of the process `pid`. It is empty when there is no such process, or when it is the
/// process of another user. An error tells that the system gives no answer, so the caller decides what that
/// means.
pub fn command_of(pid: u32) -> io::Result<String> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    let mut data = vec![0u8; ARGUMENTS];
    let mut size = data.len();
    // SAFETY: `name` has 3 items, and the system writes `size` bytes at most, which is the size of `data`.
    let result =
        unsafe { libc::sysctl(name.as_mut_ptr(), 3, data.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    if result == 0 {
        return Ok(command_line(&data[..size]));
    }
    let error = io::Error::last_os_error();
    if process_running(pid) && owned(pid) { Err(error) } else { Ok(String::new()) }
}

/// The command lines of all the processes of the user. `None` when the system gives no list.
pub fn all_commands() -> Option<String> {
    let commands: Vec<String> = pids()?.into_iter().filter_map(|pid| command_of(pid).ok()).collect();
    Some(commands.join("\n"))
}

/// `true` when this user can send a signal to the process.
fn owned(pid: u32) -> bool {
    // SAFETY: signal 0 only does the check, and `kill` uses no memory of this process.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// All the processes. `None` when the system gives no list.
fn pids() -> Option<Vec<u32>> {
    // SAFETY: with no buffer, the system only gives the number of processes, with some more.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // More space, for the processes that start between the two calls.
    let mut pids = vec![0u32; usize::try_from(count).ok().filter(|&n| n > 0)? + 256];
    let size = (pids.len() * size_of::<u32>()) as i32;
    // SAFETY: the system writes `size` bytes at most, which is the size of `pids`.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(count).ok().filter(|&n| n > 0)?);
    Some(pids)
}

/// The arguments in the data of `KERN_PROCARGS2`: the number of arguments, the path of the program, zeros,
/// the arguments, and then the variables. Each text ends with a zero.
fn command_line(data: &[u8]) -> String {
    let Some((count, rest)) = data.split_first_chunk() else { return String::new() };
    let count = usize::try_from(i32::from_ne_bytes(*count)).unwrap_or(0);
    let path = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
    let zeros = rest[path..].iter().take_while(|&&b| b == 0).count();
    let arguments = rest[path + zeros..].split(|&b| b == 0).take(count);
    arguments.map(String::from_utf8_lossy).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_has_no_variables() {
        let data = [&2i32.to_ne_bytes()[..], b"/bin/a\0\0\0a\0b c\0HOME=/x\0"].concat();
        assert_eq!(command_line(&data), "a b c");
        assert_eq!(command_line(&[]), "");
    }

    #[test]
    fn a_process_of_another_user_runs_and_has_no_command() {
        // `launchd`.
        assert!(process_running(1));
        assert_eq!(command_of(1).unwrap(), "");
    }

    /// `ps` cannot start in a sandbox. The state of a process must be known there too.
    #[test]
    fn a_sandbox_sees_the_end_of_a_process() {
        const CHILD: &str = "KARTARO_TEST_IN_SANDBOX";
        if std::env::var_os(CHILD).is_some() {
            let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
            assert!(process_running(child.id()) && command_of(child.id()).unwrap().contains("sleep"));
            child.kill().unwrap();
            child.wait().unwrap();
            assert!(!process_running(child.id()));
            return;
        }
        let mut sandbox = std::process::Command::new("/usr/bin/sandbox-exec");
        sandbox.args(["-p", "(version 1)(allow default)"]).arg(std::env::current_exe().unwrap());
        let name = "platform::process_macos::tests::a_sandbox_sees_the_end_of_a_process";
        let out = sandbox.args(["--exact", name]).env(CHILD, "1").output().unwrap();
        // macOS refuses a sandbox in another one: then this test is already in a sandbox.
        let refused = String::from_utf8_lossy(&out.stderr).contains("sandbox_apply");
        assert!(refused || String::from_utf8_lossy(&out.stdout).contains("1 passed"), "{out:?}");
    }
}
