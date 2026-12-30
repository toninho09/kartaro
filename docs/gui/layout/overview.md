# Overview of all the projects

Index: [layout.md](../layout.md).

`crates/gui/src/app/overview.rs`. The data comes from `Service::overview` and `Service::overview_events` (G-d20261229-3).

![The overview of all the projects](../../images/overview-dark.png)

"Overview" is the first page of "All projects". From the top, it has:

- The digest "While you were away" ([look.md](look.md)).
- **Totals**: the projects that need you, the agents at work (the number of the sidebar), and two charts for each day: the cards done and the cost of the agents.
  "7 days" and "30 days" set the time of all the charts and of the activity.
- **Cards**: one for each project that is not archived, in two columns.
  Each card goes to the column with the fewest rows.
- **Activity**, at the right: the finished cards, the approved plans and the failed runs of all the projects, newest first, 40 at most.
  The list has a maximum height and its own scroll.
  A click opens the card, the progress page of the plan or, for a schedule with no card, "Agents" of the project.

A narrow window has one column, and the activity is below the cards. The page has no search box.

## The card of a project

The projects that need you come first and have an orange strip. Then come the projects with agents, then the others.
In each group, the projects have the order of the project switcher.

- **Header**: the name, "Paused", the cards in Todo and in Doing, and the age of the last activity.
  A click opens the project with its last page (G-195). A right click opens its menu.
  The pills "waiting", "to review" and "failed" open "Waiting for me", "To review" and "Agents" of that project.
- **For you**: the title of each item that waits, with its buttons.
  - A question: "Answer" opens the answer form in the card.
  - A failed run, or an agent that waits: the buttons of the page "Agents".
  - A draft of a plan, a change to a plan, a note for the memory or a terminal that rang the bell: "Open".
  - A card in Review: "Request changes" and "Approve", as in "To review". An expanded card shows 20 at most.
- **Agents at work**: the card, the time and the last output line of each agent. The agents that wait for a slot are last.
- **Plans**: 3 open plans at most, with a bar and the finished cards. A click opens the progress page.
- **Charts**: the cards done and the cost of each day.

"For you" and "Agents at work" show 4 rows each. "Show N more" expands the card.
The terminals that wait and have no project are in a card "No project", before the others.
