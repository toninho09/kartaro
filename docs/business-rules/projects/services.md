# Storage, away, git, sandbox

Index: [projects.md](../projects.md).

## 24. Storage

`clean_up(actor, days)` deletes old content (P-53).
Only the human can do it: `agents cannot clean up`.
`cleanup_preview(days)` gives the same numbers and deletes nothing.

- **Cards**: the cards in `archived` for more than `days` days, in all the projects, with their subtasks, comments, code rounds and files.
  A card stays when a subtask is not old or not archived, when a run is active, when its worktree exists, when its merged branch waits for the delete, or when its parent or a card that waits on it is not finished.
- **Files**: the files in `files/` that no card uses, and the scripts, logs, locks and conversation events in `runs/` of the agents that ended.
  A file that changed in the last hour stays.
  The files of a conversation of a project stay until the human deletes the conversation (P-89).
- **Events**: the last 5,000 stay.
  Then `VACUUM` gives the space of the database back.
- The costs of a project stay (P-52).
  The deleted cards stay in the daily backups for up to 7 days, and in the last 3 copies from before an update (A-34).
  The files of the attachments are in no backup.

**Limit**: `storage_limit_mb` in `config.toml`.
When the data folder is larger, the board shows a message at its start and each day.
It deletes nothing.
The worktrees do not count: the cleanup cannot remove them.
The service log counts, and it limits its own size (A-29).

## 25. While you were away

`digest(since, until)` in `crates/core/src/service_digest.rs` gives the work in a time range (P-68), in the projects that are not archived.

- **Finished**: the cards in `done` whose last move is by an agent or by the merge queue.
- **Failed**: the runs and the agents of the schedules that are still failed, and the cards in `todo` that the merge queue sent back.
- **To review**: the cards in `review` that an agent moved there.
- **Cost**: the conversations that started in the range.
- The moves of the human are not in the digest.
  The GUI selects the range: an absence is 30 minutes or more.

## 26. Git server of a project

`crates/core/src/forge.rs` talks with GitHub and GitLab, also on the server of a company (P-90).
`service_forge.rs` has the rules.

- Kartaro calls `gh api` or `glab api`.
  The CLI has the login, so Kartaro saves no token.
  `glab` gets the host in `GITLAB_HOST`, because its option `--hostname` refuses a port.
- Only the human changes the settings: `projects.forge`.
  The host and the path come from the git remote when they are empty.
  The kind is known for `github.com` and `gitlab.com`; for another host the human selects it.
- The host of the API can be different from the host of SSH, and it can have a port.
  The path can have subgroups.
  A GitLab in a subfolder of a URL does not work.
- The branch on the server has a template with `{number}` and an optional `{key}`, for example `feature/{key}-{number}`.
- A change between the local merge and the requests clears the merge queue and the automatic approvals of the project.

**Issues** (P-91).
The human selects open issues and Kartaro makes one card for each, in `backlog`.

- The card has the title, the link, the text and the labels as tags.
  A text that is too long is cut, and the human sees it.
- The text of an issue comes from other people.
  The card tells the agent that it is external content.
- The card is a copy.
  A later change of the issue does not change it.
  The same issue cannot make two cards in a project.
- Kartaro does not close the issue.
  The server does it when the request merges into the default branch.

## 27. First commit of a folder

`crates/core/src/first_commit.rs` has the rules (P-106).
The dialog of a new project uses them.

- `folder_state` gives `NoRepository`, `NoCommits` or `Ready`.
  A subfolder of a repository with commits is `Ready`.
  When git is not installed, the error is `git is not installed; install git and try again`.
- `preview` gives the root that gets the commit, its files and the alerts.
  It obeys `.gitignore`.
  It does not make `.git` and does not change the index.
  In a repository with no commits, the root is the root of the repository and the list also has the files of the index.
- `start` gets the list that the user confirmed.
  It runs `git init` when there is no repository, and makes the commit `Initial commit`.
  With no files, the commit is empty.
  A file of the index is committed as the index has it.
- `preview` and `start` fail and change nothing when: the repository has commits; the root is the home of the user or the root of a disk (real paths); another repository is in the folder and `.gitignore` does not ignore it.
  The error gives the path of the inner repository.
- `start` also fails with no change when git has no name or email of the user, or when the list of files is not the confirmed list.
- When the commit fails after `git init`, nothing is deleted.
  The folder is then `NoCommits`, and the user can try again.
- Alerts do not stop the commit: a possible secret (`.env`, `.env.*` but not `.env.example`, `.env.sample` and `.env.template`, `*.pem`, `*.key`, `id_rsa`, `id_ed25519`), a file larger than 10 MB, and one alert with the number of files for each `node_modules` or `target` folder.
  The files in these folders get no other alert.

## 28. Sandbox of a project

- A project has a sandbox choice, off by default (A-38).
  Only a human changes it and its path lists.
  No MCP tool changes them.
- With the choice on, the sandbox is for each agent that Kartaro starts in the project: workflow, "Run agent", plans, schedules, conversations, reviewer and "Continue", in all the run modes (A-39).
  A terminal that the human opens as a shell is not in it.
  The check command and the setup command also run in a sandbox (rule 17).
- Each start reads the choice.
  A change applies to the next start.
  An agent that runs does not change.
- When the sandbox cannot start (for example no `bwrap`, or Windows), the agent does not start.
  The run fails with the reason, or the GUI shows it.
- The agent cannot read or change the data folder of Kartaro, except the worktree of its run (M-43).
  It reads the attachments of the cards of its project through copies that the MCP server gives.
  The `kartaro` commands do not work in the sandbox: the agent uses the MCP tools.
- The MCP server of an agent in the sandbox is limited to the project of the agent (M-42).
  Each read and write of another project fails with `this agent can only use the project <key>`.
  An agent with no sandbox and the other connections keep their access.
- "Skip permissions" does not depend on the sandbox.
  On macOS, Codex uses its own sandbox with the rules of the project (A-45).
  There, the sandbox stays on with "Skip permissions", and Codex does not ask for approval, also without it.
- The human can add writable folders and hidden paths.
  A path is absolute or starts with `~`, and has no `..`.
- A writable folder cannot be `/`, the home or a folder above the home, also through a link.
- The default secrets are hidden (`sandbox::SECRETS`).
  The human can allow one, for example `~/.ssh` for a push.
  Kartaro keeps this exception.
  To hide the secret again removes it.
- The human can block programs (A-44).
  An entry is a path, or one name with no spaces.
  Each start searches a name in all the folders of `PATH`.
  The agent cannot read or run the files that it finds.
  A program that does not exist at the start is not blocked.
