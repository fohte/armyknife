# Updates and releases

## Update the CLI

`a update` downloads the latest release and runs `a doctor --self-check` with the candidate binary before replacing the installed executable. If the check fails, the current installation remains in place. Armyknife keeps recent binaries so an earlier version can be restored.

Pass `--to <version>` to switch to a specific kept or published version:

```sh
a update --to <version>
```

The target is checked before installation. `--force` is available only with an explicit `--to` target and skips that check; a forced switch is not monitored for automatic rollback.

Release builds check for updates automatically. A failed candidate version is skipped by automatic updates until a newer release is available. If a release asset is still uploading, `a update` retries the download. For GitHub API authentication, it uses the first non-empty token from `ARMYKNIFE_GITHUB_TOKEN`, `GITHUB_TOKEN`, `GH_TOKEN`, or `gh auth token`; without one, requests are anonymous and subject to GitHub's lower rate limit.

## Recovery after an update

After an update, the previous kept binary runs a guard that checks the new installation and monitors command outcomes. If repeated failures indicate that the update is unhealthy, the guard attempts to restore the prior version and reject the failed version from automatic updates. If `tq` is available, armyknife records an alert task; otherwise, it writes the details to its log files. This guard is enabled in release builds.

If the installed binary cannot start, invoke a kept binary directly to restore a checked version:

```sh
<state-dir>/versions/<target>/<version>/a update --to <version>
```

The state directory is `~/Library/Application Support/armyknife` on macOS and `${XDG_STATE_HOME:-~/.local/state}/armyknife` on other platforms. `<target>` is the platform's Rust target triple. The installed executable records its path when it starts; if it has never started successfully, run it once before using a kept binary. If the installed version cannot be identified, a kept binary can still restore a checked version. The replaced executable is saved as `versions/.replaced/a` and may be installed by a later automatic update.

Use `a doctor --self-check` to verify the current binary's migrations, configuration loading, and hook processing against copies of the local state. It leaves the original configuration and session database unchanged. Run `a doctor --help` for other diagnostic options.

## Release process

The [release-please workflow](../.github/workflows/release-please.yml) creates or updates a release pull request after tests pass on the default branch. Merging it marks a version as pending publication. A successful test run on that release commit creates the GitHub release, after which build jobs upload prebuilt binaries.

If tests fail or time out on the merged release commit, the workflow creates a tag as a changelog boundary without publishing a release, then clears the pending release state. Once tests pass on the current default branch, the next release pull request covers commits after that boundary. After the GitHub release is created, run `a update`; the platform binary may still be uploading, and the updater retries while it becomes available.
