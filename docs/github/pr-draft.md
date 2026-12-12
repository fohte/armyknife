# Pull request drafts

`a ai pr-draft` keeps a PR title and body in a local Markdown draft, lets a person review it, then creates or updates the PR. The shared editor behavior is documented in [Human-in-the-loop reviews](../human-in-the-loop.md).

## Draft and review

Create a draft for the current branch and provide a title. Armyknife prints the draft path; a body can also be piped into `new` on stdin.

```sh
a ai pr-draft new --title "Add a sample feature"
```

Open the draft for review:

```sh
a ai pr-draft review
```

Set `steps.submit: true` in the editor and save to approve the draft. For a public repository, the initial review can instead set `steps.ready-for-translation: true`; after translating the body, run review again and approve it with `steps.submit: true`. Armyknife resets approval flags before each editor review so approval must be an explicit action in that review. If the document changes after approval, submit requires a new review.

## Submit and stack PRs

Submit an approved draft to create a PR, or update the existing PR for the branch:

```sh
a ai pr-draft submit
```

Use `a ai pr-draft submit --help` for the available submit options. Passing a base branch that is the head branch of an open PR can create a stack or add the new PR to the existing stack when that base PR is at the top. A base PR in the middle of a stack leaves the new PR unstacked and prints a warning.

## PR series

Use `a ai pr-series set <task-id> --file <plan.json>` to save a task's PR plan, then `a ai pr-series sync <task-id>` to refresh the managed overview in linked PR bodies. `set` validates the plan against the task's checklist leaves. The plan format is defined in `src/commands/ai/pr_series/model.rs`.

Add this marker pair where the generated overview should appear in a PR body:

```md
<!-- pr-series:start -->
<!-- pr-series:end -->
```

When the branch is linked to a saved plan with multiple PRs, `submit` requires the marker pair. Synchronization changes only the section between the markers; it leaves the title and the rest of the body intact. Private-repository entries are omitted from public PR bodies. Automatic linking and synchronization after submit require the branch's tq task and checklist metadata to be configured.

For command flags, see `a ai pr-draft --help` and `a ai pr-series --help`. PR lifecycle hooks are documented in [`docs/hooks.md`](../hooks.md#pre-pr-review-and-pre-pr-submit).
