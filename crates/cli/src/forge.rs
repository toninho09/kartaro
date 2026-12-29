//! The commands for the git server of a project (P-90, P-91).
//! Doc: docs/cli/commands.md

use super::*;
use kartaro_core::forge::{Client, IssueQuery};

/// Changes the fields that have a value, shows the settings and tests the connection.
pub(super) fn settings(
    svc: &mut Service,
    key: &str,
    change: impl FnOnce(&mut ForgeSettings),
    test: bool,
) -> Result<()> {
    let old = svc.forge(key)?;
    let mut forge = old.clone();
    change(&mut forge);
    if forge != old {
        svc.set_forge(&Actor::Human, key, forge)?;
        forge = svc.forge(key)?;
    }
    let or = |text: &str| if text.is_empty() { "not set".to_string() } else { text.to_string() };
    out!("{}  host:{}  path:{}", forge.kind.map_or("kind not set", ForgeKind::name), or(&forge.host), or(&forge.path));
    if forge.delivery == Delivery::Request {
        let open = if forge.on_open == OnOpen::Done { "done" } else { "review" };
        let problem = if forge.on_problem == OnProblem::Agent { "agent" } else { "ask" };
        let name = forge.short_name();
        out!("merges with {name}s  on-open:{open}  on-problem:{problem}  branch:{}", forge.branch_template);
    }
    if test {
        let c = Client::new(&forge)?.test()?;
        let push = if c.can_push { "can push" } else { "cannot push" };
        out!("connected as {} to {}  default branch:{}  {push}", c.user, c.path, c.default_branch);
    }
    Ok(())
}

pub(super) fn issues(cmd: IssuesCmd, svc: &mut Service) -> Result<()> {
    match cmd {
        IssuesCmd::List { search, project, label, assignee, milestone, page } => {
            let key = current_project(svc, project.as_deref())?.key;
            let forge = svc.forge(&key)?;
            let query = IssueQuery { search, label, assignee, milestone, page };
            let list = Client::new(&forge)?.issues(&query)?;
            let cards = svc.imported_issues(&key, &forge.host, &forge.path)?;
            for issue in &list.issues {
                let labels =
                    if issue.labels.is_empty() { String::new() } else { format!("  [{}]", issue.labels.join(", ")) };
                let card = cards.get(&issue.number).map(|c| format!("  -> {c}")).unwrap_or_default();
                out!("#{} {}{labels}{card}", issue.number, issue.title);
            }
            if list.more {
                out!("more issues: --page {}", page.max(1) + 1);
            }
        }
        IssuesCmd::Import { numbers, project } => {
            let key = current_project(svc, project.as_deref())?.key;
            let forge = svc.forge(&key)?;
            let client = Client::new(&forge)?;
            for number in numbers {
                let done = svc.import_issue(&Actor::Human, &key, &forge, &client.issue(number)?)?;
                let cut = if done.cut { "  (the text is cut)" } else { "" };
                out!("{}{cut}", kartaro_mcp::task_line(&done.task));
            }
        }
    }
    Ok(())
}
