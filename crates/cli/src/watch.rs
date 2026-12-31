//! `kartaro watch`: the events of the board as lines.
//! Doc: docs/cli/usage.md

use super::*;

/// The filters and the format of `kartaro watch`.
pub(super) struct WatchSpec<'a> {
    pub(super) project_id: Option<i64>,
    pub(super) kind: Option<&'a str>,
    pub(super) json: bool,
    pub(super) with_task: bool,
}

/// Prints one event per line until the process stops (Ctrl-C).
/// The kinds of the events that `Service` records.
const EVENT_KINDS: [&str; 28] = [
    "check.again",
    "check.error",
    "check.failed",
    "check.passed",
    "comment.added",
    "comment.deleted",
    "comment.updated",
    "plan.changed",
    "plan.merge_failed",
    "project.check",
    "project.created",
    "project.deleted",
    "project.memory",
    "project.paused",
    "project.sandbox",
    "project.setup",
    "project.team",
    "project.updated",
    "project.wip_limit",
    "project.workflow",
    "run.changed",
    "run.start",
    "task.created",
    "task.deleted",
    "task.heartbeat",
    "task.log",
    "task.moved",
    "task.updated",
];

// One event per line, text or JSON (A-11).
pub(super) fn watch(
    svc: &mut Service,
    project: Option<&str>,
    json: bool,
    with_task: bool,
    kind: Option<&str>,
) -> Result<()> {
    if let Some(kind) = kind
        && !EVENT_KINDS.contains(&kind)
    {
        anyhow::bail!("unknown event kind '{kind}'. The kinds are: {}", EVENT_KINDS.join(", "));
    }
    let project_id = project.map(|key| svc.project(key).map(|p| p.id)).transpose()?;
    let spec = WatchSpec { project_id, kind, json, with_task };
    let mut watch = svc.watch();
    let mut version = svc.data_version()?;
    let mut cursor = svc.last_seq()?;
    loop {
        version = svc.wait_change(&mut watch, version, None)?;
        for line in event_lines(svc, &mut cursor, &spec)? {
            out!("{line}");
        }
    }
}

/// The lines of the events after `cursor` that match `spec`. Moves `cursor` to the last event.
pub(super) fn event_lines(svc: &Service, cursor: &mut i64, spec: &WatchSpec) -> Result<Vec<String>> {
    let Some(events) = svc.events_since(*cursor)? else {
        eprintln!("the event cursor is too old; some events were lost");
        *cursor = svc.last_seq()?;
        return Ok(Vec::new());
    };
    let mut lines = Vec::new();
    for e in &events {
        if spec.project_id.is_some_and(|pid| e.project_id != Some(pid)) || spec.kind.is_some_and(|k| e.kind != k) {
            continue;
        }
        lines.push(event_line(svc, e, spec.json, spec.with_task)?);
    }
    if let Some(last) = events.last() {
        *cursor = last.seq;
    }
    Ok(lines)
}

/// One line of `kartaro watch`: text, or a JSON object.
pub(super) fn event_line(svc: &Service, e: &Event, json: bool, with_task: bool) -> Result<String> {
    let task = match e.task_id {
        Some(id) => svc.task_by_id(id)?,
        None => None,
    };
    let project = match &task {
        Some(t) => Some(t.project.clone()),
        None => match e.project_key.clone() {
            Some(key) => Some(key),
            None => match e.project_id {
                Some(pid) => svc
                    .list_projects()?
                    .into_iter()
                    .chain(svc.list_archived_projects()?)
                    .find(|p| p.id == pid)
                    .map(|p| p.key),
                None => None,
            },
        },
    };
    if json {
        let task_value = match (&task, e.task_id) {
            (Some(t), _) => serde_json::Value::String(t.reference.clone()),
            (None, Some(id)) => serde_json::json!(id),
            (None, None) => serde_json::Value::Null,
        };
        let obj = serde_json::json!({
            "seq": e.seq,
            "kind": e.kind,
            "project": project,
            "task": task_value,
            "created_at": e.created_at,
        });
        return Ok(obj.to_string());
    }
    let mut line = format!("{} {}", iso_time(e.created_at), e.kind);
    let subject = match (&task, e.task_id) {
        (Some(t), _) => Some(t.reference.clone()),
        (None, Some(id)) => Some(id.to_string()),
        (None, None) => project,
    };
    if let Some(subject) = subject {
        line.push(' ');
        line.push_str(&subject);
    }
    if with_task && let Some(t) = &task {
        line.push(' ');
        line.push_str(&kartaro_mcp::task_line(t));
    }
    Ok(line)
}

/// Unix time to UTC ISO 8601, for example `2026-12-19T12:34:56Z`.
fn iso_time(ts: i64) -> String {
    let (y, m, d, hh, mm, ss) = civil_time(ts);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}
