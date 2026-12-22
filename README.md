# armyknife

armyknife is a Rust CLI toolkit for AI-assisted development. It coordinates coding-agent sessions, GitHub workflows, and human review from a single command-line tool (`a`).

## Features

- Launch, track, delegate, and resume coding-agent sessions; monitor them in a terminal or browser and manage their worktrees.
- Draft pull requests, request and inspect reviews, manage GitHub issues, and merge pull requests.
- Review agent-generated documents in an editor before submitting them.
- Configure agent behavior, connect sessions to tmux, and update the CLI with recovery support.

## Installation

Download a prebuilt binary from [GitHub Releases](https://github.com/fohte/armyknife/releases/latest). Releases support macOS on Apple Silicon and Linux on x86_64 or aarch64.

To install from source:

```sh
cargo install --git https://github.com/fohte/armyknife
```

Generate a completion script with `a completions <shell>` and add it to your shell's completion setup. For example:

```sh
a completions zsh > ~/.zfunc/_a
```

## Quick start

Starting a session with `a agent new` requires tmux and Claude Code or Codex; configure the [session hooks](docs/agent/session-tracking.md#setup) to have sessions appear in the watch views.

```sh
a --help
a agent new --worktree --prompt "Describe the task"
a agent watch
```

Run `a <command> --help` for current command options.

## Documentation

### Agent workflows

- [Session tracking](docs/agent/session-tracking.md)
- [Starting and resuming sessions](docs/agent/sessions.md)
- [Worktrees](docs/agent/worktrees.md)
- [Delegation](docs/agent/delegation.md)
- [Session status and user requests](docs/agent/status-and-requests.md)
- [Reference notation](docs/agent/references.md)
- [Background tasks](docs/agent/background-tasks.md)
- [Agent profiles](docs/agent/profiles.md)
- [Work types](docs/agent/work-types.md)
- [Vibe mode](docs/agent/vibe-mode.md)
- [Auto-compact](docs/agent/auto-compact.md)
- [Session sweep](docs/agent/sweep.md)
- [Terminal watch](docs/agent/watch.md)
- [Web watch](docs/agent/watch-web.md)
- [tmux integration](docs/agent/tmux.md)
- [Commit attribution](docs/agent/commit-attribution.md)

### GitHub workflows

- [Issue agent](docs/github/issue-agent.md)
- [Pull request drafts and series](docs/github/pr-draft.md)
- [Pull request reviews](docs/github/pr-review.md)
- [Pull request merge](docs/github/pr-merge.md)

### Other documentation

- [Configuration](docs/configuration.md)
- [Human-in-the-loop reviews](docs/human-in-the-loop.md)
- [Hooks](docs/hooks.md)
- [Logging](docs/logging.md)
- [Architecture](docs/architecture.md)
- [Updates and releases](docs/update.md)

## License

[MIT](LICENSE)

The watch-web work type icons are [Codicons](https://github.com/microsoft/vscode-codicons) by Microsoft, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
