import { useCallback } from 'react'

import {
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import {
  type AsyncAction,
  type AsyncActionOutcome,
  isAsyncActionRunningStatus,
} from '#async-action-model'
import {
  type CommandExecution,
  createCommandCancel,
  executeCommands,
  followCommandRun,
} from '#command-execution'
import {
  type CommandRunTracker,
  createCommandRunTracker,
  type RunningCommand,
  type TodoTarget,
} from '#command-runs'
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
  todo?: TodoTarget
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

// The running record of these commands of this message, or else the one that
// finished last. A refused start of this page finishes before the run that
// caused it.
export function findCommandAction(
  actions: readonly AsyncAction[],
  { sessionId, messageText, commands }: Omit<CommandRequest, 'sessionTitle'>,
) {
  const records = actions.filter(
    (action) =>
      action.kind === 'command' &&
      action.sessionId === sessionId &&
      action.commandMessageText === messageText &&
      action.command === commandLabel(commands),
  )
  return (
    records.find((action) => isAsyncActionRunningStatus(action.status)) ??
    records.toSorted((a, b) => (b.completedAt ?? 0) - (a.completedAt ?? 0))[0]
  )
}

function finishedOutcome(
  response: CommandExecution,
  outputIndex: number | null = null,
): AsyncActionOutcome {
  const output = outputIndex === null ? {} : { commandOutputIndex: outputIndex }
  if ('cancelled' in response) {
    const delivery = response.undelivered === true ? { undelivered: true } : {}
    return { status: 'cancelledCommand', ...delivery, ...output }
  }
  return response.succeeded
    ? { status: 'ranCommand', ...output }
    : { status: 'commandFailed', exitCode: response.exitCode, ...output }
}

const failedOutcome = (error: Error): AsyncActionOutcome => ({
  status: 'commandFailed',
  error: error.message,
})

// The Cancel of one record. A retry is a new run with its own cancellation.
function cancellableRuns(tracker: CommandRunTracker, sessionId: string) {
  let current: ReturnType<typeof createCommandCancel> | undefined
  return {
    cancel: () => current?.cancel(),
    run: async <T>(
      onChange: (cancelling: boolean) => void,
      body: (started: (runId: string) => void) => PromiseLike<T>,
    ) => {
      const cancel = createCommandCancel(tracker, sessionId, onChange)
      current = cancel
      const result = await body(cancel.started)
      cancel.ended()
      return result
    },
  }
}

export function useCommandActions() {
  const { run } = useSessionOperations()
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  const commandRuns = useOptionalAsyncActionFeedback()?.commandRuns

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
    // Without the provider no record shows the outcome, so a long run may be
    // left unresolved.
    const tracker = commandRuns ?? createCommandRunTracker()
    const cancellable = cancellableRuns(tracker, sessionId)
    startAsyncAction({
      kind: 'command',
      sessionId,
      sessionTitle,
      command: commandLabel(commands),
      commandMessageText: messageText,
      onCancel: cancellable.cancel,
      run: async (setCancelling) => {
        const outcome = await cancellable.run(setCancelling, (started) =>
          executeCommands(run, tracker, request, started).match(
            async (response) =>
              finishedOutcome(
                response,
                (await onCommandExecuted?.(commands, outputStartIndex)) ?? null,
              ),
            failedOutcome,
          ),
        )
        onFinished?.(outcome)
        return outcome
      },
    })
  }

  // Records a run that this page did not start, without a toast.
  const followRunningCommand = useCallback(
    (running: RunningCommand) => {
      if (commandRuns === undefined) return
      const { sessionId, sessionTitle, messageText, commands } = running
      let listedRunId: string | null = running.runId
      const cancellable = cancellableRuns(commandRuns, sessionId)
      startAsyncAction({
        kind: 'command',
        sessionId,
        sessionTitle,
        command: commandLabel(commands),
        commandMessageText: messageText,
        createdAt: running.startedAt,
        showToast: false,
        onCancel: cancellable.cancel,
        run: (setCancelling) =>
          cancellable.run(setCancelling, (started) => {
            const runId = listedRunId
            listedRunId = null
            if (runId !== null) started(runId)
            const execution =
              // A retry runs the commands again.
              runId === null
                ? executeCommands(run, commandRuns, running, started)
                : followCommandRun(commandRuns, sessionId, runId)
            return execution.match(
              (response) => finishedOutcome(response),
              failedOutcome,
            )
          }),
      })
    },
    [commandRuns, run, startAsyncAction],
  )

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

  return { preview, execute, followRunningCommand, reportFailure }
}
