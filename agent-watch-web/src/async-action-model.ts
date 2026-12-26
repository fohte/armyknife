import type { SessionEngine } from '#new-session-api'
import type { CloseWorktreeChecks } from '#session-operation-types'

export type AsyncActionStatus =
  | 'reviewDocumentActionRunning'
  | 'reviewDocumentActionSucceeded'
  | 'reviewDocumentActionFailed'
  | 'prConflict'
  | 'draftConflict'
  | 'editorUnsaved'
  | 'editorUnresponsive'
  | 'runningCommand'
  | 'cancellingCommand'
  | 'cancelledCommand'
  | 'ranCommand'
  | 'commandFailed'
  | 'merging'
  | 'merged'
  | 'alreadyMerged'
  | 'queued'
  | 'mergeFailed'
  | 'closing'
  | 'closed'
  | 'closeFailed'
  | 'deleting'
  | 'deleteChanged'
  | 'deleteBlocked'
  | 'deleteFailed'
  | 'rewinding'
  | 'rewound'
  | 'rewindFailed'
  | 'retryingResume'
  | 'resumeRetried'
  | 'resumeRetryFailed'
  | 'undeliveredMessageActionRunning'
  | 'undeliveredMessageActionFailed'
  | 'sendingMessage'
  | 'messageSent'
  | 'sendMessageFailed'
  | 'cancellingMessage'
  | 'messageCancelled'
  | 'cancelMessageFailed'
  | 'launching'
  | 'launched'
  | 'launchFailed'
  | 'untilDoneResumed'
  | 'untilDoneFailed'
  | 'untilDoneNotifying'
  | 'untilDoneSet'
  | 'restartingAll'
  | 'restartedAll'
  | 'restartAllPartial'
  | 'restartAllFailed'
  | 'cancelingAllRestarts'
  | 'canceledAllRestarts'
  | 'cancelAllRestartsPartial'
  | 'cancelAllRestartsFailed'
  | 'settingWorkType'
  | 'workTypeSet'
  | 'workTypeFailed'
  | 'sessionTaskRunning'
  | 'sessionTaskSet'
  | 'sessionTaskFailed'

export type AsyncActionNote = {
  tone: 'body' | 'error' | 'muted'
  text: string
}

// What a finished action did, and the GitHub issue or pull request it did it to.
export type AsyncActionResult = {
  did: string
  // `owner/repo#number`
  reference: string
  url: string
}

export type AsyncAction = {
  id: number
  sessionId: string
  sessionTitle: string
  kind:
    | 'merge'
    | 'close'
    | 'discard'
    | 'command'
    | 'rewind'
    | 'resume_retry'
    | 'undelivered_message'
    | 'send_held_message'
    | 'cancel_held_message'
    | 'review_document'
    | 'launch'
    | 'until_done'
    | 'restart_all'
    | 'cancel_all_restarts'
    | 'work_type'
    | 'session_task'
  status: AsyncActionStatus
  command?: string
  // The held or queued message that the action is on.
  queuedPromptId?: string
  // The message the command is written in.
  commandMessageText?: string
  // When the action was retried.
  restartedAt?: number
  initialMessage?: string
  engine?: SessionEngine
  repo?: string
  reviewDocumentAction?: string
  reviewDocumentId?: string
  result?: AsyncActionResult
  commandOutputIndex?: number
  // The session does not receive the result of the command.
  undelivered?: boolean
  exitCode?: number
  pullRequestNumber?: number
  pullRequestOwner?: string
  pullRequestRepo?: string
  pullRequestHeadSha?: string
  // Epoch ms that places the result line in the conversation instead of createdAt.
  positionedAt?: number
  untilDoneTarget?: string
  // Shown in place of the session title.
  sessionLabel?: string
  // The wait ended because a pull request got changes requested.
  changesRequested?: boolean
  workTypeName?: string
  // Heading while running, when the status alone does not say what runs.
  runningTitle?: string
  // Heading of a result that depends on what happened.
  title?: string
  notes?: AsyncActionNote[]
  message?: string
  error?: string
  retryable?: boolean
  discardable?: boolean
  checks?: CloseWorktreeChecks
  createdAt: number
  completedAt?: number
}

export type UntilDoneActionRecord = Pick<
  AsyncAction,
  | 'sessionId'
  | 'sessionTitle'
  | 'sessionLabel'
  | 'untilDoneTarget'
  | 'changesRequested'
  | 'status'
  | 'createdAt'
  | 'error'
> & {
  kind: 'until_done'
  status: 'untilDoneSet' | 'untilDoneResumed' | 'untilDoneFailed'
  onOpenSession: () => void
}

export type RecordUntilDoneActionsOptions = {
  showToast?: boolean
}

export type AsyncActionOutcome =
  | { status: 'reviewDocumentActionSucceeded'; result?: AsyncActionResult }
  | {
      status: 'reviewDocumentActionFailed'
      error: string
      retryable?: boolean
    }
  | { status: 'prConflict'; message: string }
  | { status: 'draftConflict'; message: string }
  | { status: 'editorUnsaved' | 'editorUnresponsive' }
  | {
      status: 'ranCommand' | 'cancelledCommand'
      commandOutputIndex?: number
      undelivered?: boolean
    }
  | {
      status: 'commandFailed'
      exitCode?: number
      error?: string
      retryable?: boolean
      commandOutputIndex?: number
    }
  | { status: 'merged' | 'alreadyMerged' | 'queued'; message?: string }
  | { status: 'closed' | 'rewound' }
  | { status: 'resumeRetried' }
  | {
      status: 'undeliveredMessageActionFailed'
      error: string
      retryable?: boolean
    }
  | { status: 'messageSent' | 'messageCancelled' }
  | {
      status: 'sendMessageFailed' | 'cancelMessageFailed'
      error: string
      retryable?: boolean
    }
  | { status: 'launched' }
  | { status: 'launchFailed'; error: string }
  | { status: 'untilDoneResumed' }
  | { status: 'untilDoneFailed'; error: string }
  | { status: 'restartedAll'; title: string; notes: AsyncActionNote[] }
  | { status: 'canceledAllRestarts'; message: string }
  | { status: 'workTypeSet' }
  | { status: 'workTypeFailed'; error: string }
  | {
      status: 'sessionTaskSet' | 'sessionTaskFailed'
      title: string
      notes: AsyncActionNote[]
    }
  | {
      status: 'restartAllPartial'
      title: string
      notes: AsyncActionNote[]
      retryable: false
    }
  | {
      status: 'cancelAllRestartsPartial'
      message: string
      error: string
      retryable: false
    }
  | {
      status: 'restartAllFailed' | 'cancelAllRestartsFailed'
      error: string
    }
  | {
      status:
        'mergeFailed' | 'closeFailed' | 'rewindFailed' | 'resumeRetryFailed'
      error: string
      checks?: CloseWorktreeChecks
    }
  | {
      status: 'deleteChanged' | 'deleteBlocked' | 'deleteFailed'
      error: string
      message?: string
      checks?: CloseWorktreeChecks
    }

type StartAsyncActionBaseOptions = {
  sessionId: string
  sessionTitle: string
  command?: string
  queuedPromptId?: string
  commandMessageText?: string
  initialMessage?: string
  engine?: SessionEngine
  repo?: string
  reviewDocumentAction?: AsyncAction['reviewDocumentAction']
  reviewDocumentId?: string
  pullRequestNumber?: number
  pullRequestOwner?: string
  pullRequestRepo?: string
  pullRequestHeadSha?: string
  positionedAt?: number
  untilDoneTarget?: string
  workTypeName?: string
  runningTitle?: string
  createdAt?: number
  showToast?: boolean
  // `setCancelling` switches a running command between running and cancelling.
  run: (
    setCancelling: (cancelling: boolean) => void,
  ) => Promise<AsyncActionOutcome>
  // Passing it also lets the toast leave while the action runs, and come back
  // with the result.
  onCancel?: () => void
  onRetry?: (retry: () => void, actionId: number) => void
  onCloseKeepWorktree?: () => void
  onOpenInTerminal?: () => void
  replacesActionId?: number
  discardable?: boolean
  onDiscardChanges?: (action: AsyncAction) => void
  onReviewDiscardAgain?: (action: AsyncAction) => void
  onOpenDraftConflict?: () => void
}

export type StartAsyncActionOptions =
  | (StartAsyncActionBaseOptions & {
      kind: 'launch' | 'until_done' | 'session_task'
      onOpenSession: () => void
    })
  | (StartAsyncActionBaseOptions & {
      kind: Exclude<
        AsyncAction['kind'],
        'launch' | 'until_done' | 'session_task'
      >
    })

export function isAsyncActionFailureStatus(status: AsyncActionStatus) {
  return (
    status === 'mergeFailed' ||
    status === 'closeFailed' ||
    status === 'deleteChanged' ||
    status === 'deleteBlocked' ||
    status === 'deleteFailed' ||
    status === 'rewindFailed' ||
    status === 'resumeRetryFailed' ||
    status === 'undeliveredMessageActionFailed' ||
    status === 'sendMessageFailed' ||
    status === 'cancelMessageFailed' ||
    status === 'commandFailed' ||
    status === 'reviewDocumentActionFailed' ||
    status === 'prConflict' ||
    status === 'draftConflict' ||
    status === 'editorUnsaved' ||
    status === 'editorUnresponsive' ||
    status === 'launchFailed' ||
    status === 'untilDoneFailed' ||
    status === 'restartAllPartial' ||
    status === 'restartAllFailed' ||
    status === 'cancelAllRestartsPartial' ||
    status === 'cancelAllRestartsFailed' ||
    status === 'workTypeFailed' ||
    status === 'sessionTaskFailed'
  )
}

export function hasShowOutputButton(status: AsyncActionStatus) {
  return status === 'commandFailed'
}

export function isAsyncActionRunningStatus(status: AsyncActionStatus) {
  return (
    status === 'merging' ||
    status === 'closing' ||
    status === 'deleting' ||
    status === 'rewinding' ||
    status === 'retryingResume' ||
    status === 'undeliveredMessageActionRunning' ||
    status === 'sendingMessage' ||
    status === 'cancellingMessage' ||
    status === 'runningCommand' ||
    status === 'cancellingCommand' ||
    status === 'reviewDocumentActionRunning' ||
    status === 'launching' ||
    status === 'untilDoneNotifying' ||
    status === 'restartingAll' ||
    status === 'cancelingAllRestarts' ||
    status === 'settingWorkType' ||
    status === 'sessionTaskRunning'
  )
}

export function formatAsyncActionTime(timestamp: number) {
  const date = new Date(timestamp)
  return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`
}

export function runningStatusFor(kind: AsyncAction['kind']): AsyncActionStatus {
  switch (kind) {
    case 'merge':
      return 'merging'
    case 'close':
      return 'closing'
    case 'discard':
      return 'deleting'
    case 'command':
      return 'runningCommand'
    case 'rewind':
      return 'rewinding'
    case 'resume_retry':
      return 'retryingResume'
    case 'undelivered_message':
      return 'undeliveredMessageActionRunning'
    case 'send_held_message':
      return 'sendingMessage'
    case 'cancel_held_message':
      return 'cancellingMessage'
    case 'review_document':
      return 'reviewDocumentActionRunning'
    case 'launch':
      return 'launching'
    case 'until_done':
      return 'untilDoneNotifying'
    case 'restart_all':
      return 'restartingAll'
    case 'cancel_all_restarts':
      return 'cancelingAllRestarts'
    case 'work_type':
      return 'settingWorkType'
    case 'session_task':
      return 'sessionTaskRunning'
  }
}
