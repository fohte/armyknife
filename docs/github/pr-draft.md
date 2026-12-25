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

The `--no-review` option for `a ai pr-draft submit` skips the approval check only when vibe mode is enabled and the target repository is allowed; see [vibe mode](../agent/vibe-mode.md) for the requirements on no-review operations. Use `a ai pr-draft submit --help` for the available submit options.

For a stacked PR, pass the lower branch at review time:

```sh
a ai pr-draft review --base feature/lower
```

The branch is recorded as `base` in the draft frontmatter and used by `submit`, including PR creation from watch-web. Omitting `--base` in a later review keeps the record, and `submit --base` overrides it. If the recorded branch's PR is already merged, the new PR targets the default branch instead. Updating an existing PR does not change its base.

Passing a base branch that is the head branch of an open PR can create a stack or add the new PR to the existing stack when that base PR is at the top. A base PR in the middle of a stack leaves the new PR unstacked and prints a warning. Stack API failures do not fail submit; the warning includes a manual `gh api` command for recovery.

## PR series

Use `a ai pr-series set <task-id> --file <plan.json>` to save a task's PR plan, then `a ai pr-series sync <task-id>` to refresh the managed overview in linked PR bodies. Both commands require `tq` on `PATH`. `set` validates the plan against the task's checklist leaves and stores it in armyknife's per-user state, which is shared by worktrees on the same machine.

The plan contains a `pullRequests` array. Each entry has a unique `id`, one-line `summary`, `dependsOn` IDs, a `repository` in `owner/repo` form, and a `tqLeafId`. This minimal example uses fictional repositories and checklist IDs:

```json
{
  "name": "Sample feature",
  "purpose": "Add a sample feature across the API and web app.",
  "pullRequests": [
    {
      "id": "api",
      "summary": "Add the sample API",
      "dependsOn": [],
      "repository": "example-org/example-api",
      "tqLeafId": "example-leaf-api"
    },
    {
      "id": "validation",
      "summary": "Validate preference settings",
      "dependsOn": ["api"],
      "repository": "example-org/example-api",
      "tqLeafId": "example-leaf-validation"
    },
    {
      "id": "web",
      "summary": "Add the sample web page",
      "dependsOn": ["api"],
      "repository": "example-org/example-web",
      "tqLeafId": "example-leaf-web"
    }
  ],
  "steps": [
    { "pullRequests": ["api"] },
    {
      "summary": "Add validation and the sample web page",
      "pullRequests": ["validation", "web"]
    }
  ]
}
```

When `steps` is present, every planned PR must belong to exactly one non-empty step, and each dependency must be in an earlier step. A step containing multiple PRs must have a one-line `summary`. PRs in the same step are parallel; steps are rendered in their listed order. Plans without `steps` remain supported and use the order in `pullRequests`.

Add this marker pair where the generated overview should appear in each PR body:

```md
<!-- pr-series:start -->
<!-- pr-series:end -->
```

When a branch has tq task and checklist metadata and a saved plan with multiple PRs, `submit` requires the marker pair before creating or updating the PR. It does not add markers automatically. When updating an existing PR, an empty pair in the draft inherits the existing managed section at that position; a draft without markers does not inherit it.

`submit` reads `branch.<branch>.x-tq-task-id` and `branch.<branch>.x-tq-checklist-item-id` from the local Git config of the repository in the current directory, or in the session's working directory for a submit from watch-web. If that directory is not in the PR's target repository, `submit` still creates or updates the PR but skips linking, synchronization, and caching the PR URL in `branch.<branch>.pr-url`. When both values are present, it attempts to link the PR to the checklist item and synchronize the series overview. This is best effort: a failure is reported on stderr with recovery commands and does not fail the PR submission. Rerun the printed `a ai pr-series sync <task-id>` command after fixing the reported issue.

For example, when the API PR exists and the web PR is current, sync renders the plan as:

```text
<!-- pr-series:start -->
### Pull requests

1. example-org/example-api#12
2. Add validation and the sample web page
   - Validate preference settings (not created yet)
   - **Add the sample web page** (this PR)
<!-- pr-series:end -->
```

`sync` updates only the section between the markers and leaves the rest of each PR body intact. PRs from private repositories are omitted from public PR bodies. Bodies without markers are skipped. If at most one PR remains visible after filtering, sync removes the generated section and its markers. If some updates fail, rerun sync after resolving the errors.

For command flags, see `a ai pr-draft --help` and `a ai pr-series --help`. PR lifecycle hooks are documented in [`docs/hooks.md`](../hooks.md#pre-pr-review-and-pre-pr-submit).
