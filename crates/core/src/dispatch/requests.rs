//! The look at the open pull requests and merge requests of a project (P-93). The process of
//! `kartaro request-exec <key>` waits for the network, so that the board does not wait.
//! Doc: docs/business-rules/code/requests.md

use super::*;
use crate::forge::{Client, ForgeSettings, RequestState};
use crate::{CardRequest, request};

/// The name of the lock of the process.
pub(super) fn request_stem(key: &str) -> String {
    format!("requests-{key}")
}

/// Looks one time at each request that is due. Only one process works for each project.
pub fn exec_requests(svc: &mut Service, home: &Path, key: &str) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot look at the pull requests: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(io)?;
    let lock = lock_file(&runs, &request_stem(key)).map_err(io)?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let settings = svc.forge(key)?;
    for q in svc.due_requests(key)? {
        // The request stays on its server when the human changes the settings.
        let settings = ForgeSettings { host: q.host.clone(), path: q.path.clone(), ..settings.clone() };
        let done = Client::new(&settings).and_then(|client| look_at_request(svc, &client, &q));
        if let Err(e) = done {
            journal::warn("request", &q.reference, e.to_string());
            svc.fail_request(q.id, &e.to_string())?;
        }
    }
    Ok(())
}

/// One look at a request: its state, its merge, and its problems for the agent.
pub fn look_at_request(svc: &mut Service, client: &Client, q: &CardRequest) -> Result<(), Error> {
    let repo =
        svc.repo_path(&q.project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    let status = client.request(q.number)?;
    if status.state == RequestState::Merged {
        if status.merge_commit.is_empty() {
            return Err(Error::Invalid(format!("{} gave no merge commit", q.host)));
        }
        let commit = request::merged_commit(&repo, &q.branch, &status.head, &q.pushed);
        let unpushed = request::has_unpushed(&repo, &q.branch, &status.head, &q.pushed);
        svc.finish_request(q.id, &status.merge_commit, &commit, unpushed)?;
        svc.save_request_status(q.id, &status)?;
        let updated = request::update_branch(&repo, &q.remote, &q.target, &q.target);
        // The user can have the commit already, in a branch that has local commits too.
        if request::has_commit(&repo, &status.merge_commit, &q.target)
            || merge::branch_commit(&repo, &q.target).is_none()
        {
            return svc.request_synced(q.id);
        }
        return updated.map(|_| ());
    }
    let q = svc.save_request_status(q.id, &status)?;
    if svc.sends_problems(&q)?
        && let Some(text) = request::feedback(client, &status, &q.target, true)
    {
        update_from_server(&repo, &q);
        svc.return_request(None, q.id, &text)?;
    }
    Ok(())
}

/// Gets the commits that a person added to the request on the server, before the agent works again. With an
/// error, the agent works with the local branch, and the next push tells the difference.
pub fn update_from_server(repo: &Path, q: &CardRequest) {
    if let Err(e) = request::update_branch(repo, &q.remote, &q.remote_branch, &q.branch) {
        journal::warn("request", &q.reference, e.to_string());
    }
}
