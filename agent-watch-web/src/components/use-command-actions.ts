import { useAsyncActionStarter } from '#async-action-feedback'
import type { AsyncAction, AsyncActionOutcome } from '#async-action-model'
import { executeCommands } from '#command-execution'
import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { useSessionOperations } from '#session-operation-context'
import { createSessionOperation } from '#session-operations'

type CommandRequest = {
  sessionId: string
  sessionTitle: string
  messageText: string
  commands: readonly string[]
}

type CommandCallbacks = {
  onCommandExecuted?: CommandOutputRefresh | undefined
  onCommandStarted?: CommandOutputStart | undefined
  onFinished?: (outcome: AsyncActionOutcome) => void
}

function isCommandPreview(value: unknown): value is { cwd: string } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'cwd' in value &&
    typeof value.cwd === 'string'
  )
}

const commandLabel = (commands: readonly string[]) => commands.join('\n')

// The newest record of these commands of this message.
export function findCommandAction(
  actions: readonly AsyncAction[],
  { sessionId, messageText, commands }: Omit<CommandRequest, 'sessionTitle'>,
) {
  return actions.find(
    (action) =>
      action.kind === 'command' &&
      action.sessionId === sessionId &&
      action.commandMessageText === messageText &&
      action.command === commandLabel(commands),
  )
}

export function useCommandActions() {
  const { run } = useSessionOperations()
  const startAsyncAction = useAsyncActionStarter(() => undefined)

  const preview = (
    { sessionId, messageText, commands }: CommandRequest,
    onCwd: (cwd: string) => void,
    onError: (error: Error) => void,
  ) => {
    createSessionOperation(sessionId, 'commands/preview', {
      messageText,
      commands: [...commands],
    }).match((operation) => {
      void run(operation).then((result) => {
        result.match((response) => {
          if (isCommandPreview(response)) onCwd(response.cwd)
          else onError(new Error('The server returned an invalid response'))
        }, onError)
      })
    }, onError)
  }

  const execute = (
    request: CommandRequest,
    { onCommandExecuted, onCommandStarted, onFinished }: CommandCallbacks,
  ) => {
    const { sessionId, sessionTitle, messageText, commands } = request
    const outputStartIndex = onCommandStarted?.() ?? null
    startAsyncAction({
      kind: 'command',
      sessionId,
      sessionTitle,
      command: commandLabel(commands),
      commandMessageText: messageText,
      run: async () => {
        const outcome = await executeCommands(run, request).match(
          async (response): Promise<AsyncActionOutcome> => {
            const index =
              (await onCommandExecuted?.(commands, outputStartIndex)) ?? null
            const output = index === null ? {} : { commandOutputIndex: index }
            return response.timedOut
              ? { status: 'commandTimedOut', ...output }
              : response.succeeded
                ? { status: 'ranCommand', ...output }
                : {
                    status: 'commandFailed',
                    exitCode: response.exitCode,
                    ...output,
                  }
          },
          (error): Promise<AsyncActionOutcome> =>
            Promise.resolve({ status: 'commandFailed', error: error.message }),
        )
        onFinished?.(outcome)
        return outcome
      },
    })
  }

  // Shows the toast of a failed run for a command that was never run.
  const reportFailure = (
    { sessionId, sessionTitle, messageText, commands }: CommandRequest,
    error: Error,
  ) => {
    startAsyncAction({
      kind: 'command',
      sessionId,
      sessionTitle,
      command: commandLabel(commands),
      commandMessageText: messageText,
      run: () =>
        Promise.resolve({
          status: 'commandFailed',
          error: error.message,
          retryable: false,
        }),
    })
  }

  return { preview, execute, reportFailure }
}
