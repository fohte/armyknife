# Agent Watch Web

`a agent watch-web` runs the browser interface for inspecting and controlling tracked agent sessions. It serves a single-page app embedded in the armyknife binary and opens the local URL in the default browser.

```console
$ a agent watch-web
```

The server listens on `127.0.0.1:4317` by default. Use `a agent watch-web --help` for startup options, including choosing a port. Port `4317` is reserved for the production server, so an agent session must use another port; servers started from an agent session also skip shared Web UI relay management. The selected URL is printed on startup.

## Using the interface

The Inbox lists what waits for your answer, with one row for each question, to-do, review, error, plan, approval, or proposal, so a session can have several rows. Each pull request that a session [created or updated](status-and-requests.md#wait-targets) and that only needs you to merge it (CI passed, no conflict, not a draft, not awaiting a person's review, and not of a vibe mode session) also has a **Merge** row, aged from when it became mergeable and listed once: under the session working on its branch, otherwise the oldest of those sessions. These rows also come from sessions that are waiting for other work, finished, or in Later while waiting until done, but not from ones that are working or that you put in Later yourself, and they do not change the status shown in the navigation. Rows of starred sessions come under **Starred** and the rest under **Others**, with a collapsed row each for Later and Done below them. Expand Later or Done to see its sessions. A session that stopped without leaving anything to answer has no row, and neither does a session that is working or waiting for other work (apart from its **Merge** rows), so find them in the navigation. **Sort** orders the rows by when they started waiting (the default), by tq priority, or by project. The counts next to the Inbox heading and in the navigation are of all these rows, even while the list is filtered. While a session closes, its rows say so; if closing fails they offer **Retry**, and the other ways to close it stay in the toast and in Activity.

The navigation lists every session that has not ended by repository, with child sessions under their parent. A parent starts open when it or one of its descendants is the open conversation, or when a descendant needs action; otherwise it starts closed. A parent you open or close yourself stays that way, also after a reload. Session rows in the Inbox show the configured [work type icon](work-types.md#display-settings); navigation rows show only the session status. Open a session to inspect its conversation and use the available actions for messages, permission requests, questions, proposals, and todos. A permission-denied card can approve a one-time retry only when Claude Code supplied a classifier verdict; without a verdict, the card is display-only and folds to one line once Claude's own retry succeeds.

On a desktop layout, Inbox shows one item beside its list: what the session waits for, the buttons or choices that answer it, its latest reply, and the reply box. A **Merge** item shows that CI passed without conflicts, a **Merge** button that asks for confirmation, and **Open PR**. The button follows a merge of the same pull request wherever it was pressed. If the pull request can no longer be merged, the item says why, or shows no button once the session no longer has it. The first item opens by itself. The next item opens as soon as the shown one is settled, wherever that happened: the session no longer waits for it, or the pull request of a **Merge** item is merged. While the cursor is in a text field of the item, such as the reply box or a card's comment, it waits until you leave the field. Meanwhile a band above the reply box says how the item ended and when, with **Next item** to move on; the item's buttons and choices no longer answer it, a command in its card cannot be started, its text fields and the reply box keep working, and its row stays in the list in grey, outside the counts. An approval or a plan reads as approved, rejected, or no answer when it timed out. An answer given in the terminal does not end the wait by itself, so it also reads as no answer if the wait times out first, for example while an approved command is still running, or after a rejection that the asking agent does nothing after. If the wait ends before that, it reads as approved when the success of the approved tool is what ends it, and as answered otherwise. Until the result is known, the item reads as answered. The next item also opens after an answer, a reply, **Later**, or **Close** from here succeeds and the item leaves the list, or when its session leaves watch-web. Once you type in one of those fields again after sending, that success does not move on while the cursor is there. An item that only leaves the list stays on screen until you move on or leave the Inbox, for example one put in Later elsewhere, one the filter leaves out, one still waiting in a session that resumed work, or a **Merge** item that can no longer be merged. **Open conversation** shows the whole session, as does selecting a Later or Done row, which opens it beside the list. With nothing waiting, the pane lists the starred sessions. A session opened from anywhere else, such as the navigation, ⌘K, or a link, takes the whole width beside the navigation without the list, as does the new session form. Press **Inbox** in the navigation to show the list again. `j` and `k` move through the rows the list shows, and only while it is shown.

On a phone, the list, an item, and a conversation are one screen each. Pressing an item row, including a **Merge** row, opens that item; Later and Done rows open the conversation. **↑** and **↓** move between items, and the next item opens under the same conditions as on a desktop, or the list returns when none is left. A settled item shows the same band there, and **Next item** takes one press. While typing on a conversation or an item, swiping down to the reply box or tapping outside what you type in closes the keyboard. **‹** and the browser's Back go from a conversation opened from an item to that item, then to the list. The URL of an item screen names the session only, so reloading shows its first item, or the list if it has none. With nothing waiting, the list ends with the starred sessions, each opening its conversation. Swiping a row left shows **Close**, and a long press offers the same in a sheet; **Later** is in the conversation's ⋯ menu.

In the agent's messages and in proposal, to-do, and question cards, a code block with shell commands has a Run button: a block with lines starting with `! ` or `$ ` (only those lines run), a block of a shell language, or a block without a language that starts with a command. Inline code can be pressed when it starts with `! ` or `$ `, or is a command with arguments: hover or focus it (tap it on a phone) to get Run and Copy. A command runs in the session's directory 3 seconds after you press Run, unless you press Cancel or Esc, and the session receives the output.

Running commands from a to-do card also marks the to-do done once all of these have succeeded, in any order: the commands marked `! ` or `$ `; without any, the code blocks with a Run button; without those, the inline commands. A failed or cancelled command leaves the to-do open until it succeeds. A code block with `! ` or `$ ` lines but no Run button, such as one with an unfinished heredoc, also leaves it open. Only the successful runs of the to-do's current text count, and stopping watch-web forgets them, though an update restarting it does not.

**Interrupt** stops the running turn. For Claude Code, watch-web sends Escape and repeats it while neither Claude Code's status nor the transcript shows that the turn ended, because in vim INSERT mode the first one only leaves the mode. If the turn does not stop, or watch-web cannot tell, the conversation shows an error. For example, it cannot tell when a turn is interrupted before any reply while a subagent runs, which leaves no trace in either.

For a session with a persistent work type, the session usage row below the input shows its role and whether skill injection is pending, in progress, or has failed. Open the role status to inspect the skill path, versions, injection time, or error. Choose **Work type** from the session actions menu to assign one of the work types configured for that session's repository, or clear its role. Changes take effect on the next hook; watch-web does not send a prompt or signal the session. The injection state refreshes when the conversation opens and when an existing session update arrives. If the session is idle, a changed `SKILL.md` is not reflected until the state next refreshes. See [persistent work types](work-types.md#persistent-work-types) for status meanings and delivery behavior.

A command run from a Run button runs in the session's directory until it ends or is cancelled. While it runs, every open watch-web page shows it as running, also after a reload or on another device, and any of them can **Cancel** it; closing a panel or the conversation, or pressing Esc, does not. Until it ends, the end of its stdout and stderr appears under its code block, or in the frame or sheet of an inline command, following new lines unless you scroll up. Cancel sends SIGTERM to the command and the processes it started, then SIGKILL after 5 seconds to those left. A process whose parent exited before Cancel is not waited for: if it is still in the command's process group, it gets SIGKILL as soon as the others stop, and if it left the group, it is not found. The session receives the output up to then, unless it has ended. Its result, with the end of stdout and stderr in the order they were written, reaches the session even if you close the page. An update of the `a` binary restarts watch-web without stopping running commands: the new process keeps showing them as running with their output, can cancel them, and sends their results, and pages still get the results from before the restart. The restart waits for a command that is starting, stopping, or sending its result, and Cancel fails while watch-web restarts. If watch-web cannot write down the running commands for the new process, it does not restart for that update. Stopping watch-web does not wait for a running command, and its result is not sent. The command keeps running, and its output file stays in the temporary directory.

The conversation shows the result in its own frame instead of as your message: how the command ended, the command, the time (**Queued** until the agent reads it), the directory, and the output. A script of several lines shows its first line until you press **+N lines**. The result of a command run from a to-do also names that to-do and says whether it is now done, was already closed, or is still open, in the message the session receives and as a link in the frame. The frame takes the place of the conversation line of the running command; the line stays when there is no result to show, because the command could not run or its result could not be delivered.

While you read a reply and your message above it is entirely off the screen, its first line that is not a quote stays at the top of the conversation; press it to go back to the message, and press **↑** or **↓** beside it to move to your message before or after it, loaded or not. Moving to a message of yours, from the band or with **⌥↑** / **⌥↓**, puts it just under the band, or at the top of the conversation if it is your first; the band then shows your message hidden above it, and until you scroll, **↑** and **↓** count from the message moved to. The band is hidden while the iPhone keyboard is open, and while the list of your messages that it needs is loading or has failed to load.

Sessions can be marked for Today or moved to Later. A session in Later leaves Needs action along with its unanswered todos and proposals; with a deadline or "until it changes", it returns when the deadline passes or the session has new activity. A session with an active parent or child has a Tree view. When a session has a live review document or a registered web UI, its header gains session tabs alongside Conversation. On desktop, press ⌥1, ⌥2, and later numbers to switch tabs. **Full screen** on a web UI tab fills the window with that web UI without reloading it. The tab shortcuts are off until you exit full screen with the same button. The command palette also provides immediate or when-idle restarts for eligible sessions.

A message posted to `POST /api/sessions/<ID>/messages` with `"whenIdle": true` does not interrupt the session: watch-web keeps it and delivers it once the session is idle, under the same conditions as a when-idle restart, waking a paused session. Kept messages go out in the order they were sent, one each time the session becomes idle, after any restart reserved for the session, and until then they appear at the end of the conversation. `POST /api/sessions/<ID>/queued-prompts/<message ID>/send-now` delivers one at once, and `.../cancel` withdraws it and returns its text and attachments, also when repeated. A message is marked as not delivered, to resend or discard, if the session ends or is archived first, or if a delivery fails or is interrupted and the transcript does not show the message; watch-web never sends it again by itself. A rewind carries kept messages over to the new session. In the web UI, the reply field shows "Send when idle" ("When idle" on a phone) while the session works, and ⌘↵ does the same. A kept message offers Send now and Cancel in the conversation; Cancel puts its text and attachments back into the reply field.

A full session ID written in a conversation ([reference notation](references.md)) links to that session. A closed or ended session that is not listed opens from that link, or from its `?session=<ID>` URL, without joining the Inbox; the navigation lists it only while it is open. Its header and ⋯ menu offer no Close, Later, Star, or Vibe mode, and their keys do nothing, until Resume lists it again.

A file path in backticks in a conversation message or card becomes a link when it names a UTF-8 text file of up to 1 MiB inside the repository of the session that wrote it. The repository is the nearest directory at or above that session's directory that has `.git`, so after a worktree under the main checkout is removed, its paths are looked up in the main checkout. Hover the link (tap it on a phone) to see the referenced lines, click it to open an excerpt under the message, and use the excerpt's expand button to read the whole file. Files over 200 KiB have no syntax highlighting, except for the code blocks in a Markdown preview.

`tq-<number>` (in either case) and `<owner>/<repo>#<number>` link to tq and GitHub in a new tab, with a state icon and, on the first mention in a message or card title, the title. Inline code that is only `<owner>/<repo>#<number>` is shown the same way. Other code and documents keep the written characters. A number that does not exist stays as written, while a failed lookup keeps the link and is retried when its card is shown. Answers are kept for one minute. An older one is looked up again when a message that mentions it appears or its card is shown, and stays on screen until the new one arrives.

`proposal-<number>` and `todo-<number>` (lowercase, optionally after `<session-id>/`) link to that proposal or to-do in the same way. Without a session ID, they name one of the session that wrote them, so documents, which have no writer, link only the qualified form. A link opens a card that waits above the reply field, switching to its session unless the open conversation lists it, and scrolls to any other card in its session's conversation. Its URL is `?session=<ID>&message=proposal-<number>` (or `todo-<number>`). These states are looked up again whenever a message that mentions them appears or their card is shown, and at once when the open session or a descendant gains or loses a pending card. A message that answers a proposal repeats its title after the reference, and the conversation shows the title once. The titles of proposal and to-do cards, in a conversation and in the pending list, show the references described above as messages do, but read inline Markdown only. In a title of the pending list and on the closed pending line, references and other links cannot be pressed. A link to a proposal or to-do, and the card of that link, show the title with inline code and no links: a reference is only its ID, read from the written characters without looking it up, and an ordinary link is its label.

A Markdown link or bare URL is shown as the reference it points at:

- a GitHub issue or pull request, or `https://tq.fohte.net/tasks/<number>`, with no fragment, query or sub-page
- a watch-web URL whose query is only `session`, optionally with `screen=conversation`, and, for a proposal or to-do, `message=proposal-<number>` or `message=todo-<number>`

If the link text says more than what names the target (such as its number or session ID), it stays before the reference without the link. A link to something that does not exist, and a `[text][label]` link, are left alone. A link in a document keeps its characters and only gets the card.

Later until-done adds blockers to the session's primary tq task; a failed blocker returns the session to Needs action. While it waits, what the session had already asked of you stays in Later. It returns to Needs action for something new: a proposal, todo, draft review, or agent status that asks for the user added after the wait was registered, or a permission request, question, plan, error, or interrupt on a session that has had activity since then. A crit review does not return it, because when a review started is not recorded. An `approved:<pull request URL>` entry in the `targets` of `POST /api/sessions/<ID>/later` with `"preset": "until_done"` waits until reviews approve the pull request, or it merges first. tq cannot express that wait, so it is not added as a blocker. An approval wait, and a merge wait on a pull request that the waiting session [created or updated](status-and-requests.md#wait-targets), also end when a user with write access requests changes after the wait was registered: the session resumes even if other targets are still waiting, unless one has failed, and is told which pull requests the changes were requested on. A session that waits for the same merge but neither created nor updated the pull request keeps waiting. watch-web asks GitHub about these waits once a minute. A wait saved by an earlier version does not end on requested changes until it is registered again. The close confirmation lists the background tasks and subagents still running, which closing stops. Closing a session with living children requires choosing whether to close them with their descendants or leave them running. If closing fails, the discard confirmation lists every linked worktree that will be removed, including descendant worktrees, and verifies each snapshot again before deleting it. Before merging a pull request, watch-web checks that its head SHA still matches and that every lower pull request in its stack is merged; after a successful merge, it tries to close the matching local head worktree. Restart-all in when-idle mode waits for the turn, [background tasks](background-tasks.md#effects-while-a-task-is-pending), subagents, and permission requests to finish; a Codex thread must also report idle. Choosing to update to the latest model in the restart-all dialog also marks stopped Claude Code sessions without starting them; [the model changes when they resume](sessions.md).

While a watch-web page is connected, watch-web asks GitHub once a minute about the open pull requests that sessions which have not ended [created or updated](status-and-requests.md#wait-targets), so CI results, conflicts, and merges or closes made elsewhere show up. Pull requests that a session is only linked to, for example through a tq task, are not part of this refresh.

The server embeds the UI assets from `agent-watch-web/dist` when armyknife is compiled. Release builds include the assets. To build the SPA and then armyknife from a checkout:

```console
$ cd agent-watch-web
$ pnpm install --frozen-lockfile
$ pnpm run build
$ cd ..
$ cargo build
```

If a local binary was built without the assets, the server page displays the same build instructions.

## Access through a proxy or tunnel

The server remains bound to loopback. By default, requests must use a loopback `Host` such as `localhost` or `127.0.0.1`. For a proxy or tunnel, list the exact DNS hostnames it sends in `ARMYKNIFE_WATCH_WEB_ALLOWED_HOSTS`, then forward traffic to the selected loopback port:

```console
$ ARMYKNIFE_WATCH_WEB_ALLOWED_HOSTS=watch.example.test a agent watch-web
```

Mutation requests and WebSocket upgrades require an `Origin` authority that matches `Host`, including its port. Configure the proxy to preserve matching authorities; adding a hostname to the allowlist does not make watch-web listen on a network interface.

watch-web has no user authentication. Its Host and Origin checks mitigate DNS rebinding and CSRF only; anyone who can reach an allowlisted host can send messages, approve permission requests, and execute commands. Put authentication on the proxy or tunnel before exposing the service.

## New session defaults

New session marks the default model and effort with **(default)**. For Claude Code, they are the ones `claude` reports for your user settings. watch-web asks it without sending a prompt and outside the chosen directory, so project settings there are not reflected. A value it cannot get shows as **Default**.

## Session files and images

Files attached in the browser are added to the prompt sent to the session. A message can include up to 16 files with a combined size of 50 MiB. watch-web stores uploaded files for 30 days, subject to a 1 GiB storage cap.

The conversation can also show local images referenced by an assistant reply's Markdown. On first load, watch-web snapshots eligible PNG, JPEG, GIF, or WebP files from absolute local paths. Each source image must be a regular file no larger than 10 MiB; a reply can display up to 16 images with 50 MiB combined. Cached image copies expire after 30 days.

Deleting a session also removes its saved image copies.

## Registering a local Web UI

An agent can register a local development interface so it appears in the session tabs:

```console
$ a agent web-ui add http://127.0.0.1:49321/ --name "Sample preview"
```

The URL must use `localhost` or `127.0.0.1` and include a port. Use `a agent web-ui list` to inspect registrations and `a agent web-ui remove <name>` to remove one. A tracked session receives a SessionStart instruction to register local HTTP interfaces it starts. Registering a name or URL that already exists replaces that registration; the name `crit` is reserved regardless of letter case and cannot be added or removed. See `a agent web-ui --help` for command details.

For local browser access, watch-web uses the registered local URL. Remote browser access requires the optional `web-ui-expose` hook to publish the session's loopback relay; without an exposed URL, the interface remains local. See [the web UI hook contract](../hooks.md#web-ui-expose-and-web-ui-unexpose) for exposure and cleanup behavior.

## Usage and quota panel

The panel shows per-session usage and the latest Claude Code and Codex quota snapshots. Claude Code status-line integrations can record usage with `a agent hook usage record`; see that command's `--help` for its input contract.

To include account quotas from CLIProxyAPI, set both `ARMYKNIFE_CLIPROXYAPI_URL` and `ARMYKNIFE_CLIPROXYAPI_API_KEY` before starting watch-web. The URL is the CLIProxyAPI server root. Account quotas show their last recorded observation, so values can be stale. They come from a Claude credential's `quota_windows` if the server adds it; otherwise from the response headers CLIProxyAPI recorded, so an account that has not handled a request since CLIProxyAPI restarted shows none. API errors appear separately from the direct engine quotas.

## Agent Watch desktop app

The macOS Agent Watch app provides a native window for the same local interface. Install it from a repository checkout with:

```console
$ cd agent-watch-desktop
$ pnpm install --frozen-lockfile
$ ./scripts/install
```

Rerun `./scripts/install` after pulling updates. It stages the replacement before changing `/Applications/Agent Watch.app`, requires write access to `/Applications`, and never uses `sudo`; if replacing the app fails, the installer restores the previous app. Start `a agent watch-web` separately. The app opens the server at `http://127.0.0.1:4317`; it does not start or stop the server. If the server is unavailable, the app shows the startup command and retries the connection. The app is unsigned, so macOS may ask to confirm the first launch.

For development, `AGENT_WATCH_URL` can point the app to an HTTP URL on `localhost` or `127.0.0.1`. See `agent-watch-desktop/src/config.ts` for the accepted URL form.

## Finding the HTTP API

The `/api` router is composed in `app()` in `src/commands/agent/watch_web.rs`; its handler modules are under `src/commands/agent/watch_web/`. Start there when tracing a UI action to its server implementation.
