import type { SessionEngine } from '#new-session-api'
import type { CloseWorktreeChecks } from '#session-operation-types'

export type AsyncActionStatus =
  | 'reviewDocumentActionRunning'
  | 'reviewDocumentActionSucceeded'
  | 'reviewDocumentActionFailed'
  | 'prConflict'
  | 'draftConflict'
  | 'runningCommand'
  | 'ranCommand'
  | 'commandFailed'
  | 'commandTimedOut'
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
  | 'launching'
  | 'launched'
  | 'launchFailed'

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
    | 'review_document'
    | 'launch'
  status: AsyncActionStatus
  command?: string
  initialMessage?: string
  engine?: SessionEngine
  repo?: string
  reviewDocumentAction?: string
  commandOutputIndex?: number
  exitCode?: number
  pullRequestNumber?: number
  pullRequestOwner?: string
  pullRequestRepo?: string
  pullRequestHeadSha?: string
  timelineIndex?: number
  message?: string
  error?: string
  retryable?: boolean
  discardable?: boolean
  checks?: CloseWorktreeChecks
  createdAt: number
  completedAt?: number
}

export type AsyncActionOutcome =
  | { status: 'reviewDocumentActionSucceeded' }
  | {
      status: 'reviewDocumentActionFailed'
      error: string
      retryable?: boolean
    }
  | { status: 'prConflict'; message: string }
  | { status: 'draftConflict'; message: string }
  | {
      status: 'ranCommand' | 'commandTimedOut'
      commandOutputIndex?: number
    }
  | {
      status: 'commandFailed'
      exitCode?: number
      error?: string
      commandOutputIndex?: number
    }
  | { status: 'merged' | 'alreadyMerged' | 'queued'; message?: string }
  | { status: 'closed' | 'rewound' }
  | { status: 'resumeRetried' }
  | { status: 'launched' }
  | { status: 'launchFailed'; error: string }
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
  initialMessage?: string
  engine?: SessionEngine
  repo?: string
  reviewDocumentAction?: AsyncAction['reviewDocumentAction']
  pullRequestNumber?: number
  pullRequestOwner?: string
  pullRequestRepo?: string
  pullRequestHeadSha?: string
  timelineIndex?: number
  createdAt?: number
  run: () => Promise<AsyncActionOutcome>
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
      kind: 'launch'
      onOpenSession: () => void
    })
  | (StartAsyncActionBaseOptions & {
      kind: Exclude<AsyncAction['kind'], 'launch'>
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
    status === 'commandFailed' ||
    status === 'commandTimedOut' ||
    status === 'reviewDocumentActionFailed' ||
    status === 'prConflict' ||
    status === 'draftConflict' ||
    status === 'launchFailed'
  )
}

export function isAsyncActionRunningStatus(status: AsyncActionStatus) {
  return (
    status === 'merging' ||
    status === 'closing' ||
    status === 'deleting' ||
    status === 'rewinding' ||
    status === 'retryingResume' ||
    status === 'runningCommand' ||
    status === 'reviewDocumentActionRunning' ||
    status === 'launching'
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
    case 'review_document':
      return 'reviewDocumentActionRunning'
    case 'launch':
      return 'launching'
  }
}
