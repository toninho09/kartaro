# Settings of a project

Index: [settings.md](../settings.md).

### Settings: project

The section "Plans" of Workflow has "Review the draft with an agent", the reviewer and the rounds (P-d20261230-11).

- **Sidebar**: the saved filters (G-85) and the project groups (G-93).
  Each line has "Move up", "Move down", "Change…" or "Rename…" and "Delete", which asks first (G-162).
  A deleted group does not delete its projects.
  "New group…" adds a group.
  A dialog that this page opens goes back to Settings when you save.
- **Project** (this page and the pages Budget, Git server, Sandbox, Memory, Workflow and Columns are in "Project settings" in the sidebar, not in "Settings", G-159):
  - **Look**: the Name field with "Save" (changes the name only; the key does not change), the Icon picker ("Letter" plus 12 icons; a click saves the icon in `projects.icon`, G-59) and the color swatches ("Auto", the color from the key, plus 8 colors, G-62).
  - **Sidebar**: "Place in the project switcher": Pinned, No group or a group (G-93).
  - **Agents**:
    - the "Pause agents" switch (P-14: `next_task` gives no task of the project).
    - the "Agents can finish" switch.
    - the "WIP limit for Doing" number with "Save" (0 = no limit, P-17).
    - the "Setup command" field with its time limit in seconds (P-64).
    - the "Check commands" list (P-c160, G-c163): one row for each command, with its time limit in seconds, "Move up", "Move down" and "Remove".
      "Add command" adds a row with the limit 300.
      The first row does not move up and the last row does not move down.
      "Mode" selects "Sequential" or "Parallel" (P-c165).
      "After a failure" selects "Stop" or "Run all" (P-c166).
      In parallel, all commands start together in the same folder, so they must not write the same files.
      "Save" sends the full list, the mode and the option for a failure in one call.
      An empty command is ignored; no commands = no check.
      A time limit that is not a number from 1 to 3600 shows the error text and saves nothing.
      The detection of unsaved changes includes the mode and the option for a failure.
    - the "Instructions" text with "Save" (P-69): it goes in the prompts at `{project_instructions}`; empty = no instructions, maximum 8 KiB.
    An error keeps the typed text in the field.
  - **Repositories**: the linked repositories and "Link repository folder…".
  - **Archive and delete**: "Archive" (the project leaves the project switcher and the lists; the tasks stay) and "Delete project…", which opens the delete dialog of G-93 (type the key to confirm; the tasks go away too).
- **Budget** (project settings, G-124, `settings/budget.rs`): the cost and the tokens of a card and of a day (P-55), and the time of an agent (P-57). Kartaro saves a field when you leave it; a toast says "Saved". The Name, the WIP limit and the Git server fields also show it.
  Type a value, then press `Enter` or leave the field: dollars with cents (`0.25` or `0,25`), tokens (`250k`, `1.5M`) and minutes.
  An empty field is no limit.
- **Git server** (project settings, G-163, `settings/server.rs`): the kind (GitHub or GitLab), the host and the path of the repository, with "Save and test the connection".
  "Approved code" selects "Local merge" or "Pull or merge request".
  With a request: the column of the card after it opens, what happens with a problem, the git remote, the name of the branch on the server, and the options draft, squash and delete the branch.
  See [rule 26](../../business-rules/projects/services.md#26-git-server-of-a-project).
- **Sandbox** (project settings, G-174, `settings/sandbox.rs`; [rule 28](../../business-rules/projects.md)): the switch "Run the agents in a sandbox", with a text that tells what the agent cannot do, and that the network stays open, the agent reads the rest of the home and it can change the other local branches.
  "Extra writable folders", "Hidden secrets" and "Blocked commands" (A-44) have the paths and the programs of the project, with "Add" (or `Enter`) and a button that removes a path.
  Each default secret has a switch: off lets the agents read it.
  The page tests the computer each time the project settings open: when the sandbox is not available, it shows the reason, and the switch cannot go on.
  It also warns when the project uses `agy`, `copilot` or `junie` (A-42), and when agents of the project work, that a change applies only to their next start.
- **Memory** (project settings, P-43): the suggestions of the agents with "Accept", "Edit" and "Discard", and the notes of the project.
  "Discard" and "Delete" ask first (G-162).
  See [rule 22](../../business-rules/projects/general.md#22-memory-of-a-project).
- **Workflow** (project settings, G-103, G-105): the rules that start agents when cards move ([rule 19](../../business-rules/workflow/rules.md#19-workflow)).
  See [Workflow](../agents/workflow.md#workflow).
  In **Limits**, "Worktrees" shows **Base branch**, **Merge method** ("Merge commit" or "Squash") and **Delete the branch after the merge** (P-d20261231-2).
  In **Limits**, use **Escalation agent** to select a CLI, model and effort.
  Select **None: off** to turn escalation off.
  When an agent is selected, set **Requests for changes** (1 to 20, default 2).
  After that many requests, the agent starts work on the card in a new conversation.
  The page warns if the number is greater than **Review rounds**.
  The card stops before the agent can start.
- **Members in Workflow** (P-138): the stages, the reviewers and "Agents by card" also offer the [members of the team](../agents/views.md#members-of-the-team-in-the-agent-fields-p-138).
  The reserve agent does not.
  A warning shows when a member can review their own work.
- **Columns** (project settings): one checkbox for each of the 7 statuses and up/down arrows for the visible columns.
  A checked column is visible; the list order is the board order.
  A board keeps at least one visible column: the checkbox of the last visible column is disabled.
  A hidden column shows as a thin strip on the board (G-30).
  Each change saves `[gui.columns]` in `config.toml` for the project.
  The full default order removes the project key.
- **Archived projects** (when a project is archived): each line shows the name and an "Unarchive" button.

![Settings](../../images/settings-light.png)
