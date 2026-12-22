//! Processes. A process tree is a job object with the first process and its children. The ID of the tree
//! is the ID of the first process. A different Kartaro process has no handle of the job, so it follows the
//! parents of the processes.

use std::collections::HashMap;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows_sys::Win32::System::Console::GetConsoleProcessList;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// The jobs of the trees that this process started and that can still work.
static JOBS: Mutex<Option<HashMap<u32, OwnedHandle>>> = Mutex::new(None);

fn jobs() -> MutexGuard<'static, Option<HashMap<u32, OwnedHandle>>> {
    JOBS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts `command` as the first process of a new process tree, with no console window.
pub fn spawn_tree(command: &mut Command) -> io::Result<Child> {
    let job = new_job()?;
    let mut child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
    // SAFETY: the two handles are open.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let error = io::Error::last_os_error();
        // A process that ended already cannot go in a job.
        if child.try_wait()?.is_none() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    }
    let mut jobs = jobs();
    let jobs = jobs.get_or_insert_with(HashMap::new);
    jobs.retain(|_, job| active(job) > 0);
    jobs.insert(child.id(), job);
    Ok(child)
}

fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: null pointers give a job with no name and the default security.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and has no other owner.
    Ok(unsafe { OwnedHandle::from_raw_handle(job) })
}

/// The number of processes of the job that work.
fn active(job: &OwnedHandle) -> u32 {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: `info` has the type and the size that this class of information needs.
    let ok = unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 { 0 } else { info.ActiveProcesses }
}

/// Windows cannot ask a process without a window to end, so this ends the tree at once.
pub fn ask_tree_to_stop(id: u32) {
    kill_tree(id);
}

/// Ends all the processes of the tree at once.
pub fn kill_tree(id: u32) {
    let job = jobs().as_mut().and_then(|jobs| jobs.remove(&id));
    if let Some(job) = job {
        // SAFETY: the handle is open.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        // The end is not immediate. The caller can delete the files of the tree after this.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while active(&job) > 0 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        return;
    }
    // A process can start a child after the list is made, so look again until no process is left.
    let mut found = Tree::new();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while let Ok(system) = processes(ProcessesToUpdate::All) {
        if found.is_empty() {
            found = tree(&system, id);
        } else {
            add_children(&mut found, &system);
        }
        let mut left = false;
        for (pid, start) in &found {
            if let Some(process) = system.process(*pid).filter(|p| p.start_time() == *start) {
                process.kill();
                left = true;
            }
        }
        if !left || std::time::Instant::now() > end {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// `true` while the process tree has a process, and when the system gives no list.
pub fn tree_alive(id: u32) -> bool {
    if let Some(job) = jobs().as_ref().and_then(|jobs| jobs.get(&id)) {
        return active(job) > 0;
    }
    processes(ProcessesToUpdate::All).map_or(true, |system| !tree(&system, id).is_empty())
}

/// The processes of a tree and their start times. A process stays here after its end, so its children stay
/// in the tree.
type Tree = HashMap<Pid, u64>;

/// The process `id` and its children.
fn tree(system: &System, id: u32) -> Tree {
    let root = Pid::from_u32(id);
    let mut found: Tree = system.process(root).map(|p| (root, p.start_time())).into_iter().collect();
    add_children(&mut found, system);
    found
}

/// Adds the children of the processes in `found`. The system can give the ID of an old parent to a new
/// process, so a child must be as old as its parent or newer.
fn add_children(found: &mut Tree, system: &System) {
    loop {
        let before = found.len();
        for (pid, process) in system.processes() {
            let parent = process.parent().and_then(|p| found.get(&p));
            if parent.is_some_and(|start| *start <= process.start_time()) {
                found.entry(*pid).or_insert(process.start_time());
            }
        }
        if found.len() == before {
            return;
        }
    }
}

fn processes(which: ProcessesToUpdate<'_>) -> io::Result<System> {
    let mut system = System::new().map_err(|e| io::Error::other(e.to_string()))?;
    let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(which, true, kind);
    Ok(system)
}

/// `true` while the process `pid` exists, and when the system gives no list.
pub fn process_running(pid: u32) -> bool {
    let pid = Pid::from_u32(pid);
    processes(ProcessesToUpdate::Some(&[pid])).map_or(true, |system| system.process(pid).is_some())
}

fn line(process: &sysinfo::Process) -> String {
    process.cmd().iter().map(|word| word.to_string_lossy()).collect::<Vec<_>>().join(" ")
}

/// The command line of the process `pid`. It is empty when there is no such process.
pub fn command_of(pid: u32) -> io::Result<String> {
    let pid = Pid::from_u32(pid);
    Ok(processes(ProcessesToUpdate::Some(&[pid]))?.process(pid).map(line).unwrap_or_default())
}

/// The command lines of all the processes. `None` when the system gives no list.
pub fn all_commands() -> Option<String> {
    let system = processes(ProcessesToUpdate::All).ok()?;
    let lines: Vec<String> = system.processes().values().map(line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A double click gives the program a console window that shows nothing. This starts the program again
/// without the window and returns `true`: the caller then ends. A console stays, so the programs that
/// Kartaro starts, for example `git`, do not open a window each time.
pub fn leave_console() -> bool {
    const MARK: &str = "KARTARO_NO_CONSOLE";
    let mut ids = [0; 2];
    // SAFETY: the buffer has the length that the call gets.
    let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    // A shell in the same console is a second process: the user started Kartaro there.
    if count != 1 || std::env::var_os(MARK).is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut command = Command::new(exe);
    command.args(std::env::args_os().skip(1)).env(MARK, "1").creation_flags(CREATE_NO_WINDOW);
    command.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A process that waits, with a child that waits.
    fn waiting() -> Child {
        spawn_tree(Command::new("cmd").args(["/c", "ping -n 30 127.0.0.1 >nul & rem end"])).unwrap()
    }

    fn wait_for_two(id: u32) {
        let end = Instant::now() + Duration::from_secs(10);
        while tree(&processes(ProcessesToUpdate::All).unwrap(), id).len() < 2 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_tree_starts_and_stops() {
        let mut child = waiting();
        let id = child.id();
        assert!(process_running(id) && tree_alive(id));
        assert!(command_of(id).unwrap().contains("ping"));
        assert!(all_commands().unwrap().contains("ping"));
        ask_tree_to_stop(id);
        child.wait().unwrap();
        assert!(!process_running(id) && !tree_alive(id));
        assert!(command_of(id).unwrap().is_empty());
    }

    #[test]
    fn a_tree_of_another_kartaro_stops_with_its_children() {
        let mut child = waiting();
        let id = child.id();
        wait_for_two(id);
        // Another process does not have the handle of the job.
        let job = jobs().as_mut().unwrap().remove(&id).unwrap();
        assert!(tree_alive(id) && active(&job) >= 2);
        kill_tree(id);
        child.wait().unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while active(&job) > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(active(&job), 0);
        assert!(!tree_alive(id));
    }
}
