# Merge of two branches with a card

Index: [code.md](../code.md).

A merge card asks an agent to merge one branch, the source, into another branch, the target (P-d20261231).
`Service::create_merge_card` makes the card.
The table `merge_cards` keeps the source, the target and the choice to delete the source.

## Create the card

Only a human can create a merge card.
The card starts in `todo` with the title `Merge <source> into <target>`.
Its description has the steps for the agent.
The two branches are local branches: Kartaro does not fetch and does not push.

| Cause | Error |
|---|---|
| An agent | `agents cannot merge branches` |
| The project does not use worktrees | `a merge of branches needs worktrees; select Worktrees in the workflow of the project` |
| The same branch two times | `select two different branches` |
| A branch `kartaro/…` | `the branches kartaro/… are for the cards and the plans` |
| A branch that does not exist | `the branch <name> does not exist` |
| The target has all the commits of the source | `<target> already has all the code of <source>` |
| Delete the source, and it is the base branch | `<source> is the base branch of the project; keep it` |

## Work and merge

- The worktree of the card starts at the target, not at the base branch of the project.
  The diff, the conflict before the review and the automatic merge use the target too.
- The agent merges the source in the branch of the card, resolves the conflicts and runs the tests.
  Then the card has the usual checks and review.
- The merge of the card follows the project: a human approves it, or the reviewer agent in an automatic project (P-84).
- The card merges only into its target: `<id> merges only into <target>`.
- The card merges only with a merge commit: `<id> merges into <target> with a merge commit`.
  After a squash, git does not know that the target has the source.
- The merge does not change the last target of the project.

## Delete the source

The human selects it when they create the card.
The option "Delete the branch after the merge" of the project is only for the branches `kartaro/…`.

Kartaro tries one time, after the merge of the card.
With a pull request, it tries when the local target has the merge.
The source stays when it has a commit that is not in the target, or when a folder has it open.
Then the card gets a comment: ``Kartaro did not delete the branch `<source>`: <reason>.``
