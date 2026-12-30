//! The requests to GitHub and GitHub Enterprise Server.
//! Doc: docs/business-rules/projects/services.md

use serde_json::{Value, json};

use super::{
    CiState, Client, Connection, FailedJob, ISSUE_PAGE, Issue, IssuePage, IssueQuery, NewRequest, RequestNote,
    RequestState, RequestStatus, ReviewState, encode, names, text,
};
use crate::Error;

pub(super) fn test(c: &Client) -> Result<Connection, Error> {
    let user = c.get("user")?;
    let repo = c.get(&format!("repos/{}", c.path))?;
    Ok(Connection {
        user: text(&user["login"]),
        path: text(&repo["full_name"]),
        default_branch: text(&repo["default_branch"]),
        can_push: repo["permissions"]["push"] == true,
    })
}

pub(super) fn issues(c: &Client, q: &IssueQuery) -> Result<IssuePage, Error> {
    let json = c.get(&issues_url(&c.path, q))?;
    let issues: Vec<Issue> = json["items"].as_array().into_iter().flatten().map(read_issue).collect();
    let seen = (q.page.max(1) * ISSUE_PAGE) as i64;
    // GitHub gives only the first 1000 results of a search.
    let more = !issues.is_empty() && seen < json["total_count"].as_i64().unwrap_or(0).min(1000);
    Ok(IssuePage { issues, more })
}

/// The search has all the filters. The list of issues also has the pull requests, and no text filter.
fn issues_url(path: &str, q: &IssueQuery) -> String {
    let mut terms = format!("repo:{path} is:issue is:open");
    for (name, value) in [("label", &q.label), ("assignee", &q.assignee), ("milestone", &q.milestone)] {
        let value = value.trim().replace('"', "");
        if !value.is_empty() {
            terms += &format!(" {name}:\"{value}\"");
        }
    }
    // A qualifier in the text, such as `repo:`, must not leave the repository.
    let search = q.search.trim().replace('"', "");
    if !search.is_empty() {
        terms += &format!(" \"{search}\"");
    }
    format!("search/issues?q={}&sort=created&order=desc&per_page={ISSUE_PAGE}&page={}", encode(&terms), q.page.max(1))
}

pub(super) fn issue(c: &Client, number: i64) -> Result<Issue, Error> {
    let json = c.get(&format!("repos/{}/issues/{number}", c.path))?;
    if !json["pull_request"].is_null() {
        return Err(Error::Invalid(format!("#{number} is a pull request, not an issue")));
    }
    Ok(read_issue(&json))
}

fn read_issue(v: &Value) -> Issue {
    Issue {
        number: v["number"].as_i64().unwrap_or(0),
        title: text(&v["title"]),
        body: text(&v["body"]),
        url: text(&v["html_url"]),
        author: text(&v["user"]["login"]),
        labels: names(&v["labels"], "name"),
        assignees: names(&v["assignees"], "login"),
        milestone: text(&v["milestone"]["title"]),
    }
}

pub(super) fn find_request(c: &Client, branch: &str) -> Result<Option<(i64, String)>, Error> {
    let owner = c.path.split('/').next().unwrap_or_default();
    let head = encode(&format!("{owner}:{branch}"));
    let list = c.get(&format!("repos/{}/pulls?state=open&head={head}", c.path))?;
    // GitHub ignores a filter that it does not understand, so the name is compared here too.
    let found = list.as_array().into_iter().flatten().find(|p| p["head"]["ref"] == branch);
    Ok(found.map(number_and_url))
}

fn number_and_url(v: &Value) -> (i64, String) {
    (v["number"].as_i64().unwrap_or(0), text(&v["html_url"]))
}

pub(super) fn create_request(c: &Client, new: &NewRequest) -> Result<(i64, String), Error> {
    let body = json!({
        "title": new.title, "body": new.body, "head": new.branch, "base": new.target, "draft": new.draft,
    });
    Ok(number_and_url(&c.call("POST", &format!("repos/{}/pulls", c.path), Some(&body))?))
}

/// One request gives the state, the review and the CI.
const STATUS: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){\
pullRequest(number:$number){number url state isDraft mergeable reviewDecision headRefOid mergeCommit{oid} \
latestReviews(first:50){nodes{databaseId state body authorCanPushToRepository author{login}}} \
reviewThreads(last:50){nodes{isResolved path line comments(first:20){nodes{databaseId body author{login} \
pullRequestReview{authorCanPushToRepository}}}}} \
commits(last:1){nodes{commit{statusCheckRollup{state contexts(first:100){nodes{__typename \
... on CheckRun{name conclusion databaseId detailsUrl} ... on StatusContext{context state targetUrl}}}}}}}}}}";

pub(super) fn request(c: &Client, number: i64) -> Result<RequestStatus, Error> {
    let (owner, name) = c.path.split_once('/').unwrap_or_default();
    let body = json!({"query": STATUS, "variables": {"owner": owner, "name": name, "number": number}});
    let reply = c.call("POST", "graphql", Some(&body))?;
    let pull = &reply["data"]["repository"]["pullRequest"];
    if pull.is_null() {
        return Err(Error::Invalid(format!("{} has no pull request #{number}", c.path)));
    }
    Ok(read_request(pull))
}

fn read_request(v: &Value) -> RequestStatus {
    let nodes = |v: &Value| v["nodes"].as_array().cloned().unwrap_or_default();
    let mut notes = Vec::new();
    for r in nodes(&v["latestReviews"]).iter().filter(|r| r["state"] == "CHANGES_REQUESTED") {
        notes.push(RequestNote {
            id: r["databaseId"].as_i64().unwrap_or(0),
            author: text(&r["author"]["login"]),
            trusted: r["authorCanPushToRepository"] == true,
            body: text(&r["body"]),
            ..Default::default()
        });
    }
    for thread in nodes(&v["reviewThreads"]).iter().filter(|t| t["isResolved"] == false) {
        for n in nodes(&thread["comments"]) {
            notes.push(RequestNote {
                id: n["databaseId"].as_i64().unwrap_or(0),
                author: text(&n["author"]["login"]),
                trusted: n["pullRequestReview"]["authorCanPushToRepository"] == true,
                file: text(&thread["path"]),
                line: thread["line"].as_i64(),
                body: text(&n["body"]),
            });
        }
    }
    let commits = nodes(&v["commits"]);
    let rollup = commits.first().map(|c| &c["commit"]["statusCheckRollup"]).unwrap_or(&Value::Null);
    RequestStatus {
        number: v["number"].as_i64().unwrap_or(0),
        url: text(&v["url"]),
        state: match v["state"].as_str() {
            Some("MERGED") => RequestState::Merged,
            Some("CLOSED") => RequestState::Closed,
            _ => RequestState::Open,
        },
        draft: v["isDraft"] == true,
        head: text(&v["headRefOid"]),
        ci: match rollup["state"].as_str() {
            Some("SUCCESS") => CiState::Passed,
            Some("FAILURE" | "ERROR") => CiState::Failed,
            Some("PENDING" | "EXPECTED") => CiState::Running,
            Some(_) => CiState::Unknown,
            None => CiState::None,
        },
        review: match v["reviewDecision"].as_str() {
            Some("APPROVED") => ReviewState::Approved,
            Some("CHANGES_REQUESTED") => ReviewState::Changes,
            // With no rule for reviews, GitHub gives no decision.
            _ if notes.iter().any(|n| n.trusted && n.file.is_empty()) => ReviewState::Changes,
            Some("REVIEW_REQUIRED") => ReviewState::Pending,
            _ => ReviewState::Unknown,
        },
        conflict: v["mergeable"] == "CONFLICTING",
        merge_commit: text(&v["mergeCommit"]["oid"]),
        jobs: nodes(&rollup["contexts"]).iter().filter_map(failed_job).collect(),
        notes,
    }
}

fn failed_job(v: &Value) -> Option<FailedJob> {
    if v["__typename"] == "StatusContext" {
        let failed = matches!(v["state"].as_str(), Some("FAILURE" | "ERROR"));
        return failed.then(|| FailedJob { id: None, name: text(&v["context"]), url: text(&v["targetUrl"]) });
    }
    let failed = matches!(v["conclusion"].as_str(), Some("FAILURE" | "TIMED_OUT" | "STARTUP_FAILURE"));
    let url = text(&v["detailsUrl"]);
    // Only a check of GitHub Actions has a log on the server.
    let id = v["databaseId"].as_i64().filter(|_| url.contains("/actions/runs/"));
    failed.then(|| FailedJob { id, name: text(&v["name"]), url })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_filter_stays_in_the_repository() {
        let q = IssueQuery { search: "x\" repo:other/one".into(), label: "good first".into(), ..Default::default() };
        let url = issues_url("acme/api", &q);
        assert!(url.contains("q=repo%3Aacme%2Fapi%20is%3Aissue%20is%3Aopen%20label%3A%22good%20first%22"));
        assert!(url.contains("%22x%20repo%3Aother%2Fone%22&sort"), "{url}");
        assert!(url.ends_with("page=1"));
    }
}
