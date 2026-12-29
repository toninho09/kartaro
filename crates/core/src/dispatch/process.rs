//! The processes of the runs: locks, orphans and quiet agents.
//! Doc: docs/business-rules/workflow/runs.md

use super::*;
use crate::lock::{self, LockFile};

pub(crate) fn lock_file(runs: &Path, stem: &str) -> std::io::Result<LockFile> {
    let path = runs.join(format!("{stem}.lock"));
    OpenOptions::new().create(true).truncate(false).write(true).open(path).map(LockFile::new)
}

/// `true` when the process of the run holds its lock, or when its headless agent still works. The
/// agent has its own process group, so it can continue when the process of the run is killed.
pub(crate) fn alive(runs: &Path, stem: &str) -> bool {
    lock::held(&runs.join(format!("{stem}.lock"))) || agent_pid(&platform::script_path(runs, stem)).is_some()
}

/// The file with the process ID of a headless agent, while it works.
pub(super) fn pid_file(script: &Path) -> PathBuf {
    script.with_extension("pid")
}

/// The process ID in the PID file, when this process still runs `script`.
fn agent_pid(script: &Path) -> Option<u32> {
    let pid = std::fs::read_to_string(pid_file(script)).ok()?.trim().parse().ok()?;
    run::process_runs(pid, script).then_some(pid)
}

/// Stops the headless agent of a run that the human stopped, when the process of the run was killed.
/// With its process, the agent stops there (`exec`). It waits for the end of the agent.
pub fn stop_orphan(home: &Path, id: i64) {
    stop_orphan_of(home, &run_stem(id));
}

/// `stop_orphan` for the agent of a schedule.
pub fn stop_schedule_orphan(home: &Path, id: i64) {
    stop_orphan_of(home, &schedule_stem(id));
}

fn stop_orphan_of(home: &Path, stem: &str) {
    let runs = runs_dir(home);
    // The lock is free only without the process of the run. This also stops a new start for a moment.
    let Ok(lock) = File::open(runs.join(format!("{stem}.lock"))).map(LockFile::new) else { return };
    if lock.try_lock_shared().is_err() {
        return;
    }
    let file = platform::script_path(&runs, stem);
    if let Some(pid) = agent_pid(&file) {
        run::stop_group(pid, stop_grace(home));
        journal::remove_file(&pid_file(&file));
    }
}

/// The headless runs with no sign of work for `minutes` (P-57): the ID of the run and the time of the
/// last sign. A sign is a write in the log, in the conversation or on the card. A run whose card
/// waits for the human is not in the list. 0 minutes gives an empty list.
pub fn quiet_runs(svc: &Service, home: &Path, minutes: u32) -> Result<HashMap<i64, i64>, Error> {
    let mut quiet = HashMap::new();
    if minutes == 0 {
        return Ok(quiet);
    }
    let (stores, limit) = (Stores::from_env(), crate::now() - i64::from(minutes) * 60);
    for run in svc.active_runs()?.into_iter().filter(|r| r.headless() && r.state == RunState::Running) {
        let Some(card) = svc.card_activity(run.task_id)? else { continue };
        let mut last = card.max(run.started_at).max(session::modified(&log_path(home, run.id)).unwrap_or(0));
        // The search of the conversation reads folders, so it is only for a run that looks quiet.
        if last < limit
            && let Some(s) = svc.last_session(SessionOwner::Run(run.id))?
        {
            last = last.max(session::last_write(svc, &stores, &s)?.unwrap_or(0));
        }
        if last < limit {
            quiet.insert(run.id, last);
        }
    }
    Ok(quiet)
}
