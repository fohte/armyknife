import { err, ok, Result, ResultAsync } from 'neverthrow'

import { jsonFromResponse, requestBufferedResponse } from '#api-requests'
import type { CommandRunTracker, TodoTarget } from '#command-runs'
import type { useSessionOperations } from '#session-operation-context'
import { requestPostJson } from '#session-operation-http'
import { createSessionOperation } from '#session-operations'

export type CommandExecution =
  | { cancelled: true; undelivered?: boolean }
  | { exitCode: number; succeeded: boolean }

type RunState =
  | { status: 'running' }
  | {
      status: 'finished'
      exitCode: number
      succeeded: boolean
    }
  | { status: 'failed'; error: string }
  | { status: 'cancelled'; undelivered?: boolean }

const MAX_NETWORK_FAILURES = 30
const RETRY_DELAY_MS = 1000

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isRunState(value: unknown): value is RunState {
  if (!isRecord(value)) return false
  switch (value['status']) {
    case 'running':
    case 'cancelled':
      return true
    case 'finished':
      return (
        typeof value['exitCode'] === 'number' &&
        typeof value['succeeded'] === 'boolean'
      )
    case 'failed':
      return typeof value['error'] === 'string'
    default:
      return false
  }
}

function invalidResponse() {
  return new Error('The server returned an invalid response')
}

function runUrl(sessionId: string, runId: string) {
  return `/api/sessions/${encodeURIComponent(sessionId)}/commands/runs/${encodeURIComponent(runId)}`
}

// The server holds each request until the command finishes or a while passes.
async function fetchRunState(url: string): Promise<Result<RunState, Error>> {
  let failures = 0
  for (;;) {
    const received = await requestBufferedResponse(url)
    // A proxy in front of watch-web answers 502 while watch-web restarts.
    const unreachable = received.isErr() || received.value.status === 502
    if (unreachable) failures += 1
    if (!unreachable || failures >= MAX_NETWORK_FAILURES) {
      return received.isOk()
        ? await jsonFromResponse(received.value, isRunState)
        : err(received.error)
    }
    await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY_MS))
  }
}

// After a `running` reply, asks again only once the run leaves the list of
// running commands, so that a long command does not keep a connection busy.
async function waitForRun(
  tracker: CommandRunTracker,
  sessionId: string,
  runId: string,
  seenList: number,
): Promise<Result<CommandExecution, Error>> {
  const url = runUrl(sessionId, runId)
  let seen = seenList
  for (;;) {
    const state = await fetchRunState(url)
    if (state.isErr()) return err(state.error)
    if (state.value.status === 'failed') {
      return err(new Error(state.value.error))
    }
    if (state.value.status === 'cancelled') {
      return ok(
        state.value.undelivered === true
          ? { cancelled: true, undelivered: true }
          : { cancelled: true },
      )
    }
    if (state.value.status === 'finished') {
      const { exitCode, succeeded } = state.value
      return ok({ exitCode, succeeded })
    }
    seen = await tracker.unlisted(runId, seen)
  }
}

export function executeCommands(
  run: ReturnType<typeof useSessionOperations>['run'],
  tracker: CommandRunTracker,
  request: {
    sessionId: string
    messageText: string
    commands: readonly string[]
    todo?: TodoTarget
  },
  onStarted?: (runId: string) => void,
): ResultAsync<CommandExecution, Error> {
  const { sessionId, messageText, commands, todo } = request
  const execute = async (): Promise<Result<CommandExecution, Error>> => {
    const operation = createSessionOperation(sessionId, 'commands/execute', {
      messageText,
      commands,
      ...(todo === undefined ? {} : { todo }),
    })
    if (operation.isErr()) return err(operation.error)
    const begun = tracker.begin(request)
    const started = await run(operation.value)
    const runId =
      started.isOk() &&
      isRecord(started.value) &&
      typeof started.value['runId'] === 'string'
        ? started.value['runId']
        : null
    begun(runId)
    if (started.isErr()) return err(started.error)
    if (runId === null) return err(invalidResponse())
    onStarted?.(runId)
    return waitForRun(tracker, sessionId, runId, 0)
  }
  return new ResultAsync(execute())
}

// Follows a run that was started elsewhere, or before the page was loaded.
export function followCommandRun(
  tracker: CommandRunTracker,
  sessionId: string,
  runId: string,
): ResultAsync<CommandExecution, Error> {
  const follow = async () =>
    waitForRun(tracker, sessionId, runId, await tracker.unlisted(runId, 0))
  return new ResultAsync(follow())
}

/**
 * Cancel of one run. It may be pressed before the run ID is known, and the run
 * may be cancelled from another page.
 */
export function createCommandCancel(
  tracker: CommandRunTracker,
  sessionId: string,
  onChange: (cancelling: boolean) => void,
) {
  let runId: string | null = null
  let pressed = false
  let listed = false
  let shown = false
  let unwatch = () => {}

  const report = () => {
    if (shown === (pressed || listed)) return
    shown = pressed || listed
    onChange(shown)
  }
  const send = async (id: string) => {
    const sent = await requestPostJson(
      `${runUrl(sessionId, id)}/cancel`,
      isRecord,
    )
    if (sent.isOk()) return
    console.warn('Failed to cancel the command', sent.error)
    pressed = false
    report()
  }

  return {
    cancel: () => {
      if (shown) return
      pressed = true
      report()
      if (runId !== null) void send(runId)
    },
    started: (id: string) => {
      runId = id
      unwatch = tracker.watch(id, (run) => {
        listed = run.cancelling
        report()
      })
      if (pressed) void send(id)
    },
    ended: () => {
      unwatch()
    },
  }
}
