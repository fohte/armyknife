import { createContext } from 'react'

import type {
  AsyncAction,
  RecordUntilDoneActionsOptions,
  StartAsyncActionOptions,
  UntilDoneActionRecord,
} from '#async-action-model'
import type { CommandRunTracker } from '#command-runs'

export type AsyncActionRetryUpdate = Pick<
  StartAsyncActionOptions,
  'run' | 'onRetry' | 'pullRequestHeadSha'
>

export type AsyncActionFeedbackValue = {
  actions: readonly AsyncAction[]
  commandRuns: CommandRunTracker
  toastIds: readonly number[]
  activityOpen: boolean
  activityPosition: { left: number; bottom: number } | null
  toastBottomOffset: number | null
  setToastBottomOffset: (offset: number | null) => void
  pendingMergeRetryActionIds: readonly number[]
  pendingCommandOutputActionIds: readonly number[]
  activeMergeRetryConfirmationActionId: number | null
  pendingOpenDraftActionId: number | null
  start: (options: StartAsyncActionOptions) => number
  recordUntilDoneActions: (
    records: readonly UntilDoneActionRecord[],
    options?: RecordUntilDoneActionsOptions,
  ) => void
  retry: (id: number) => void
  retryWith: (id: number, update: AsyncActionRetryUpdate) => void
  requestMergeRetryConfirmation: (id: number) => void
  consumeMergeRetryConfirmation: (id: number) => void
  finishMergeRetryConfirmation: (id: number) => void
  requestCommandOutput: (id: number) => void
  consumeCommandOutput: (id: number) => void
  requestOpenDraft: (id: number) => void
  consumeOpenDraft: () => void
  dismissToast: (id: number) => void
  presentToast: (id: number) => void
  cancel: (id: number) => void
  clearFinished: () => void
  openActivity: (actionId?: number, anchor?: HTMLElement) => void
  closeActivity: () => void
  closeWithWorktree: (id: number) => void
  discardChanges: (id: number) => void
  reviewDiscardAgain: (id: number) => void
  openInTerminal: (id: number) => void
  openSession: (id: number) => void
  openDraftConflict: (id: number) => void
}

export const AsyncActionFeedbackContext =
  createContext<AsyncActionFeedbackValue | null>(null)
