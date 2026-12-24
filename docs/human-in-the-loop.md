# Human-in-the-loop reviews

Armyknife opens Markdown documents in an editor so a person can review or complete an agent's work. The GitHub workflows in [PR drafting](github/pr-draft.md), [PR review](github/pr-review.md), and [Issue editing](github/issue-agent.md) use this shared review flow.

## Editor launch

The editor command and terminal are configured under `editor`. This minimal example selects a terminal and editor:

```yaml
editor:
  terminal: ghostty
  editor_command: nvim
```

See [`docs/config-schema.json`](config-schema.json) for supported settings. Outside tmux, armyknife opens a terminal window using the configured terminal. Inside tmux, it opens a floating pane over the invoking pane and runs the editor in a `shpool` session.

The floating pane is detachable: closing it hides the editor but does not end the review. Reopen a hidden review with `a agent crit open`. The tmux review flow requires tmux 3.7 or later and `shpool` on `PATH`; a missing requirement causes the review command to fail.

## Review result

Editor-backed review commands print a unified diff of the document to stdout after the editor exits, or `(no edits)` when the document did not change. This lets an agent inspect the reviewer's edits without reading the whole document again.

Review commands that use the shared editor flow return 0 when that command's completion condition is met, 1 when not approved, 2 when another editor is already open for the document, 3 when the terminal cannot be launched, 4 when the review editor ends before signaling completion, and 5 when the review is over and nothing is left to submit or push. Each workflow documents its success condition. `a ai draft <path>` is a plain editing command and does not require approval.

Approval is specific to the document's current contents. If a document changes after approval, the command that submits it requires another review.

## Review queue and Crit

In an agent tmux pane, open a Crit URL with `a agent crit add <url>`; the URL must include an explicit port. Editor reviews are queued in the order they start, followed by Crit, and only one review appears in the floating pane at a time. A review started while another editor review is visible waits in the queue.

Use `a agent crit open` to reopen the last displayed review or cycle to the next one. Use `a agent crit close` to hide the displayed review while it continues running. Crit panes require tmux 3.7 or later, `shpool`, and `terminal-browser` on `PATH`. Outside an agent pane, editor reviews are not queued and cannot be reopened with these commands.

The `@armyknife-review-queue` pane option is set on the displayed floating review pane and contains the queue text with the displayed review in brackets. The `@armyknife-review-count` option is set on the agent pane when no review is displayed and contains the number of waiting reviews. Add them to `pane-border-format` to show the queue in pane borders:

```tmux
set -g pane-border-format '#{?#{@armyknife-review-queue},#{@armyknife-review-queue},#{?#{@armyknife-review-count},review #{@armyknife-review-count},#{pane_index}}}'
```

Armyknife reruns the `window-layout-changed` hook after updating these options so the pane border can refresh.

The lifecycle monitor needs the `crit` executable on `PATH`; without it, automatic cleanup is unavailable. If no tracked agent session exists, `a agent crit add` opens the review in a pane when invoked from a tmux pane, or in the default browser otherwise. A remote HTTP(S) URL is kept as-is and does not use the `web-ui-expose` hook. For a local preview, a loopback URL with an empty or `/` path is registered with `/preview` appended.

If another agent's Crit pane already uses the same port, `a agent crit add` exits with an error rather than taking over that connection. After moving an agent pane to another tmux window, run `a agent crit close` and then `a agent crit open` to display the review beside the moved pane. See [Agent watch](agent/watch.md) for the Crit badge and the `o` shortcut in `a agent watch`.

## Completing a review from watch-web

watch-web can save, finish, or act on any review whose editor is still running, including one that tmux is not showing because it is queued or the floating pane is closed. A successful matching review action in watch-web can complete the waiting review without an editor gesture, and the review command returns 5. For a PR draft, watch-web's `CreatePr` action creates the PR; after PR creation completes, `a ai pr-draft submit` reuses it. A failed action does not count as approval: the review command returns 1.

watch-web only posts the document you approved. If the document changes afterwards, watch-web refuses the action, including a retry: open the review again and approve the latest draft.

Finishing a review, or running one of its actions, kills the editor. watch-web checks for unsaved nvim input before saving. It refuses the request with `review_editor_unsaved` if nvim reports any, and with `review_editor_unresponsive` if nvim does not answer. When the query times out, the check sends `<Esc>` to cancel a pending prompt and asks once more. The review process checks again before stopping the editor, so input entered after watch-web's check, or an editor that stops answering after it, also keeps the editor open and returns `review_editor_unsaved`; in that race, the document may already have been saved. Save does not stop the editor, so it skips both checks. Editors other than nvim are not checked.

After a `review_editor_unresponsive` refusal, the draft tab offers to discard the input in tmux and run the same operation. watch-web asks nvim again, and still refuses if it now reports unsaved input. If nvim still does not answer, watch-web ends the review without asking it and kills the `nvim` server process that would otherwise outlive the editor. If the review does not end, the next request checks the editor again.

Automatic finish requests also leave an nvim review editor running while it has unsaved input. The review stays open until the editor is closed, or until the input is saved or discarded and a later finish request succeeds.
