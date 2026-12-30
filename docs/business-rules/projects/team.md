# Team of a project

Index: [projects.md](../projects.md).

## 30. Team of a project

The team is a list of members.
A member is a preset of an agent of one project (P-130).
A saved choice of an agent can name a member ("A member as the choice" in [workflow.md](../workflow.md), P-132).
`crates/core/src/service_team.rs` and `service_team_memory.rs` have the rules.

- A member has a name, the text "when to use", an agent, a model, an effort, a profile and a guideline.
  It can also have a reserve agent with its own model, effort and profile (P-145, [workflow.md](../workflow.md)).
  The core removes the spaces at the ends of the texts.
- Only the human creates, changes, archives and restores a member.
  All can read the team.
- An archived member stays in the database.
  It shows only in the list of the archived members.
  The human can restore it.
- The name of an archived member is free: an active member can use it.
  Then the restore fails.
- Each write records the event `project.team`.
- A saved choice refuses a member of another project and an archived member.
- `member_uses(id)` gives the open cards (with the member as agent or as reviewer of the card), the rules, the rows of "Agents by card", the reviewers and the schedules that use a member.
- The archive of a member removes all its uses in the same transaction.
  A card goes back to the choice of the workflow, also a `done` or `archived` card, so a card that opens again never has an archived member.
  A rule, a reviewer and a schedule get the default agent.
  A row of "Agents by card" goes away.
  The runs keep the member.
  A restore does not bring the uses back.
  The exception is the choice of reviewers of a card (P-142): it keeps the ID, the card ignores the archived member, and a restore brings the member back as reviewer.
- A connection with a limit of one project (M-42) reads only the team of its project.

| Cause | Error text |
|---|---|
| The name is empty | `the name is empty` |
| The name is too long | `a name has at most 40 characters` |
| The text "when to use" is too long | `"when to use" has at most 200 characters` |
| The guideline is larger than 8 KiB | `a guideline has at most 8 KiB` |
| No agent | `select an agent` |
| The model, the effort or the profile is not valid | `'…' is not a model name` (`an effort`, `an agent profile`) |
| An active member of the project has the name, in any case of the letters | `the team has an active member with the name '…'` |
| An agent writes | `only the human can change the team` |
| The member does not exist | `this member does not exist anymore` |
| A choice has a member of another project | `… is a member of another project` |
| A choice has an archived member | `the member is archived; restore it first` |
| The reserve agent is a member | `the reserve agent cannot be a member of the team` |

### Memory of a member

Each member has its own list of notes, apart from the memory of the project (P-131).

- The human writes in the list of each member.
  An agent writes only for the member that it speaks as.
  It adds, changes and deletes all the notes of that list, also the notes of the human, with no approval.
- A write for one member refuses a note of another member.
- An archived member keeps the notes and takes no write.
  All can read them.
- Each write adds one line to the history of the member, with the actor, the action, the old text and the new text, and records the event `project.team`.
  The history shows the newest line first.
- The limits are the ones of the memory of a project (rule 22): 1000 characters for one note, 8 KiB for all the notes of the member, and no two notes with the same text.

| Cause | Error text |
|---|---|
| The text is empty, too long or a copy, or the memory is full | The texts of rule 22 |
| The member is archived | `the member is archived; restore it first` |
| The note is of another member | `this note is of another member` |
| The note does not exist | `this note does not exist anymore` |

### Work and cost of a member

`service_team_work.rs` reads the work and the cost. All can read them, also for an archived member.

- The work of a member is its runs, its "Run agent", its plans, its schedules and its conversations.
  Each work shows one time: a conversation of a run or of a schedule is not a second work.
- A run in the queue and a run that waits for the human are current work.
  A conversation that waits for a message is recent work, and a closed one does not show.
- A schedule that creates a card is not work of the member, and a start that Kartaro skipped is not either.
- The cost is the sum of all the conversations of the member in the time range.
- The quality uses the rule of the costs of a project (P-66): a card belongs to the member of the last run before the approval that is not a review.
  A card counts one time for a member, also with two models.
