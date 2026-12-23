import { err, ok, Result, ResultAsync } from 'neverthrow'

import { jsonFromResponse, requestBufferedResponse } from '#api-requests'
import type { useSessionOperations } from '#session-operation-context'
import { createSessionOperation } from '#session-operations'

export type CommandExecution = {
  exitCode: number
  succeeded: boolean
  timedOut: boolean
}

type RunState =
  | { status: 'running' }
  | ({ status: 'finished' } & CommandExecution)
  | { status: 'failed'; error: string }

const MAX_NETWORK_FAILURES = 30
const RETRY_DELAY_MS = 1000

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isRunState(value: unknown): value is RunState {
  if (!isRecord(value)) return false
  switch (value['status']) {
    case 'running':
      return true
    case 'finished':
      return (
        typeof value['exitCode'] === 'number' &&
        typeof value['succeeded'] === 'boolean' &&
        typeof value['timedOut'] === 'boolean'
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

// The server holds each request until the command finishes or a while passes,
// so only a network error needs a pause before asking again.
async function waitForRun(
  url: string,
): Promise<Result<CommandExecution, Error>> {
  let failures = 0
  for (;;) {
    const received = await requestBufferedResponse(url)
    if (received.isErr()) {
      failures += 1
      if (failures >= MAX_NETWORK_FAILURES) return err(received.error)
      await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY_MS))
      continue
    }
    failures = 0
    const state = await jsonFromResponse(received.value, isRunState)
    if (state.isErr()) return err(state.error)
    if (state.value.status === 'failed') {
      return err(new Error(state.value.error))
    }
    if (state.value.status === 'finished') {
      const { exitCode, succeeded, timedOut } = state.value
      return ok({ exitCode, succeeded, timedOut })
    }
  }
}

export function executeCommands(
  run: ReturnType<typeof useSessionOperations>['run'],
  request: {
    sessionId: string
    messageText: string
    commands: readonly string[]
  },
): ResultAsync<CommandExecution, Error> {
  const { sessionId, messageText, commands } = request
  const execute = async (): Promise<Result<CommandExecution, Error>> => {
    const operation = createSessionOperation(sessionId, 'commands/execute', {
      messageText,
      commands,
    })
    if (operation.isErr()) return err(operation.error)
    const started = await run(operation.value)
    if (started.isErr()) return err(started.error)
    const value = started.value
    if (!isRecord(value) || typeof value['runId'] !== 'string') {
      return err(invalidResponse())
    }
    return waitForRun(
      `/api/sessions/${encodeURIComponent(sessionId)}/commands/runs/${encodeURIComponent(value['runId'])}`,
    )
  }
  return new ResultAsync(execute())
}
