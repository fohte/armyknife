# Agent commit attribution

Armyknife can add provider and model attribution to Git commits created from a tracked Claude Code or Codex session. The attribution is a `Co-authored-by` trailer; it does not change the commit author or committer.

## Enable the Git hook

Add the command below to the `prepare-commit-msg` Git hook script already used for the repository or user. Keep any other hook actions in that script.

```sh
#!/bin/sh
a agent hook attribution prepare-commit-msg "$1"
```

## What the hook records

The hook resolves the calling session using the provider environment and session record described in [session tracking](session-tracking.md). It reads the session's provider, model, and effort from armyknife's session record.

The previous `a agent attribution ...` form remains accepted during migration.

For a usable session record, it adds the provider's co-author identity and the recorded model identifier without normalization. Claude Code uses its `Claude Code` name and `noreply@anthropic.com` address; Codex uses `Codex` and `noreply@openai.com`. A non-empty, trailer-safe effort is included after the model. For example, the trailer has this general shape:

```text
Co-authored-by: Example Agent (sample-model) <agent@example.invalid>
```

If the session ID, session record, or usable model is unavailable, the commit message is left without added attribution. Commits without a matching agent session are unchanged. An identical co-author trailer is not duplicated; existing co-author and unrelated trailers are preserved. When attribution is added, legacy `AI-Tool`, `AI-Model`, and `AI-Model-Reason` trailers are removed.

If loading the session or replacing the message file fails, armyknife leaves the original message in place, writes a diagnostic to stderr, and lets Git continue.

Attribution records provider metadata only. The `a agent hook attribution pre-tool-use` command passes through a provider proxy response; it does not inspect or change command permissions. The implementation is in `src/commands/agent/attribution/mod.rs`.
