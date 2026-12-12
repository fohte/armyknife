# Logging

armyknife writes structured logs for diagnosing command and background workflow failures. For feature-specific investigation steps, see [auto-compact](agent/auto-compact.md) and [sweep](agent/sweep.md).

## Where logs go

```text
~/.cache/armyknife/logs/armyknife.log.YYYY-MM-DD (release builds)
~/.cache/armyknife-dev/logs/armyknife.log.YYYY-MM-DD (development builds)
```

Files rotate daily, with the latest 7 retained. Logging initialization failures are ignored so an unavailable cache directory does not prevent a command from running.

## Controlling the level

Set `ARMYKNIFE_LOG` to `off`, `error`, `info` (the default), or `debug`. `error` records errors only; `debug` includes verbose diagnostic events. The value also accepts `tracing-subscriber` filter directives such as `armyknife=debug,info` for module-specific levels.

## Log format

Each line is a JSON object. The formatter includes a timestamp, level, target, and current span; event fields are flattened into the same object. Additional fields vary by event.

```json
{
  "timestamp": "2025-01-02T03:04:05.000000Z",
  "level": "INFO",
  "event": "agent.auto_compact.schedule.start",
  "session": "sample-session",
  "target": "a::commands::agent::auto_compact::schedule",
  "span": { "run_id": "abcd1234", "name": "agent.auto_compact.schedule" }
}
```

## Querying with jq

```sh
LOG="$HOME/.cache/armyknife/logs/armyknife.log.$(date +%F)"

# Events grouped under one run
jq -c 'select(.span.run_id == "abcd1234")' "$LOG"

# Events for one session
jq -c 'select(.session == "sample-session")' "$LOG"

# Events from one subsystem
jq -c 'select((.event // "") | startswith("agent.auto_compact"))' "$LOG"

# Follow the current log
tail -F "$LOG" | jq -c .
```

## Adding events

Search `src/` for existing event fields with `rg -n 'event\s*=' src`. Add event names as fully qualified `<area>.<verb>` values, and match `<area>` to the span name so `startswith("<area>")` on `event` and `.span.name == "<area>"` select the same events. Keep filterable values in structured fields; use `%expr` (`Display`) instead of `?expr` (`Debug`) when the value needs stable filtering. When a workflow needs correlated events, create a span at its entry point with a short `run_id`; use one event per independently useful concern.
