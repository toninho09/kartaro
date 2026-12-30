# Kartaro documentation

This folder has the reference of Kartaro: the rules, the tools, the GUI, the data and the code. [README.md](../README.md) is the presentation of the project. This index guides the reader to the reference.

## Start here

| Document | Reader | Content |
|---|---|---|
| [README.md](../README.md) | All | The presentation: the team of agents on one board, the flows with screenshots (plan, workflow, review, costs, schedules, memory), the other features of the board, the agents that connect, and the first steps. The technical reference is in the documents below. |
| [guide.md](guide.md) | Users | The install (Homebrew, a release, from source). The main flows step by step: a project, an agent, a task, an answer, a review. A table of problems and fixes. |
| [mcp.md](mcp.md) | Agents and users | The MCP server: the tools, the questions, the code rounds, the plans, the reply format, real replies, the agent loop. |
| [search.md](search.md) | All | The search syntax of the GUI, the MCP and the CLI. |
| [cli.md](cli.md) | Users | The commands of the `kartaro` binary. |

## Reference

| Document | Content |
|---|---|
| [architecture.md](architecture.md) | The overview: crates, processes, IPC socket, write path, event feed, change detection, config file. The reference of each area is in `architecture/`. |
| [data-model.md](data-model.md) | SQLite schema, migrations, statuses, IDs, positions, events. |
| [business-rules.md](business-rules.md) | The business rules: the claim, the questions, the answers, the finish, the dependencies, the lease, the WIP limit, the attachments, the code review. Each rule with its error text. |
| [gui.md](gui.md) | Index of the files in `gui/`: board layout, themes, swimlanes, dialogs, Settings, task dialog, code panel, floating window, keyboard, palette, drag and drop, undo, Quick add, activity, notifications, sounds, menu bar and Dock. |
| [mcp.md](mcp.md) | The MCP server: the tools, the arguments, the replies, the errors. |
| [search.md](search.md) | Search syntax, autocomplete, examples. |
| [cli.md](cli.md) | Index of the files in `cli/`: commands of the `kartaro` binary, the options of `add`, the registration of the agents. |

## Decisions

| Document | Content |
|---|---|
| [decisions/](decisions/README.md) | The architecture decision records (ADRs), one file per ADR. The format, the statuses and the rules to create one: `decisions/README.md`. A local decision stays in a code comment with the reason; only architecture goes here. |

## For contributors

| Document | Content |
|---|---|
| `<module>/AGENTS.md` | The rules of one module. A module has this file only when it has rules of its own. |
| [development.md](development.md) | Toolchain, build profiles, checks, tests. How to add a migration or an MCP tool. Its files in `development/`: CI, releases, packages, screenshots, performance runs. |
| [windows-vm.md](windows-vm.md) | How to make a Windows 11 VM on Linux from zero, and how to test Kartaro in it. |
| [pending.md](pending.md) | The open work and the work that is not verified. |

## Which doc to change

Each fact has one owner doc. Write the full text only there. Another doc gives a link, not a copy.

| You change | Owner doc |
|---|---|
| A rule, a limit or an error text of `Service` | `business-rules.md` |
| What the human sees or does in the GUI | `gui/` |
| An argument or a reply of an MCP tool | `mcp/` |
| A command or an option of the CLI | `cli/` |
| A table, a column or a migration | `data-model/` |
| A process, the config file or the sandbox | `architecture/` |
| The reason for a local choice | a code comment with the reason, at the place of the choice |
| A choice that affects several modules, or is hard to revert | `decisions/`, as an ADR (ask the human first) |
| The steps that a user follows | `guide.md`, only when the steps change |

When you find a copy of a fact that you change, replace the copy with a link to the owner doc.

## Rules of the documentation

1. Write the docs in ASD-STE100 Simplified Technical English: short sentences, active voice, one meaning for each word.
2. When a doc states an architecture decision, cite the ADR of [decisions/](decisions/README.md) that covers it.
3. When you change a behaviour, update the doc of that area in the same change (rule 9 of `AGENTS.md`).
4. Write one sentence in each line. A line has at most 500 bytes (`make docs-check`).
5. Use a heading and a list for an item with a long text. Use a table only for short cells.
