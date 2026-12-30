# Plan with an agent: progress

Index: [agents.md](../agents.md).

## Plan with an agent: progress

- **Page "Plans"** (`list.rs`, P-38): the sidebar of a project has "Board", "Plans", "Conversations", "Team", "Schedules" and "Costs" (G-159).
  The list has the drafts, the plans in progress and the finished plans.
  Each row, also of a draft or a failed plan, shows the number of the plan (`#14`) before the goal.
  It is the number that the agents use.
  The count is the number of plans that are not finished and not archived.
  `Esc` goes back one level.
  The row of an approved plan has a button "Archive plan" (G-150, P-82).
  It opens the dialog "Archive plan #14?" with the number of open cards and of cards in Done that go to Archived, a warning when cards are open (and one more sentence when a card is in Doing), and "Unarchive" brings back the plan, but not the status of the cards.
  The archived plans are in a last section "Archived", with its count.
  It is closed at the start, a click on its title opens it, and Kartaro does not save this state.
  The row of an archived plan has "Unarchive plan", with no dialog.
  Drafts and failed plans have no archive button.
  A field "Search plans…" at the top finds the plans of the project, also the archived ones (G-151).
  `#14` finds only the plan 14.
  Else each word must be in the number, the goal, the decisions or a card title; the case does not matter.
  The sections keep only the plans that match.
  While the field has text, the section "Archived" is open.
  With no result, the list shows "No plans match".
  `Esc` in the field first clears it.
  The text stays when you open a plan and go back, and becomes empty when the project changes.
  A project with no plans has no field.
  A selector "List | Timeline" is beside the field (G-186).
  "List" is the default, and Kartaro keeps the selection only while it runs.
  The selector does not show for a project with no plans.
- **Timeline of all the plans** (`roadmap.rs`, G-186): the chart of the timeline of a plan, with the full width.
  One row for each approved plan with a card that started, also an archived plan, which is faint.
  Drafts are not on it.
  The latest start is first.
  A row has the number and the first line of the goal.
  Its bar has one color and goes from the first start of its cards to the milestone of the plan, or to "Now" while a phase is open, else to the end of the last phase.
  A diamond shows the milestone.
  The arrow of a row shows or hides its cards, the newest first as in the chart of one plan but with no groups by stage (G-188), with the rows of the chart of one plan.
  All the plans are closed at the start.
  A click on a plan opens its progress page, and `Esc` there comes back to the chart.
  A click on a card opens the card.
  The field filters the chart as it filters the list ("No plans match").
  With no started plan, a text says that the chart shows when the first card of a plan starts.
- **Progress** (`progress.rs`, P-38): a plan with cards shows its number (`#14`) and goal, its progress, its decisions, the cards that need you and the stages with the real cards: status, agent, time in the status and why a card does not move.
  Only a card in Backlog or Todo shows the cards and plans that it waits for.
  A click opens the card.
  The page opens after "Create cards" too.
  The goal shows at most 2 lines (G-d20261229).
  "Show details" opens the full goal and the decisions for all the cards, in an area with its own scroll.
  The details are closed each time a plan opens.
  The row below the goal has the badges, the branch and the buttons.
  A plan with one agent has the badge "Same agent".
  The row has "Archive" or "Unarchive", as in the list.
  After an archive, the list shows.
  An archived plan keeps "Merge" when its branch can merge.
  It gets no new card: "Ask the agent to fix" shows the error `plan <n> is archived`.
  An archived plan has the badge "Archived" in place of "Finished", also when you open it from the tab "Costs".
  A plan with a shared branch (P-149, P-152) shows its branch in this row.
  A card of this plan in Review with a branch goes to the merge queue when you approve it.
  It uses the plan branch as the target and a merge commit (P-149, P-152).
  The merge and pull request dialogs do not open for this card.
  The toast shows the destination branch.
  While the branch exists, the page has "Update from base" (P-153).
  A plan with a target branch (P-d20261230) shows "Target: <branch>", and the button is "Update from target".
  It merges the base branch into the plan branch on a background thread.
  On success, a notice shows the two branches.
  On conflict, an error lists the conflict files.
  When all cards are done, the page has "Merge" when the branch can merge.
  "Merge" opens the merge dialog (P-73).
  Otherwise the page shows the reason from Service, for example that the code of a card is not in the plan branch.
  After a conflict or a failed check, "Ask the agent to fix" creates a card in the plan.
  The dialog has no "Approve without merge" and no "Add to queue" for a plan.
  A plan that can revert has "Revert plan…" (P-94, G-166).
  It opens the [revert dialog](../task-dialog/other.md#revert-dialog-p-77).
  The top also shows the final review (P-154): its state, and "Review card · `<reference>`" when the review card exists, which opens the card.
  When the reviewers asked for changes at the round limit or the final review failed, the text says that the plan waits for you.
  You can change the final reviewers on this page while the final review has not started.
  The merge and pull request dialogs of a plan show a warning when the final review is not approved; the human can continue anyway.
- **Stages | Timeline | Graph** (G-185, G-198): a selector between the top and the cards of the progress page.
  "Stages" is the default each time a plan opens.
  The top and "Needs you" do not change.
- **Timeline** (`timeline.rs`, P-129): one row for each card, in groups by stage.
  The newest is at the top (G-188): the last stage is first, its title is above its cards, and in a stage the latest first start is first.
  The cards that did not start are above the others of their stage.
  Cards with the same start, and cards with no start, have the reverse order of the draft.
  A deleted card has no row.
  The axis has the local time, and its step (minutes, hours, days, weeks or more) comes from the period.
  The scale of the chart is in "Scale" below.
  A bar has one color for each phase (Doing, Awaiting human, Review), with a minimum width of 2 px.
  The tooltip of a bar has the phase, the start, the end and the duration.
  "✓" shows where a card was done, and a diamond the milestone of a stage.
  A line "Now" shows while a phase is open.
  A card that did not start has its status and no bar.
  A card that was archived with no delivery is faint.
  A click on a row opens the card.
  The chart component does not know the plans.
  Kartaro reads the timelines only while the tab "Plans" is open.
- **Graph** (`graph.rs`, G-198, G-199): the cards of a plan in columns and rows, with a curved line from the card that another card waits for.
  A card is one column after the last card that it waits for (G-198).
  Lines start at the right middle of the origin and end at the left middle of the destination.
  A line is green when the origin is finished, else gray.
  The graph scrolls in both axes.
  A node shows its status, number and agent mark, its title on one line with the full title in a tooltip, and one line below: what needs you, else what blocks it, else its agent, status and age.
  A click on a node opens the card.
  When the pointer is on a node, its full chain of dependencies before and after is in focus and the rest of the graph is faint; the background of a faint node stays opaque.
  The highlight clears when the pointer leaves the node and when the view changes.
  The graph component does not know the plans.
- **Scale** (G-187): the buttons "Fit | Hour | Day | Week" are at the right of the legend of both charts.
  "Fit" is the default: the period fits the width.
  "Hour", "Day" and "Week" give one hour 60 px, one day 120 px and one week 140 px, and the marks of the axis follow the width.
  When the chart is wider than its area, it scrolls horizontally (scrollbar, horizontal wheel or `Shift` and wheel).
  The labels stay, and the axis moves with the bars.
  When you change the scale, or open a plan, the chart goes to the end of the period.
  A narrower chart is at the left.
  Each of the two charts keeps its scale only while Kartaro runs.
  Only the marks of the visible part become elements.
- **A plan that failed** shows its reason with "Discard" (it asks first, G-162) and "Continue" and "Start over", or "Try again" when the agent cannot continue (P-39).

Keys: the arrows select a card, `Space` changes its checkbox, `Enter` opens the fields, `Esc` closes the fields, then the page.
