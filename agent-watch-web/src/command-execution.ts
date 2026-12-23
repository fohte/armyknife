import { err, ok, ResultAsync } from 'neverthrow'

import type { useSessionOperations } from '#session-operation-context'
import { createSessionOperation } from '#session-operations'

export type CommandExecution = {
  exitCode: number
  succeeded: boolean
  timedOut: boolean
}

function isCommandExecution(value: unknown): value is CommandExecution {
  return (
    typeof value === 'object' &&
    value !== null &&
    'exitCode' in value &&
    typeof value.exitCode === 'number' &&
    'succeeded' in value &&
    typeof value.succeeded === 'boolean' &&
    'timedOut' in value &&
    typeof value.timedOut === 'boolean'
  )
}

export function executeCommands(
  run: ReturnType<typeof useSessionOperations>['run'],
  request: {
    sessionId: string
    messageText: string
    commands: readonly string[]
  },
): ResultAsync<CommandExecution, Error> {
  return createSessionOperation(request.sessionId, 'commands/execute', {
    messageText: request.messageText,
    commands: [...request.commands],
  })
    .asyncAndThen((operation) => new ResultAsync(run(operation)))
    .andThen((response) =>
      isCommandExecution(response)
        ? ok(response)
        : err(new Error('The server returned an invalid response')),
    )
}
