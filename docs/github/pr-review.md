# Pull request reviews

Armyknife provides separate workflows for waiting on automated reviews and for reading and replying to GitHub review threads. Editor-backed steps use the shared behavior in [Human-in-the-loop reviews](../human-in-the-loop.md).

## Request or wait for bot reviews

`a ai review request` asks supported reviewers for a review and waits until all selected reviews complete. Reviewers that cannot be requested are only monitored. `a ai review wait` waits for reviews already in progress and does not request a new one.

When no reviewers are specified, armyknife resolves them from repository configuration, then organization configuration, and finally the built-in default. If the built-in reviewer is unavailable to an organization, configure a reviewer that the organization can use. The available settings are in [`docs/config-schema.json`](../config-schema.json); see `a ai review --help` for command options.

## Inspect review comments

Use `a gh pr-review check <pr-number>` for a concise summary of a PR's review comments. Use the command's `--help` output to select detailed output or include resolved threads. The older `a gh check-pr-review` spelling is a deprecated alias.

## Draft and post replies

Pull the PR's review threads to a local Markdown file before editing; `reply review` requires this pulled data for the same PR:

```sh
a gh pr-review reply pull 42 -R example-org/example-repo
```

The pulled file is a compact view for preparing replies: diff hunks are reduced to a few lines around each comment, HTML comments and `<picture>` badge blocks are removed, and `<details>` content is collapsed to a one-line marker. Use `--open-details` to include the `<details>` content. The file does not show the full original diff or collapsed details by default.

The local file preserves the thread context and provides fields for draft replies and resolution actions. A later pull preserves local reply drafts and resolution selections for threads that remain in the refreshed file. If a local change would be lost or the file cannot be parsed, the pull stops; inspect the diff or use the command's `--help` before choosing whether to overwrite.

Review the local file, set `submit: true`, and save. Then push the approved changes:

```sh
a gh pr-review reply review 42 -R example-org/example-repo
a gh pr-review reply push 42 -R example-org/example-repo
```

The `--no-review` option for `a gh pr-review reply push` skips editor approval only when vibe mode is enabled and the target repository is allowed; see [vibe mode](../agent/vibe-mode.md) for the requirements on no-review operations. Push checks for conflicting remote changes on threads with a draft reply or resolution action. A successful push also asks an open review session for that file to finish. A successful watch-web `Post replies` action also ends the reply review. Dry runs and pushes with no changes do not need editor approval.

If posting a reply returns an error, rerun the push with the draft unchanged. Push checks its saved per-thread post attempts and refreshes `threads.md` when it finds a matching reply, without posting it again. If a push stopped partway through several replies, the next run posts only replies that are still missing.

While a reply review is open, it also finishes when the PR is merged or closed. It finishes too when at least one thread has a local reply draft and every thread with a draft or a ticked `resolve` box is resolved on GitHub. These automatic completions, like completion by a push, are reported separately from an explicit approval: `reply review` returns 5.

Unsaved editor input can [defer these automatic completions](../human-in-the-loop.md). The GitHub state monitor retries on its next polling interval; a reply push reports a warning and succeeds without retrying the finish request.

Use `a gh pr-review reply --help` for command options. Bot reviewer selection is configured in armyknife configuration; its schema is in [`docs/config-schema.json`](../config-schema.json).
