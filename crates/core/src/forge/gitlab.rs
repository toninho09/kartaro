//! The requests to GitLab.com and to a GitLab server of a company.
//! Doc: docs/business-rules/projects/services.md

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{
    CiState, Client, Connection, FailedJob, ISSUE_PAGE, Issue, IssuePage, IssueQuery, NewRequest, RequestNote,
    RequestState, RequestStatus, ReviewState, encode, names, text,
};
use crate::Error;

/// The access level "Developer": the lowest one that can push a branch.
const DEVELOPER: i64 = 30;

/// The most pages of threads that one look reads.
const MAX_PAGES: usize = 20;

/// The URL of the project. GitLab takes the full path with its subgroups as one encoded ID.
fn project(c: &Client) -> String {
    format!("projects/{}", encode(&c.path))
}

pub(super) fn test(c: &Client) -> Result<Connection, Error> {
    let user = c.get("user")?;
    let repo = c.get(&project(c))?;
    let access = &repo["permissions"];
    let level = |name: &str| access[name]["access_level"].as_i64().unwrap_or(0);
    let level = level("project_access").max(level("group_access"));
    Ok(Connection {
        user: text(&user["username"]),
        path: text(&repo["path_with_namespace"]),
        default_branch: text(&repo["default_branch"]),
        // An administrator can push without a role in the project.
        can_push: level >= DEVELOPER || user["is_admin"] == true,
    })
}

pub(super) fn issues(c: &Client, q: &IssueQuery) -> Result<IssuePage, Error> {
    let json = c.get(&format!("{}/{}", project(c), issues_query(q)))?;
    let issues: Vec<Issue> = json.as_array().into_iter().flatten().map(read_issue).collect();
    // A full page can be the last one. Then the next page is empty.
    let more = issues.len() == ISSUE_PAGE;
    Ok(IssuePage { issues, more })
}

fn issues_query(q: &IssueQuery) -> String {
    let mut url =
        format!("issues?state=opened&order_by=created_at&sort=desc&per_page={ISSUE_PAGE}&page={}", q.page.max(1));
    let filters =
        [("search", &q.search), ("labels", &q.label), ("assignee_username", &q.assignee), ("milestone", &q.milestone)];
    for (name, value) in filters {
        if !value.trim().is_empty() {
            url += &format!("&{name}={}", encode(value.trim()));
        }
    }
    url
}

pub(super) fn issue(c: &Client, number: i64) -> Result<Issue, Error> {
    Ok(read_issue(&c.get(&format!("{}/issues/{number}", project(c)))?))
}

fn read_issue(v: &Value) -> Issue {
    let labels = v["labels"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    Issue {
        number: v["iid"].as_i64().unwrap_or(0),
        title: text(&v["title"]),
        body: text(&v["description"]),
        url: text(&v["web_url"]),
        author: text(&v["author"]["username"]),
        labels,
        assignees: names(&v["assignees"], "username"),
        milestone: text(&v["milestone"]["title"]),
    }
}

pub(super) fn find_request(c: &Client, branch: &str) -> Result<Option<(i64, String)>, Error> {
    let list = c.get(&format!("{}/merge_requests?state=opened&source_branch={}", project(c), encode(branch)))?;
    Ok(list.as_array().and_then(|l| l.first()).map(number_and_url))
}

fn number_and_url(v: &Value) -> (i64, String) {
    (v["iid"].as_i64().unwrap_or(0), text(&v["web_url"]))
}

pub(super) fn create_request(c: &Client, new: &NewRequest) -> Result<(i64, String), Error> {
    let draft = if new.draft { "Draft: " } else { "" };
    let body = json!({
        "title": format!("{draft}{}", new.title), "description": new.body, "source_branch": new.branch,
        "target_branch": new.target, "squash": new.squash, "remove_source_branch": new.delete_branch,
    });
    Ok(number_and_url(&c.call("POST", &format!("{}/merge_requests", project(c)), Some(&body))?))
}

pub(super) fn request(c: &Client, number: i64) -> Result<RequestStatus, Error> {
    let url = format!("{}/merge_requests/{number}", project(c));
    let mr = c.get(&url)?;
    let mut status = read_request(&mr);
    if status.state != RequestState::Open {
        return Ok(status);
    }
    status.notes = open_notes(c, &discussions(c, &url)?);
    // An old server or a lower plan does not have the approvals.
    let approved = c
        .get(&format!("{url}/approvals"))
        .is_ok_and(|a| a["approved"] == true && a["approved_by"].as_array().is_some_and(|by| !by.is_empty()));
    // GitLab with no paid plan has no "request changes": an open thread of a member is the request.
    status.review = if mr["detailed_merge_status"] == "requested_changes" || status.notes.iter().any(|n| n.trusted) {
        ReviewState::Changes
    } else if approved {
        ReviewState::Approved
    } else {
        ReviewState::Pending
    };
    if status.ci == CiState::Failed
        && let Some(id) = mr["head_pipeline"]["id"].as_i64()
    {
        // The pipeline of a fork is in another project.
        let owner = mr["head_pipeline"]["project_id"].as_i64().map_or_else(|| project(c), |p| format!("projects/{p}"));
        let jobs = c.get(&format!("{owner}/pipelines/{id}/jobs?scope[]=failed&per_page=50"))?;
        let jobs = jobs.as_array().into_iter().flatten().filter(|j| j["allow_failure"] != true);
        status.jobs = jobs
            .map(|j| FailedJob { id: j["id"].as_i64(), name: text(&j["name"]), url: text(&j["web_url"]) })
            .collect();
        if status.jobs.is_empty() {
            // An external CI, for example Jenkins, gives only a status of the commit.
            let url = format!("{owner}/repository/commits/{}/statuses?per_page=100", status.head);
            let statuses = c.get(&url).unwrap_or_default();
            let failed = statuses.as_array().into_iter().flatten().filter(|j| j["status"] == "failed");
            status.jobs = failed
                .filter(|j| j["allow_failure"] != true)
                .map(|j| FailedJob { id: None, name: text(&j["name"]), url: text(&j["target_url"]) })
                .collect();
        }
    }
    Ok(status)
}

/// All the threads of a merge request. The oldest are first, so the new ones are on the last page.
fn discussions(c: &Client, url: &str) -> Result<Vec<Value>, Error> {
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let found = c.get(&format!("{url}/discussions?per_page=100&page={page}"))?;
        let found = found.as_array().cloned().unwrap_or_default();
        let last = found.len() < 100;
        all.extend(found);
        if last {
            break;
        }
    }
    Ok(all)
}

/// The notes of the threads that are not resolved.
fn open_notes(c: &Client, discussions: &[Value]) -> Vec<RequestNote> {
    let mut members = HashMap::new();
    let mut found = Vec::new();
    for d in discussions {
        let notes: Vec<&Value> = d["notes"].as_array().into_iter().flatten().collect();
        if !notes.iter().any(|n| n["resolvable"] == true && n["resolved"] == false) {
            continue;
        }
        for n in notes.into_iter().filter(|n| n["system"] != true) {
            let author = n["author"]["id"].as_i64().unwrap_or(0);
            let trusted = *members.entry(author).or_insert_with(|| {
                let member = c.get(&format!("{}/members/all/{author}", project(c)));
                member.is_ok_and(|m| m["access_level"].as_i64().unwrap_or(0) >= DEVELOPER)
            });
            let at = &n["position"];
            found.push(RequestNote {
                id: n["id"].as_i64().unwrap_or(0),
                author: text(&n["author"]["username"]),
                trusted,
                file: at["new_path"].as_str().or(at["old_path"].as_str()).unwrap_or_default().into(),
                line: at["new_line"].as_i64().or(at["old_line"].as_i64()),
                body: text(&n["body"]),
            });
        }
    }
    found
}

fn read_request(v: &Value) -> RequestStatus {
    let state = match v["state"].as_str() {
        Some("merged") => RequestState::Merged,
        Some("closed") => RequestState::Closed,
        _ => RequestState::Open,
    };
    // A fast-forward merge has no merge commit: the squash commit or the last commit is in the target.
    let commits = ["merge_commit_sha", "squash_commit_sha", "sha"];
    let merge_commit = commits.iter().find_map(|k| v[k].as_str()).filter(|_| state == RequestState::Merged);
    RequestStatus {
        number: v["iid"].as_i64().unwrap_or(0),
        url: text(&v["web_url"]),
        state,
        draft: v["draft"] == true,
        head: text(&v["sha"]),
        ci: match v["head_pipeline"]["status"].as_str() {
            None => CiState::None,
            Some("success" | "skipped") => CiState::Passed,
            Some("failed") => CiState::Failed,
            Some("canceled" | "canceling") => CiState::Unknown,
            Some(_) => CiState::Running,
        },
        conflict: v["has_conflicts"] == true,
        merge_commit: merge_commit.unwrap_or_default().into(),
        ..Default::default()
    }
}
