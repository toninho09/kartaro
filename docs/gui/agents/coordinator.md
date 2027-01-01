# Autonomous mode: the coordinator

Index: [agents.md](../agents.md).
Code: `crates/gui/src/app/coordinator/`, `crates/core/src/service_coordinator.rs`, `crates/core/src/service_coordinator_wake.rs`, `crates/core/src/dispatch/coordinator.rs`.

The human talks to one agent, the coordinator.
It makes the team and the plans, approves them, answers the cards and follows the work.
The mode is off by default, and each project has its own options.
The architecture decision is [M-43](../../decisions/M-43.md).
The tools of the coordinator are in [mcp/coordinator.md](../../mcp/coordinator.md).

## Turn on and off

"Autonomous mode" is in Workflow, in the project settings.
The switch opens the dialog "Turn on the autonomous mode", which shows all the options and what changes in the project:

- the worktrees and the preset "Automatic";
- the review of the plan drafts, with 3 rounds;
- the day budget, which the dialog asks for; an empty field is no limit;
- the pause: a paused project resumes, and the dialog tells it.

"Turn on" saves all in one transaction, and the dispatcher starts the conversation.
The mode needs a linked folder with git and a CLI with an ACP command.
When the sandbox is off, the dialog shows a warning: an agent that runs commands can use the CLI of Kartaro as the human, and pass the limits of the mode.
When the workflow changes later and a requirement is missing, the options show a warning, and the coordinator cannot approve a plan.

"Turn off" removes only the authority of the coordinator, at once.
The cards continue with the workflow, and the conversation stays.

## Options

| Option | Default | Other values |
|---|---|---|
| Permitted models | the models of the workflow and the team | CLI, model and effort |
| Reserve agent | none | one of the permitted models |
| Approve a plan | after the reviewer approves | alone; always the human |
| Change an approved plan | its own go to the reviewer | decides all; always the human |
| Answer the cards | a new business rule goes to the human | answers all; always the human |
| Change the team | creates and edits members | full control; only suggests |
| Merge into the base branch without you | off | on |
| New starts of a stopped card | 2 | 0 to 20 |
| Start work from the Backlog | off | on |
| Write the memory of the project | on | off: it suggests notes |
| New context at | 70% | 0 to 95%; 0 = off |

## Authority

- Only the present conversation of the project has the authority, and only while the mode is on.
  Kartaro gives the number of the conversation, never the agent.
- The coordinator is an agent in the history, never the human.
  Each decision has a reason and is in the tab "Decisions".
- The human keeps: the budgets, the sandbox, the permissions, the permitted models, the workflow, the push, the pull requests, the reverts, the deletes and the archive of plans.
- **Plan**: it approves only a plan of its own conversation, at the revision that it read, with no open question.
  With the default, the last review of that revision must have the verdict `approve`.
  A new revision of a draft that the reviewer approved goes to the reviewer again, from round 1.
  When the rounds end with `changes`, the human decides, also for a later revision.
- **Proposal**: the reviewer of the drafts decides a proposal of the coordinator: `approve` applies it, `changes` refuses it.
  After as many refused proposals as review rounds, the next one waits for the human.
- **Permitted models**: the list applies to each member that the coordinator makes, changes, puts in a plan that it approves, or gives a card.
  It also applies to the reserve agent of a member.
  Each row permits one effort, and a row with no effort permits all.
  The same model can have many rows.
  An empty model, an agent profile and an effort that is not in the list are errors.
  The rules of the workflow and the reviewers of the project do not use the list.
- **Team**: it does not archive a member that the human made, except with full control.
  With "only suggests", the human confirms each change in the conversation.
- **Card**: `retry` and `fresh` start the count of the runs and of the review rounds again.
  The budget of the card and the number of new starts count from the last move of the human.
- **Merge**: with the option off, a plan and a card with no plan wait for the human.
  They show "Waits for your merge".
  Kartaro saves this at the approval of the plan and at the creation of the card, so it stays after the mode goes off.
  The cards of a plan still merge into the branch of the plan.

## What wakes the coordinator

The dispatcher sends one message, "Message of Kartaro", for the events of the last 10 seconds.
It continues a conversation that ended.
The events are: a question of a card, a card that stopped, a merge that failed, a proposal for a plan, the answer to its own proposal, a draft that is ready or failed, and a plan that is finished, after its final review.

- An option that gives a decision to the human also removes its event.
- The texts of other agents are between `<data>` and `</data>`.
- Kartaro wakes nothing while the project is paused, over its day budget or at the usage limit of the coordinator.
  The human then gets the usual notifications.
  The conversation shows a note while the project is paused, with the button "Resume", and while it is over its day budget.
- **Escalation**: while the coordinator works on an event, the human gets no notification.
  When its turn ends and the event is still open, the human gets it.
  "Waiting for me" shows the card all the time, and the human can always answer first.
- **Events that wait**: the bar of the conversation shows "N events wait" for the events that the coordinator did not get.
  Its tooltip has their list, and the item "Coordinator" of the sidebar has their count.
  No event is lost: the next message, or the first message of a new conversation, has all of them.

## Memory and new context

The coordinator writes notes: the goals, the decisions and the next step.
A note has at most 1000 characters, and all the notes 8 KiB.
The human can add, change and delete them in the tab "Memory".

The first message of each conversation has the prompt "Coordinator" (Settings → Prompts), the options, the instructions and the memory of the project, the notes, the open plans, the open events, the last 20 decisions and the last 3 messages of the human.

When the human changes an option, the open conversation gets all the options one time, before its next message.

A new conversation starts:

- when the context is above the limit: Kartaro first asks for the notes.
  The first turn of a conversation does not count, because the next conversation would also be full;
- when the human clicks "New context";
- when the conversation fails, after a wait.
  The section [After a failure](#after-a-failure) gives the waits.

The new conversation gets the open plans, and the old one loses its authority.
The human can continue an old conversation, and its agent can start a plan there.
When that plan gets its first draft or fails, it goes to the conversation in use, which then gets its review, its decision and its events.
At a usage limit, the reserve agent continues in a new conversation.
With no reserve, or when the reserve is also at its limit, the coordinator waits for the reset.
The next new conversation uses the main agent again.

With the option "Keep the same conversation", only the human starts a new conversation.
It is off by default.
After a failure or a usage limit, the coordinator waits and continues in the same conversation, with the events that it did not finish.
The reserve agent and the context limit then have no effect.

Each turn counts in the day budget of its own day.

## After a failure

1. The events that the coordinator did not finish wait again.
2. The coordinator waits 30 seconds after the first failure, 2 minutes after the second and 10 minutes after the third.
3. Then it continues in a new conversation, or in the same one with "Keep the same conversation".
4. After the fourth failure one after the other, it stops and the human gets an alert.

- A turn that works sets the count to 0. A usage limit is not a failure, and also sets it to 0.
- During the wait, the human gets no notification for the events. When the coordinator stops, the human gets them.
- A message of the human that works during the wait, or after the stop, keeps the conversation.
- "Try again" continues at once in the same conversation, with the events. It is there during the wait and after the stop.
- "New context" starts a new conversation, also with the events.

## Screens

- **Header of a project**: the mark "Autonomous" opens the conversation.
- **Sidebar**: the item "Coordinator" above "Conversations" opens the conversation.
  It has a dot when an answer is not seen.
- **Conversations**: the section COORDINATOR is at the top.
  The conversation has the tabs "Conversation", "Memory" and "Decisions", and the buttons "New context" and "Turn off".
  The conversation in use has no "Delete…", in the menu and in the header.
- `--open coordinator`, `coordinator-memory`, `coordinator-decisions` and `coordinator-start` show these screens in a screenshot.
