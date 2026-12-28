# Updates and releases

## Update the CLI

`a update` downloads the latest release and runs `a doctor --self-check` with the candidate binary before replacing the installed executable. If the check fails, the current installation remains in place. Candidates that do not support `a doctor --self-check` are rejected; `--force` is available only with an explicit `--to <version>`, skips this check, and disables automatic rollback monitoring. Armyknife keeps recent binaries so an earlier version can be restored.

Pass `--to <version>` to switch to a specific kept or published version:

```sh
a update --to <version>
```

Release builds automatically install available updates after the candidate passes its check. A rejected version and older releases are skipped by automatic updates until a newer release is available. If a release asset is still uploading, `a update` retries the download. For GitHub API authentication, it uses the first non-empty token from `ARMYKNIFE_GITHUB_TOKEN`, `GITHUB_TOKEN`, `GH_TOKEN`, or `gh auth token`; without one, requests are anonymous and subject to GitHub's lower rate limit.

## Recovery after an update

In release builds, the previous kept binary runs a guard that checks the new installation and monitors command outcomes. It attempts to restore the prior version and reject the failed version from automatic updates if the guard's self-check fails or the same command repeatedly panics, exits abnormally, or hangs; ordinary command errors do not trigger rollback. If the installed release predates the update guard, its first update is not monitored.

Rollback may need manual attention if another update holds the update lock, a hung process cannot be stopped, or the failed version cannot be recorded as rejected. The result is reported in a tq alert task when one can be created; otherwise, it is written to `update-rollback.log` in the state directory.

If the installed binary cannot start, invoke a kept binary directly to restore a checked version:

```sh
<state-dir>/versions/<target>/<version>/a update --to <version>
```

The state directory is `~/Library/Application Support/armyknife` on macOS and `${XDG_STATE_HOME:-~/.local/state}/armyknife` on other platforms. `<target>` is the platform's Rust target triple. The installed executable records its path when it starts; if it has never started successfully, run it once before using a kept binary. If the installed version cannot be identified, a kept binary can still restore a checked version.

Use `a doctor --self-check` to verify the current binary's migrations, configuration loading, and hook processing against copies of the local state. It leaves the original configuration and session database unchanged. Run `a doctor --help` for other diagnostic options.

## Release process

While no merged release is awaiting publication, the [release-please workflow](../.github/workflows/release-please.yml) creates or updates a release pull request after tests pass on a default branch commit, even if the branch has advanced since. If the branch advances while release-please is running, the pull request is closed for a later run to create it again. After the workflow's auto-merge step confirms that it merged the release pull request, it immediately creates the version tag from the merge commit. If the pull request is merged outside that step or tag creation fails, the workflow ensures the tag exists when the merge commit's Test run finishes. It creates the GitHub release only after that Test run succeeds, then build jobs upload prebuilt binaries. If the default branch has advanced and its latest commit has already passed tests, the release commit's run also opens the next release pull request.

If tests fail or time out on the merged release commit, the workflow ensures the version tag exists as a changelog boundary without publishing a release, then clears the pending release state. The next release pull request covers commits after that boundary. Run `a update` after the GitHub release is created, not immediately after a feature PR merges; it retries while the platform asset uploads, so there is no need to wait for binary upload jobs.
