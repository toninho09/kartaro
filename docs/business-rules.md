# Business rules

All rules are in `crates/core/src/service.rs` and `service_*.rs`.
The GUI and the MCP server do not check rules.
An actor is `Actor::Human` or `Actor::Agent(name)`.
The agent name is the MCP `clientInfo.name` (for example `claude-code`).
`Actor::agent(name)` validates the name.
It removes the spaces at the ends and keeps the case.
The name has 1 to 64 bytes of
letters, digits, `.`, `_` or `-`.
`human` is the name of the human, in any case: an agent cannot use it.
Each write of `Service` checks the name of the actor before the transaction.
The MCP server checks the name of the client
before each tool that needs it.

## Files

Each file of an area is an index: it names the topic files and their code. Read only the topic file that you need.

| File | Sections |
|---|---|
| [business-rules/tasks.md](business-rules/tasks.md) | 1. Claim (`next_task`), 2. Question (`ask_human`), 3. Answer (`answer`), 4. Finish, 5. Create, 6. Dependencies (`waits_on`), 7. Events, 9. Comments, 10. Task history, 11. Steps, 12. Lease (signal of the agent), 13. Work log, 14. WIP limit for doing, 15. Attachments, 18. Subtasks, Other rules |
| [business-rules/projects.md](business-rules/projects.md) | 8. Projects, 22. Memory of a project, 23. Schedules of a project, 24. Storage, 25. While you were away, 26. Git server of a project, 27. First commit of a folder, 28. Sandbox of a project, 29. External alerts, 30. Team of a project |
| [business-rules/workflow.md](business-rules/workflow.md) | 19. Workflow |
| [business-rules/code.md](business-rules/code.md) | 16. Code review, 17. Check command, 20. Merge of a card and pull requests, 21. Plan with an agent |
