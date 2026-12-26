import type { ReactNode } from 'react'
import { useCallback, useEffect, useRef, useState } from 'react'

import { createCloseActionHandlers } from '#async-action-close-handlers'
import {
  AsyncActionFeedbackContext,
  type AsyncActionRetryUpdate,
} from '#async-action-feedback-context'
import { useRecordUntilDoneActions } from '#async-action-feedback-record-until-done'
import {
  type AsyncAction,
  isAsyncActionRunningStatus,
  runningStatusFor,
  type StartAsyncActionOptions,
} from '#async-action-model'
import { createAsyncAction, finishAsyncAction } from '#async-action-record'
import { createCommandRunTracker } from '#command-runs'
import { AsyncActionFeedbackHost } from '#components/async-action-feedback-host'

export {
  useAsyncActionStarter,
  useHasFailedAsyncAction,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback-hooks'
export type {
  AsyncAction,
  AsyncActionOutcome,
  AsyncActionStatus,
  RecordUntilDoneActionsOptions,
  StartAsyncActionOptions,
  UntilDoneActionRecord,
} from '#async-action-model'
export {
  formatAsyncActionTime,
  isAsyncActionFailureStatus,
  isAsyncActionRunningStatus,
} from '#async-action-model'

const AUTO_DISMISS_MS = 5_000

export function AsyncActionFeedbackProvider({
  children,
}: {
  children: ReactNode
}) {
  const [actions, setActions] = useState<AsyncAction[]>([])
  const [toastIds, setToastIds] = useState<number[]>([])
  const [activityOpen, setActivityOpen] = useState(false)
  const [activityPosition, setActivityPosition] = useState<{
    left: number
    bottom: number
  } | null>(null)
  const [toastBottomOffset, setToastBottomOffset] = useState<number | null>(
    null,
  )
  const [pendingMergeRetryActionIds, setPendingMergeRetryActionIds] = useState<
    number[]
  >([])
  const [pendingCommandOutputActionIds, setPendingCommandOutputActionIds] =
    useState<number[]>([])
  const [
    activeMergeRetryConfirmationActionId,
    setActiveMergeRetryConfirmationActionId,
  ] = useState<number | null>(null)
  const [pendingOpenDraftActionId, setPendingOpenDraftActionId] = useState<
    number | null
  >(null)
  const [selectedActionId, setSelectedActionId] = useState<number | null>(null)
  const [commandRuns] = useState(createCommandRunTracker)
  const nextId = useRef(0)
  const runs = useRef(new Map<number, StartAsyncActionOptions['run']>())
  const cancelHandlers = useRef(new Map<number, () => void>())
  const retryHandlers = useRef(
    new Map<number, (retry: () => void, actionId: number) => void>(),
  )
  const closeActionHandlers = useRef(createCloseActionHandlers())
  const openSessionHandlers = useRef(new Map<number, () => void>())
  const draftConflictHandlers = useRef(new Map<number, () => void>())
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>())

  const removeActionResources = useCallback((id: number) => {
    runs.current.delete(id)
    const timer = timers.current.get(id)
    if (timer !== undefined) clearTimeout(timer)
    timers.current.delete(id)
    cancelHandlers.current.delete(id)
    retryHandlers.current.delete(id)
    closeActionHandlers.current.delete(id)
    openSessionHandlers.current.delete(id)
    draftConflictHandlers.current.delete(id)
  }, [])

  const dismissToast = useCallback((id: number) => {
    const timer = timers.current.get(id)
    if (timer !== undefined) clearTimeout(timer)
    timers.current.delete(id)
    setToastIds((current) => current.filter((toastId) => toastId !== id))
  }, [])

  const presentToast = useCallback((id: number) => {
    setToastIds((current) =>
      current.includes(id) ? current : [id, ...current],
    )
  }, [])

  const cancel = useCallback((id: number) => {
    cancelHandlers.current.get(id)?.()
  }, [])

  const runAction = useCallback(
    async (
      id: number,
      run: StartAsyncActionOptions['run'],
      showToast = true,
    ) => {
      const stopTimer = () => {
        clearTimeout(timers.current.get(id))
        timers.current.delete(id)
      }
      const dismissLater = () => {
        const timer = setTimeout(() => {
          dismissToast(id)
        }, AUTO_DISMISS_MS)
        timers.current.set(id, timer)
      }
      const addToast = () => {
        setToastIds((current) =>
          current.includes(id) ? current : [id, ...current],
        )
      }
      // A command can run longer than a toast should stay, so its toast leaves
      // while it runs and comes back with the result.
      const cancellable = cancelHandlers.current.has(id)
      stopTimer()
      if (showToast) {
        addToast()
        if (cancellable) dismissLater()
      }
      setActions((current) =>
        current.map((action) => {
          if (action.id !== id) return action
          const next: AsyncAction = {
            ...action,
            status: runningStatusFor(action.kind),
          }
          if (!isAsyncActionRunningStatus(action.status)) {
            next.restartedAt = Date.now()
          }
          delete next.error
          delete next.retryable
          delete next.message
          delete next.title
          delete next.notes
          delete next.checks
          delete next.completedAt
          return next
        }),
      )
      const outcome = await run((cancelling) => {
        const status = cancelling ? 'cancellingCommand' : 'runningCommand'
        setActions((current) =>
          current.map((action) =>
            action.id === id && isAsyncActionRunningStatus(action.status)
              ? { ...action, status }
              : action,
          ),
        )
      })
      const completedAt = Date.now()
      setActions((current) =>
        current.map((action) =>
          action.id === id
            ? finishAsyncAction(action, outcome, completedAt)
            : action,
        ),
      )
      if (showToast && cancellable) {
        stopTimer()
        addToast()
      }
      // The toast of a session task can be presented while the action runs.
      if (
        (showToast || outcome.status === 'sessionTaskSet') &&
        (outcome.status === 'sessionTaskSet' ||
          outcome.status === 'merged' ||
          outcome.status === 'alreadyMerged' ||
          outcome.status === 'queued' ||
          outcome.status === 'closed' ||
          outcome.status === 'rewound' ||
          outcome.status === 'resumeRetried' ||
          outcome.status === 'ranCommand' ||
          outcome.status === 'cancelledCommand' ||
          outcome.status === 'reviewDocumentActionSucceeded' ||
          outcome.status === 'untilDoneResumed' ||
          outcome.status === 'messageSent' ||
          outcome.status === 'messageCancelled' ||
          outcome.status === 'launched' ||
          outcome.status === 'restartedAll' ||
          outcome.status === 'canceledAllRestarts' ||
          outcome.status === 'workTypeSet')
      ) {
        dismissLater()
      }
    },
    [dismissToast],
  )

  const start = useCallback(
    (options: StartAsyncActionOptions) => {
      const id = nextId.current++
      const replacedActionId = options.replacesActionId
      if (replacedActionId !== undefined) {
        removeActionResources(replacedActionId)
      }
      runs.current.set(id, options.run)
      if (options.onRetry !== undefined) {
        retryHandlers.current.set(id, options.onRetry)
      }
      if (options.onCancel !== undefined) {
        cancelHandlers.current.set(id, options.onCancel)
      }
      closeActionHandlers.current.register(id, options)
      if (
        options.kind === 'launch' ||
        options.kind === 'until_done' ||
        options.kind === 'session_task'
      ) {
        openSessionHandlers.current.set(id, options.onOpenSession)
      }
      if (options.onOpenDraftConflict !== undefined) {
        draftConflictHandlers.current.set(id, options.onOpenDraftConflict)
      }
      const record = createAsyncAction(id, options)
      setActions((current) => [
        record,
        ...current.filter((action) => action.id !== replacedActionId),
      ])
      if (options.showToast !== false) {
        setToastIds((current) => [
          id,
          ...current.filter((toastId) => toastId !== replacedActionId),
        ])
      } else if (replacedActionId !== undefined) {
        setToastIds((current) =>
          current.filter((toastId) => toastId !== replacedActionId),
        )
      }
      void runAction(id, options.run, options.showToast ?? true)
      return id
    },
    [removeActionResources, runAction],
  )

  const recordUntilDoneActions = useRecordUntilDoneActions({
    autoDismissMs: AUTO_DISMISS_MS,
    dismissToast,
    nextId,
    openSessionHandlers: openSessionHandlers.current,
    setActions,
    setToastIds,
    timers: timers.current,
  })

  const retry = useCallback(
    (id: number) => {
      const run = runs.current.get(id)
      if (run === undefined) return
      const retryAction = () => {
        void runAction(id, run)
      }
      const handler = retryHandlers.current.get(id)
      if (handler === undefined) retryAction()
      else handler(retryAction, id)
    },
    [runAction],
  )

  const retryWith = useCallback(
    (id: number, update: AsyncActionRetryUpdate) => {
      if (!runs.current.has(id)) return
      runs.current.set(id, update.run)
      if (update.onRetry === undefined) retryHandlers.current.delete(id)
      else retryHandlers.current.set(id, update.onRetry)
      setActions((current) =>
        current.map((action) =>
          action.id !== id || update.pullRequestHeadSha === undefined
            ? action
            : { ...action, pullRequestHeadSha: update.pullRequestHeadSha },
        ),
      )
      void runAction(id, update.run)
    },
    [runAction],
  )

  const requestMergeRetryConfirmation = useCallback((id: number) => {
    setPendingMergeRetryActionIds((current) =>
      current.includes(id) ? current : [...current, id],
    )
  }, [])

  const consumeMergeRetryConfirmation = useCallback((id: number) => {
    setPendingMergeRetryActionIds((current) =>
      current.filter((actionId) => actionId !== id),
    )
    setActiveMergeRetryConfirmationActionId(id)
  }, [])

  const finishMergeRetryConfirmation = useCallback((id: number) => {
    setActiveMergeRetryConfirmationActionId((current) =>
      current === id ? null : current,
    )
  }, [])

  const requestCommandOutput = useCallback(
    (id: number) => {
      setPendingCommandOutputActionIds((current) =>
        current.includes(id) ? current : [...current, id],
      )
      dismissToast(id)
    },
    [dismissToast],
  )

  const consumeCommandOutput = useCallback((id: number) => {
    setPendingCommandOutputActionIds((current) =>
      current.filter((actionId) => actionId !== id),
    )
  }, [])

  const requestOpenDraft = useCallback(
    (id: number) => {
      setPendingOpenDraftActionId(id)
      dismissToast(id)
    },
    [dismissToast],
  )

  const consumeOpenDraft = useCallback(() => {
    setPendingOpenDraftActionId(null)
  }, [])

  const clearFinished = useCallback(() => {
    const finished = new Set(
      actions
        .filter((action) => !isAsyncActionRunningStatus(action.status))
        .map((action) => action.id),
    )
    setActions((current) =>
      current.filter((action) => !finished.has(action.id)),
    )
    setToastIds((current) => current.filter((id) => !finished.has(id)))
    setPendingMergeRetryActionIds((current) =>
      current.filter((id) => !finished.has(id)),
    )
    setPendingCommandOutputActionIds((current) =>
      current.filter((id) => !finished.has(id)),
    )
    for (const id of finished) {
      removeActionResources(id)
    }
  }, [actions, removeActionResources])

  const openActivity = useCallback(
    (actionId?: number, anchor?: HTMLElement) => {
      setSelectedActionId(actionId ?? null)
      if (anchor === undefined) {
        setActivityPosition(null)
      } else {
        const rect = anchor.getBoundingClientRect()
        setActivityPosition({
          left: Math.round(rect.right + 16),
          bottom: Math.round(window.innerHeight - rect.bottom),
        })
      }
      setActivityOpen(true)
    },
    [],
  )

  const closeActivity = useCallback(() => {
    setActivityOpen(false)
    setSelectedActionId(null)
    setActivityPosition(null)
  }, [])

  const closeWithWorktree = useCallback((id: number) => {
    closeActionHandlers.current.closeWithWorktree(id)
  }, [])

  const discardChanges = useCallback(
    (id: number) => {
      closeActionHandlers.current.discardChanges(id, actions)
    },
    [actions],
  )

  const reviewDiscardAgain = useCallback(
    (id: number) => {
      closeActionHandlers.current.reviewDiscardAgain(id, actions)
    },
    [actions],
  )

  const openInTerminal = useCallback((id: number) => {
    closeActionHandlers.current.openInTerminal(id)
  }, [])

  const openSession = useCallback((id: number) => {
    openSessionHandlers.current.get(id)?.()
  }, [])

  const openDraftConflict = useCallback((id: number) => {
    draftConflictHandlers.current.get(id)?.()
  }, [])

  useEffect(
    () => () => {
      timers.current.forEach(clearTimeout)
      timers.current.clear()
    },
    [],
  )

  return (
    <AsyncActionFeedbackContext.Provider
      value={{
        actions,
        commandRuns,
        toastIds,
        activityOpen,
        activityPosition,
        toastBottomOffset,
        setToastBottomOffset,
        pendingMergeRetryActionIds,
        pendingCommandOutputActionIds,
        activeMergeRetryConfirmationActionId,
        pendingOpenDraftActionId,
        start,
        recordUntilDoneActions,
        retry,
        retryWith,
        requestMergeRetryConfirmation,
        consumeMergeRetryConfirmation,
        finishMergeRetryConfirmation,
        requestCommandOutput,
        consumeCommandOutput,
        requestOpenDraft,
        consumeOpenDraft,
        dismissToast,
        presentToast,
        cancel,
        clearFinished,
        openActivity,
        closeActivity,
        closeWithWorktree,
        discardChanges,
        reviewDiscardAgain,
        openInTerminal,
        openSession,
        openDraftConflict,
      }}
    >
      {children}
      <AsyncActionFeedbackHost
        actions={actions}
        toastIds={toastIds}
        activityOpen={activityOpen}
        activityPosition={activityPosition}
        toastBottomOffset={toastBottomOffset}
        selectedActionId={selectedActionId}
        retry={retry}
        dismissToast={dismissToast}
        cancel={cancel}
        clearFinished={clearFinished}
        openActivity={openActivity}
        closeActivity={closeActivity}
        closeWithWorktree={closeWithWorktree}
        discardChanges={discardChanges}
        reviewDiscardAgain={reviewDiscardAgain}
        openInTerminal={openInTerminal}
        openSession={openSession}
        showCommandOutput={requestCommandOutput}
        openDraftConflict={openDraftConflict}
        openDraft={requestOpenDraft}
      />
    </AsyncActionFeedbackContext.Provider>
  )
}
