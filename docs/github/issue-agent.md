# GitHub Issues as local files

`a gh issue-agent` lets an AI agent inspect and edit an Issue locally, then review and push the change. The shared editor behavior is documented in [Human-in-the-loop reviews](../human-in-the-loop.md).

## Fetch and edit

Use `view` for a read-only view of an Issue and its comments. Use `pull` to save an Issue locally; the command prints the directory containing `issue.md` and the comment files.

```sh
a gh issue-agent pull 42 -R example-org/example-repo
```

A pulled directory contains `issue.md` for editable Issue fields and body, `comments/` for existing comments from all authors and new `new_*.md` comment drafts, and two managed snapshots. `.issue.base.md` records the Issue fields and body from the last pull; `.comments.base.json` records comment IDs and bodies for comparison. Edit `issue.md` and your own existing comment files under `comments/`, or add a `new_*.md` file for a new comment. Pushing changes to another author's existing comment requires `--edit-others`. Do not edit the snapshot files; pull and push manage them.

Use `diff` to compare local changes with GitHub. A normal pull protects local edits: if refreshing would overwrite changed Issue fields or comments, it stops. `pull --force` replaces local edits with remote values. New `new_*.md` comment files are kept during a pull.

## Review and push changes

Review every changed file before pushing. Open each file with `a gh issue-agent review <path>`, set `submit: true` in its frontmatter, and save. A successful matching Issue action in watch-web also completes that file's review.

Push changes to an existing Issue by its number:

```sh
a gh issue-agent push 42 -R example-org/example-repo
```

When a saved snapshot exists, push preserves remote-only field changes and stops if the same field changed locally and remotely to different values. Use `--force` only when local values should overwrite those remote changes. Deleting a comment requires the explicit `--allow-delete` option; check `a gh issue-agent push --help` before using it. A dry run previews changes without applying them or requiring approval.

If posting a new comment returns an error, rerun the push with the draft unchanged. Push checks its saved post attempt against recent comments and adopts a matching comment instead of posting it again. If you edited the draft after it was posted, push stops and gives the comment URL. To edit that posted comment, pull the Issue, move the desired edits into its fetched numbered comment file, and delete the `new_*.md` draft. Run the push again without pulling to post a separate comment.

## Create an Issue or comment

Use `a gh issue-agent init issue` to create an Issue draft, optionally based on a repository template. Review its `issue.md`, then push the containing directory to create the Issue. To prepare parallel drafts, rename the generated `new` directory to a non-numeric name under the same repository directory, then run `init issue` again. Drafts under the issue-agent cache infer the repository from `<owner>/<repo>` regardless of the directory name, so run `a gh issue-agent push <draft-directory>` for each draft without `-R`. Numeric directory names are reserved for existing Issues and do not infer a repository. Outside the cache, only a path ending in `<owner>/<repo>/new` infers the repository; use `-R` for other paths. Alternatively, `Create issue` in watch-web creates it during the review, with no separate push. Use `a gh issue-agent init comment <issue-number>` to create a local comment draft; review the file and run `a gh issue-agent push <issue-number>` to post it.

If issue creation returns an error after GitHub may have created the Issue, rerunning checks for a recent Issue by you with the recorded title and body. It adopts a match only when the draft's title, body, labels, and assignees are unchanged. If any of those fields changed, the command stops without creating or updating the Issue and tells you how to pull it; run the create command again to create a separate Issue.

The `init issue` frontmatter accepts `parentIssue` and `subIssues`. One push can create the Issue and link it to a parent and sub-issues:

```yaml
---
title: Sample child issue
submit: false
parentIssue: example-org/example-repo#10
subIssues:
  - example-org/example-repo#21
---
Describe the sample issue here.
```

`submit` is an approval marker for the local review and is not sent to GitHub. Unknown frontmatter keys produce an error, which helps catch misspellings. See `a gh issue-agent --help` and the relevant subcommand's `--help` for accepted fields and options.
