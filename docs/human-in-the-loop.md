# Human-in-the-loop reviews

Armyknife opens Markdown documents in an editor so a person can review or complete an agent's work. The GitHub workflows in [PR drafting](github/pr-draft.md), [PR review](github/pr-review.md), and [Issue editing](github/issue-agent.md) use this shared review flow.

## Editor launch

The editor command and terminal are configured under `editor`; see [`docs/config-schema.json`](config-schema.json) for the available configuration. Outside tmux, armyknife opens a terminal window using the configured terminal. Inside tmux, it opens a floating pane over the invoking pane and runs the editor in a `shpool` session.

The floating pane is detachable: closing it hides the editor but does not end the review. Reopen a hidden review with `a agent crit open`. The tmux review flow requires tmux 3.7 or later and `shpool` on `PATH`; a missing requirement causes the review command to fail.

## Review result

Editor-backed review commands print a unified diff of the document to stdout after the editor exits, or `(no edits)` when the document did not change. This lets an agent inspect the reviewer's edits without reading the whole document again.

Review commands that use the shared editor flow return 0 when that command's completion condition is met, 1 when not approved, 2 when another editor is already open for the document, 3 when the terminal cannot be launched, and 4 when the review editor ends before signaling completion. Each workflow documents its success condition. `a ai draft <path>` is a plain editing command and does not require approval.

Approval is specific to the document's current contents. If a document changes after approval, the command that submits it requires another review.

## Review queue and Crit

In an agent tmux pane, open a Crit URL with `a agent crit add <url>`; the URL must include an explicit port. Editor reviews are queued in the order they start, followed by Crit, and only one review appears in the floating pane at a time. A review started while another editor review is visible waits in the queue.

Use `a agent crit open` to reopen the last displayed review or cycle to the next one. Use `a agent crit close` to hide the displayed review while it continues running. Crit panes require tmux 3.7 or later, `shpool`, and `terminal-browser` on `PATH`. Outside an agent pane, editor reviews are not queued and cannot be reopened with these commands.

## Completing a review from watch-web

A successful matching review action in watch-web can complete the waiting review without an editor gesture. The command then applies that workflow's normal completion behavior, such as submitting a PR draft or pushing an approved Issue change. A failed action does not count as approval.
