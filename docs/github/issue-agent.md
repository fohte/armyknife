# GitHub Issues as local files

`a gh issue-agent` lets an AI agent inspect and edit an Issue locally, then review and push the change. The shared editor behavior is documented in [Human-in-the-loop reviews](../human-in-the-loop.md).

## Fetch and edit

Use `view` for a read-only view of an Issue and its comments. Use `pull` to save an Issue locally; the command prints the directory containing `issue.md` and the comment files.

```sh
a gh issue-agent pull 42 -R example-org/example-repo
```

Edit the local files, then use `diff` to compare them with GitHub. A normal pull protects local edits: if refreshing would overwrite changed Issue fields or comments, it stops. `pull --force` discards those local changes. New local comment files are kept during a pull.

## Review and push changes

Review every changed file before pushing. Open each file with `a gh issue-agent review <path>`, set `submit: true` in its frontmatter, and save. A successful matching Issue action in watch-web also completes that file's review.

Push changes to an existing Issue by its number:

```sh
a gh issue-agent push 42 -R example-org/example-repo
```

When a saved snapshot exists, push preserves remote-only field changes and stops if the same field changed locally and remotely to different values. Use `--force` only when local values should overwrite those remote changes. Editing another person's comment and deleting a comment require explicit `--edit-others` and `--allow-delete` options; check `a gh issue-agent push --help` before using them. A dry run previews changes without applying them or requiring approval.

## Create an Issue or comment

Use `a gh issue-agent init issue` to create an Issue draft, optionally based on a repository template. Review its `issue.md`, then push the containing directory to create the Issue. Use `a gh issue-agent init comment <issue-number>` to create a local comment draft; review the file and run `a gh issue-agent push <issue-number>` to post it.

Run `a gh issue-agent --help` and the relevant subcommand's `--help` for flags and accepted frontmatter. The command implementation is under `src/commands/gh/issue_agent/`.
