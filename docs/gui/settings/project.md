# Settings of a project

Index: [settings.md](../settings.md).

### Settings: project

- **Sidebar**: the saved filters (G-85) and the project groups (G-93).
  Each line has "Move up", "Move down", "Change…" or "Rename…" and "Delete", which asks first (G-162).
  A deleted group does not delete its projects.
  "New group…" adds a group.
  A dialog that this page opens goes back to Settings when you save.
- **Project** (this page and the pages Budget, Git server, Sandbox, Memory, Team, Workflow and Columns are in "Project settings" in the sidebar, not in "Settings", G-159):
  - **Look**: the Name field with "Save" (changes the name only; the key does not change), the Icon picker ("Letter" plus 12 icons; a click saves the icon in `projects.icon`, G-59) and the color swatches ("From key" plus 8 colors, G-62).
  - **Sidebar**: "Place in the project switcher": Pinned, No group or a group (G-93).
  - **Agents**:
    - the "Pause agents" switch (P-14: `next_task` gives no task of the project).
    - the "Agents can finish" switch.
    - the "WIP limit for Doing" number with "Save" (0 = no limit, P-17).
    - the "Setup command" field with its time limit in seconds (P-64).
    - the "Check command" field with the time limit in seconds and "Save" (empty command = no check, P-29).
    - the "Instructions" text with "Save" (P-69): it goes in the prompts at `{project_instructions}`; empty = no instructions, maximum 8 KiB.
    An error keeps the typed text in the field.
  - **Repositories**: the linked repositories and "Link repository folder…".
  - **Archive and delete**: "Archive" (the project leaves the project switcher and the lists; the tasks stay) and "Delete project…", which opens the delete dialog of G-93 (type the key to confirm; the tasks go away too).
- **Budget** (project settings, G-124, `settings/budget.rs`): the cost and the tokens of a card and of a day (P-55), and the time of an agent (P-57).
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
  In **Limits**, use **Escalation agent** to select a CLI, model and effort.
  Select **None: off** to turn escalation off.
  When an agent is selected, set **Requests for changes** (1 to 20, default 2).
  After that many requests, the agent starts work on the card in a new conversation.
  The page warns if the number is greater than **Review rounds**.
  The card stops before the agent can start.
- **Team** (project settings, P-136, `settings/team.rs`; [rule 30](../../business-rules/projects.md)): the active members with the name, "when to use", the CLI, the model and the effort, and a line "Reserve: …" for a member with a reserve agent (P-145).
  With no member, a text tells what a team is and that it is optional.
  "New member" and "Edit" open a form on the page: name, "when to use", the fields of the agent (P-44), the same fields for "Reserve agent" ("None: use the one of the project" by default) and the guideline, with a line that tells that changes apply to the next new conversations.
  An error of the core shows in the form, and the text stays.
  A form with a change asks before it closes (G-171).
  "Archive" first shows the uses of the member (cards, workflow rules, "Agents by card", reviewers, schedules).
  With a card in the list, it also says that a card with the member as reviewer ignores the member until the restore (P-142).
  "Archived (n)" is closed at the start and has "Restore".
  The page reads the team again when another window or a member changes it.
- **Memory of a member** (P-137, `settings/team_memory.rs`): "Memory" on a member opens its notes on the page, each with the author and the age, and the space in use of 8 KiB.
  The human adds, changes and deletes notes.
  "History" is closed at the start and shows each change: who, when, the action, the old text and the new text.
  "Copy old text" copies the old text; there is no undo.
  The memory of an archived member is read only.
  A new read keeps the text in the fields; if the member changes the note in edit mode, the editor tells that "Save" replaces the new text; if the member deletes it, the text can become a new note.
  A text that is not saved asks before it is lost (G-171).
  The notes are not in "Waiting for me" and give no notification.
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
