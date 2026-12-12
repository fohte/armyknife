# armyknife

armyknife is a Rust CLI toolkit for AI-assisted development. It coordinates coding-agent sessions, GitHub workflows, and human review from a single command-line tool (`a`).

## Features

- Launch, track, delegate, and resume Claude Code and Codex sessions, with TUI and web views. See [session tracking](docs/agent/session-tracking.md), [sessions](docs/agent/sessions.md), [delegation](docs/agent/delegation.md), [worktrees](docs/agent/worktrees.md), [TUI](docs/agent/watch.md), and [web UI](docs/agent/watch-web.md).
- Draft pull requests, request or inspect reviews, manage issues, and merge pull requests. See [PR drafts](docs/github/pr-draft.md), [PR reviews](docs/github/pr-review.md), [issue-agent](docs/github/issue-agent.md), and [PR merge](docs/github/pr-merge.md).
- Review generated documents in an editor before submitting them. See [human-in-the-loop reviews](docs/human-in-the-loop.md).
- Connect agent sessions to tmux, configure shared behavior, and inspect hooks and logs. See [tmux integration](docs/agent/tmux.md), [configuration](docs/configuration.md), [hooks](docs/hooks.md), and [logging](docs/logging.md).
- Update the CLI with a self-check and recover from a failed release. See [updates and releases](docs/update.md).

## Installation

Download a prebuilt binary for macOS or Linux from [GitHub Releases](https://github.com/fohte/armyknife/releases/latest).

## Quick start

```sh
a --help
a agent new --worktree --prompt "Describe the task"
a agent watch
```

Run `a <command> --help` for the current command options. See [agent sessions](docs/agent/sessions.md) to learn how to start and resume sessions.

## Documentation

- [Configuration](docs/configuration.md)
- [Agent sessions and workflows](docs/agent/session-tracking.md)
- [Human-in-the-loop reviews](docs/human-in-the-loop.md)
- [GitHub workflows](docs/github/pr-draft.md)
- [Architecture](docs/architecture.md)

## License

[MIT](LICENSE)
