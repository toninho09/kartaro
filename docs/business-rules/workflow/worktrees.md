# Worktrees

Index: [workflow.md](../workflow.md).

### Worktrees

**Worktrees** (P-33): the folder is `worktrees/<key>-<number>` in the data folder, and the branch is `kartaro/<key>-<number>`.
New plans with many agents in a project with worktrees use one branch for the plan (P-152) by default.
`Service::approve_plan` sets `plans.shared_branch = 1`.
Plans approved before this change keep the old flow.
A new branch starts at the base branch of the workflow (`base_branch`; empty = the `HEAD` of the repository).
The branch of a merge card or a revert card starts at the target of the card (P-d20261231).
Kartaro saves the name of that branch in the git config of the repository, `branch.<name>.kartaroBase`, for the diff of the card (P-155).
"Run agent" uses the same folder and branch (P-149).
A card of a plan with many agents (P-152) starts at the branch of the plan, `kartaro/<key>-plan<id>`.
The first card of the plan makes that branch at the base branch, or at the target branch of the plan (P-d20261230, `../code/merge.md`).
When a card of the plan needs the code of the base branch, the dispatcher merges the base branch into the branch of the plan automatically (P-153).
A conflict saves its files in the plan and shows them in the cause; it does not block the merge queue (P-149).
The branch of the plan has no worktree.
When the card is in `done` or `archived` and the process ended, Kartaro removes the folder.
The branch stays, unless a merge asked for its deletion (rule 20, P-d20261231-2).
A folder with changes that have no commit stays, and the work log gets one line.
The files that git ignores (for example `.env`) go away with the folder.

### Old work in a worktree

**Old work in a worktree** (P-100).
The first run of a card does not start when its folder has changes, or its branch has commits that are not in the base branch, and no run of the project made them.
This occurs after the delete of a project with the same key, or a restore of an old database.
The run fails and tells what to rename or delete.
The same check runs on the first run of a plan with many agents, for the branch of the plan (P-152).

### Setup of a worktree

**Setup of a worktree** (P-64).
`setup_command` (empty = no setup) and `setup_timeout_s` (1 to 3600, default 600) of the project.
`set_setup` changes them.

- The process of the run executes the command in the worktree before the agent starts.
  `KARTARO_REPO` has the folder of the repository, for example `cp "$KARTARO_REPO/.env" . && npm ci`.
- An ACP conversation with no messages shows `Running the worktree setup…` during the command, not `The agent starts…`.
- It runs one time in each worktree.
  The file `kartaro-setup` in the git folder of the worktree has the command that passed.
  Another command runs again.
- A failure ends the run as `failed`, with the reason `setup failed (exit <code>, <n> s)`.
  The work log of the card gets the last 40 lines of the output.
  "Try again" runs the setup again.
- The setup does not use the time limit of the agent.
  A stop of the run ends the setup.
- A run in the folder of the repository has no setup.
- The temporary folder of a merge check (rule 20) runs the setup first.
  A failure there is an error of the merge, not a failure of the check.
- An agent gets: `agents cannot change the setup command`.

Only a human changes the workflow, or starts and stops a run: `agents cannot change the workflow`, `agents cannot start or stop a run`.
