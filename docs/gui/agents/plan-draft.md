# Plan with an agent: the draft

Index: [agents.md](../agents.md).

## Plan with an agent (P-35, G-113)

**Review by an agent** ([rules](../../business-rules/code/plan-review.md)). The goal dialog has "Review the draft with an agent", the reviewer and the rounds.
On the page of the draft (`review.rs`, G-d20261230-14):

- One line above the stages shows the state: the round, the verdict with "See the review", or the reason of a stop.
  During a round it has what the agent does, its time, its last step, "Follow" and "Stop review" (G-d20261230-16).
- "Follow" and "Review draft" open the tab "Review". Its part "Now" has the last 12 steps of the agent and "Open the conversation".
  An agent with no ACP shows no steps. A round that waits for a usage limit shows the time of its next start.
- A question of the planner or of the reviewer shows its form above that line (P-d20261230-12).
  "Waiting for me" shows the plan with "The reviewer asks a question." or "The planner asks a question.".
- The tab "Review" has the reviewer, "Review draft", the verdict, the comments, the replies of the planner and the earlier reviews.
  "Review draft" is also in the footer. It starts the rounds between the reviewer and the planner (P-d20261230-13).
- A card with a comment has the badge "Reviewer". The tab "Card" shows the comment.
  Both show only for the draft that the reviewer read.
- Each comment of the last review has a check box, on at the start. "Send to the planner (N)" sends the selected comments (G-d20261230-17).
  The planner starts at once. Your comments and changes go with them. "Ask for changes" sends only yours.
  The boxes do not show during a review, for a removed card, for an older draft or for a comment that the planner has.

`crates/gui/src/app/plan/`.
"Plan with agent…" is in the menu of a project, in the header as "Plan with agent" (G-157), in the palette and in the Todo column of a project with no cards.
The project needs a linked folder.
The dialog (`goal.rs`) asks for the goal and the agent, which can be a member of the team.

The page of the plan (`page.rs`) takes the place of the board.
The page of a draft shows the number of the plan (`#14`) before the goal.
It opens when the plan starts, from "Waiting for me", and from the terminal of the agent in the sidebar.
The plan is in the count of "Waiting for me" until you create the cards or discard the plan.

- **While the agent makes the plan**: the goal and the terminal.
  The agent can ask you questions there.
- **Stages** (`stages.rs`): one column for each stage.
  A card is one stage after the last card that it waits for.
  The cards of a stage *can* run at the same time; the workflow of the project has the real limit.
  A card shows its number, title, priority, tags and number of steps.
  The badges are "New" and "Changed" (by the agent, in the last draft), "Edited" and "Yours" (by you).
  The selected card shows its neighbors with a border and "Needed first" or "Waits for it".
- **Stages | Graph** (G-198, G-199): a selector above the stages of a draft.
  "Stages" is the default each time a plan opens, and Kartaro does not save the selection.
  The panel shows in both views.
  The selector does not show while the agent makes the plan or when the plan failed.
  "Graph" shows the cards of `PlanPage.draft` with `PlanGraph::from_draft`, so a change of the dependencies shows at once.
  A node has the number of the card and "New" or "Changed", the title on one line ("No title" when empty), and its member and priority.
  The selected node has the border of the accent color.
  A card left out (`skip`) has a faint node, a title with a line through it and no lines.
  All lines are gray.
  A click selects the card and opens the "Card" tab, as in "Stages".
  The arrows select a node and scroll to it.
  The checkbox and "Add a card" show only in "Stages".
  A draft with no cards shows "The plan has no cards." in "Graph".
- **Estimate** (G-c147): the draft shows the cost and token ranges for the selected cards.
  The ranges change when you change the selection.
  A range does not show if the project has too little usage data for it.
- **Checkbox of a card**: a card with no check is not created.
  A note tells which cards do not wait for it any more.
- **Panel** (`panel.rs`): "Card" shows the card as text, "Edit" opens the fields, and "…" moves or removes the card.
  It also has the comment for the agent and what the agent changed.
  "Plan" has the whole goal, the decisions for all the cards (P-37), the comment on the whole plan and the cards that the last draft removed.
  "Review" has the review by an agent.
  "Options" (`options.rs`, G-d20261230-15) has all the options of the creation.
  The footer shows them in one line, and a click on it opens the tab.
  "Agent" has the terminal or the conversation of the planner, also when the conversation ended.
- **Members** (P-139): in a project with a team, a card of the draft shows its member, and "Card" has the line "Member".
  The fields of the card have a selector with the active members and "No member" (the workflow decides).
  A change is an edit of the human.
  A card whose member is archived shows "No member", and the panel tells the name.
  With a member on a card, the tooltip of "Same agent for all the cards" tells that each member continues its own conversation.
- **Reviewers** (P-144, G-192): "Card" has the section "Reviewers" below "Member", also in a project with no team.
  The reading view has the value: "Project default" with the names, the names, or "No reviewer".
  The fields have the [picker of the task dialog](../task-dialog.md) and, with more than one card, "Apply to all cards".
  It copies the choice of this card to all the cards that are not left out, and changes no other field.
  The same warnings as in the task dialog show, with the member of the card as the author (without one, the member that the workflow gives).
  A line also tells when a chosen reviewer does not exist anymore.
  "What the agent changed" has the line "Reviewers …" for a card with its own choice.
  With more than 8 reviewers on a card, the draft does not save and Kartaro creates no cards.
  The error tells the number of the card.
- **Save**: each change saves itself after 500 ms, and when the page closes or Kartaro quits.
  An error keeps the text on the screen.
- **Ask for changes**: sends one line to the terminal of the agent, or one message to its conversation (P-80) (the prompt "Changes to a plan", G-112).
  The agent reads your changes and comments with `get_plan`.
  The comment fields become empty, and the panel shows the text below "Sent to the agent" until the new draft.
  The button is off until you write or change something more.
  When the agent stopped, the button is "Ask again": Kartaro starts the agent again with the same request.
- **A new draft**: a note counts the new, changed and removed cards until "Got it".
  When you changed the draft after the request, your changes stay and "Use the new draft" replaces them.
- **Create**: "Create in" selects Todo or Backlog.
  "Same agent for all the cards" (P-72) starts with the value of the workflow.
  A note shows when the workflow can start agents for the cards of stage 1.
  "Final review" (P-154) is in the tab "Options" of the panel.
  It uses the [picker of the task dialog](../task-dialog.md) and starts with the project default.
  The field does not show for a plan with one agent or in a project with no worktrees.
  The choice is saved to the plan at once.
  The approval closes all terminals of the plan and removes them from the sidebar.
  The use of the planner then enters the cost of the plan (P-76).
- **Budget** (G-c147): the fields "Cost limit ($)" and "Token limit" are optional and are in the tab "Options" of the panel.
  A value that is not valid opens the tab, shows an error and creates no cards.
  Enter dollars or tokens, for example `0.25` or `250k`.
  On the page of the approved plan, compare known use with each limit.
  Select "Change budget" to change the limits.
  Clear a field to remove its limit.
  At either limit, no new automatic run starts.
  Runs at work continue.
  Waiting cards show the reason.
- **Change** (`change.rs`, G-c150): the progress page of an approved plan has a section "Change the plan".
  "Ask for changes…" opens a dialog for the request text.
  While the agent writes the proposal, the section shows that the agent prepares the change and your text.
  If the agent stops without a proposal, the section shows the error and "Try again" sends the same request.
  A pending proposal shows its author and reason, then the new cards, the removed cards and the changed cards.
  A changed card shows its reference and title, then a difference with only the changed lines.
  A long proposal scrolls above its two buttons, which stay in view (G-d20261229). It has a scrollbar and a shade at the bottom while there is more.
  "Approve all changes" and "Refuse…" open dialogs for a comment.
  The approval starts with the text "Approved.".
  If the approval does not pass, for example when a card already started, the section keeps the card reference and the reason from Service, with no toast. When a changed or removed card already has work, "Approve all changes" is disabled and a line tells why.
  After a refusal, the section shows your comment, and the next request sends it with your text.
  The section does not show for an archived plan.
  A card that a pending proposal changes or removes waits: its tooltip on the board and its line on the progress page say "Waits for approval of a change to plan #N" with the reason.
  In "Waiting for me", a pending proposal has the item "A change to plan #N waits for you" and an "Open" button.
  The GUI sends the notification `plan_change` for a new proposal.
  The external alerts already have the type "Plan change" in Settings → Integrations.
- **Target** (`target.rs`, P-d20261230): a menu in the tab "Options" of a draft, only in a project with worktrees.
  It has the base branch of the project (the default), the local branches and "New branch…".
  "New branch…" opens a dialog for the name. "Create cards" makes that branch. The choice is saved at once.
- **Waits for** (`waits.rs`, P-85, G-153): a menu in the tab "Options" of a draft and in the top row of the progress page.
  It selects the plans of the project that must finish first.
  It has the plans that are not finished and the selected plans.
  Each click saves.
  In a draft, the note then says "The cards start after plan #14." The menu does not show for a finished or archived plan.
  The row of a plan in the list has the badge "Waits for #14" while the other plan is open.
