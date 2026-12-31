//! The business rules of a card whose agent merges one branch into another (P-d20261231).
//! Doc: docs/business-rules/code/merge-card.md

use super::*;
use crate::{Concurrency, merge};

/// The only branch that a card starts at and merges into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTarget {
    pub branch: String,
    /// The card merges only with a merge commit: a squash loses the link to the source.
    pub merge_commit: bool,
}

/// The fixed target of a revert card (P-d20261230-3) or of a merge card. `None`: another card.
pub(super) fn card_target(conn: &Connection, task_id: i64) -> Result<Option<CardTarget>, Error> {
    if let Some(branch) = service_revert::revert_card_target(conn, task_id)? {
        return Ok(Some(CardTarget { branch, merge_commit: false }));
    }
    let sql = "SELECT target FROM merge_cards WHERE task_id = ?1";
    let branch = conn.prepare_cached(sql)?.query_row([task_id], |r| r.get(0)).optional()?;
    Ok(branch.map(|branch| CardTarget { branch, merge_commit: true }))
}

/// The description of a merge card: what the agent must do.
fn description(source: &str, target: &str) -> String {
    format!(
        "Merge the branch `{source}` into `{target}`, resolve the conflicts and check the result.\n\n\
         The branch of this card starts at `{target}`. The merge of step 1 is the work of this card, so do it also \
         when another instruction says to not merge. Do not change `{source}` or `{target}`: Kartaro merges the \
         branch of this card into `{target}` after the approval.\n\n\
         1. Run `git merge --no-ff {source}` in the folder of this card.\n\
         2. Resolve each conflict. Keep the behaviour of the two branches. When their changes contradict each \
         other, call `ask_human`.\n\
         3. Find the problems that git does not show, for example a removed name that the other branch uses, or two \
         migrations with the same number. Run the tests of the project. Fix only what the merge broke.\n\
         4. Commit the result. Do not squash and do not rebase: git must know that `{source}` is merged.\n\
         5. Send the card to review with the branch of this card as the code. In a comment, give each file that had \
         a conflict and how you resolved it."
    )
}

impl Service {
    /// The fixed target of a card, for the merge dialog.
    pub fn card_target(&self, reference: &str) -> Result<Option<CardTarget>, Error> {
        card_target(&self.conn, find_task(&self.conn, reference)?.id)
    }

    /// Makes a card in `todo` whose agent merges `source` into `target`. The merge of that card changes
    /// `target`. `delete_source` deletes `source` after that merge. Only a human can do it.
    pub fn create_merge_card(
        &mut self,
        actor: &Actor,
        project: &str,
        source: &str,
        target: &str,
        delete_source: bool,
    ) -> Result<Task, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot merge branches".into()));
        }
        let wf = self.workflow(project)?;
        if wf.concurrency != Concurrency::Worktree {
            return Err(Error::Invalid(
                "a merge of branches needs worktrees; select Worktrees in the workflow of the project".into(),
            ));
        }
        let repo =
            self.repo_path(project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
        if source == target {
            return Err(Error::Invalid("select two different branches".into()));
        }
        let mut commits = Vec::new();
        for branch in [source, target] {
            if branch.starts_with("kartaro/") {
                return Err(Error::Invalid("the branches kartaro/… are for the cards and the plans".into()));
            }
            let commit = merge::branch_commit(&repo, branch);
            commits.push(commit.ok_or_else(|| Error::Invalid(format!("the branch {branch} does not exist")))?);
        }
        if merge::is_ancestor(&repo, &commits[0], &commits[1]) {
            return Err(Error::Invalid(format!("{target} already has all the code of {source}")));
        }
        let base = if wf.base_branch.is_empty() { merge::current_branch(&repo) } else { Some(wf.base_branch) };
        if delete_source && base.as_deref() == Some(source) {
            return Err(Error::Invalid(format!("{source} is the base branch of the project; keep it")));
        }
        let new = NewTask {
            title: format!("Merge {source} into {target}"),
            description: description(source, target),
            ..Default::default()
        };
        check_new_task(&new)?;
        let tx = self.write()?;
        let task = create_task_tx(&tx, actor, project, new)?;
        tx.execute(
            "INSERT INTO merge_cards (task_id, source, target, delete_source) VALUES (?1, ?2, ?3, ?4)",
            params![task.id, source, target, delete_source],
        )?;
        tx.commit()?;
        Ok(task)
    }

    /// Deletes the source of the merge card `task_id` when the human asked for it and the target has all
    /// its commits. It tries one time. A source that stays gives a comment on the card.
    pub(super) fn delete_merged_source(&mut self, task_id: i64) -> Result<(), Error> {
        let row: Option<(String, String)> = self
            .conn
            .prepare_cached("SELECT source, target FROM merge_cards WHERE task_id = ?1 AND delete_source = 1")?
            .query_row([task_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((source, target)) = row else { return Ok(()) };
        let task = load_task(&self.conn, task_id)?;
        let Some(repo) = self.repo_path(&task.project)? else { return Ok(()) };
        let why = match merge::branch_commit(&repo, &source) {
            None => None,
            Some(tip) if !merge::is_ancestor(&repo, &tip, &format!("refs/heads/{target}")) => {
                Some(format!("it has commits that are not in `{target}`"))
            }
            Some(_) if merge::open_in(&repo, &source).is_some() => Some("a folder has it open".into()),
            Some(tip) => (!merge::delete_branch(&repo, &source, &tip)).then(|| "git refused".into()),
        };
        let tx = self.write()?;
        tx.execute("UPDATE merge_cards SET delete_source = 0 WHERE task_id = ?1", [task_id])?;
        if let Some(why) = why {
            let text = format!("Kartaro did not delete the branch `{source}`: {why}.");
            let actor = Actor::Agent("kartaro".into());
            service_comment::insert_comment(&tx, task_id, &actor, CommentKind::Note, &text, None, now())?;
        }
        record(&tx, "task.updated", find_project(&tx, &task.project)?.id, Some(task_id))?;
        tx.commit()?;
        Ok(())
    }
}
