import { err, ok, type Result } from 'neverthrow'
import type { ReactNode } from 'react'
import { useCallback, useContext, useEffect, useRef, useState } from 'react'

import { createCloseActionHandlers } from '#async-action-close-handlers'
import {
  AsyncActionFeedbackContext,
  type AsyncActionFeedbackValue,
  type AsyncActionRetryUpdate,
} from '#async-action-feedback-context'
import {
  type AsyncAction,
  type AsyncActionOutcome,
  isAsyncActionRunningStatus,
  type RecordUntilDoneActionsOptions,
  runningStatusFor,
  type StartAsyncActionOptions,
  type UntilDoneActionRecord,
} from '#async-action-model'
import {
  shiftActionTimelineIndices as rebaseActionTimelineIndices,
  type ShiftActionTimelineIndicesOptions,
} from '#async-action-timeline'
import { AsyncActionFeedbackHost } from '#components/async-action-feedback-host'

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
  const [selectedActionId, setSelectedActionId] = useState<number | null>(null)
  const toastRef = useRef<HTMLDivElement>(null)
  const nextId = useRef(0)
  const runs = useRef(new Map<number, () => Promise<AsyncActionOutcome>>())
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

  const runAction = useCallback(
    async (
      id: number,
      run: () => Promise<AsyncActionOutcome>,
      showToast = true,
    ) => {
      const timer = timers.current.get(id)
      if (timer !== undefined) clearTimeout(timer)
      timers.current.delete(id)
      if (showToast) {
        setToastIds((current) =>
          current.includes(id) ? current : [id, ...current],
        )
      }
      setActions((current) =>
        current.map((action) => {
          if (action.id !== id) return action
          const next: AsyncAction = {
            ...action,
            status: runningStatusFor(action.kind),
          }
          delete next.error
          delete next.retryable
          delete next.message
          delete next.checks
          delete next.completedAt
          return next
        }),
      )
      const outcome = await run()
      const completedAt = Date.now()
      setActions((current) =>
        current.map((action) => {
          if (action.id !== id) return action
          const next: AsyncAction = {
            ...action,
            status: outcome.status,
            completedAt,
          }
          if ('message' in outcome) next.message = outcome.message
          if ('error' in outcome) next.error = outcome.error
          else delete next.error
          if ('retryable' in outcome) {
            next.retryable = outcome.retryable
          } else {
            delete next.retryable
          }
          if ('checks' in outcome) {
            next.checks = outcome.checks
          } else {
            delete next.checks
          }
          if ('exitCode' in outcome) {
            next.exitCode = outcome.exitCode
          } else {
            delete next.exitCode
          }
          if ('commandOutputIndex' in outcome) {
            next.commandOutputIndex = outcome.commandOutputIndex
          } else {
            delete next.commandOutputIndex
          }
          return next
        }),
      )
      if (
        showToast &&
        (outcome.status === 'merged' ||
          outcome.status === 'alreadyMerged' ||
          outcome.status === 'queued' ||
          outcome.status === 'closed' ||
          outcome.status === 'rewound' ||
          outcome.status === 'resumeRetried' ||
          outcome.status === 'ranCommand' ||
          outcome.status === 'reviewDocumentActionSucceeded' ||
          outcome.status === 'untilDoneResumed' ||
          outcome.status === 'launched')
      ) {
        const timer = setTimeout(() => {
          dismissToast(id)
        }, AUTO_DISMISS_MS)
        timers.current.set(id, timer)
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
      closeActionHandlers.current.register(id, options)
      if (options.kind === 'launch' || options.kind === 'until_done') {
        openSessionHandlers.current.set(id, options.onOpenSession)
      }
      if (options.onOpenDraftConflict !== undefined) {
        draftConflictHandlers.current.set(id, options.onOpenDraftConflict)
      }
      setActions((current) => [
        {
          id,
          kind: options.kind,
          sessionId: options.sessionId,
          sessionTitle: options.sessionTitle,
          status: runningStatusFor(options.kind),
          ...(options.command === undefined
            ? {}
            : { command: options.command }),
          ...(options.initialMessage === undefined
            ? {}
            : { initialMessage: options.initialMessage }),
          ...(options.engine === undefined ? {} : { engine: options.engine }),
          ...(options.repo === undefined ? {} : { repo: options.repo }),
          ...(options.discardable === true ? { discardable: true } : {}),
          ...(options.reviewDocumentAction === undefined
            ? {}
            : { reviewDocumentAction: options.reviewDocumentAction }),
          ...(options.pullRequestNumber === undefined
            ? {}
            : { pullRequestNumber: options.pullRequestNumber }),
          ...(options.pullRequestOwner === undefined
            ? {}
            : { pullRequestOwner: options.pullRequestOwner }),
          ...(options.pullRequestRepo === undefined
            ? {}
            : { pullRequestRepo: options.pullRequestRepo }),
          ...(options.pullRequestHeadSha === undefined
            ? {}
            : { pullRequestHeadSha: options.pullRequestHeadSha }),
          ...(options.timelineIndex === undefined
            ? {}
            : { timelineIndex: options.timelineIndex }),
          ...(options.untilDoneTarget === undefined
            ? {}
            : { untilDoneTarget: options.untilDoneTarget }),
          createdAt: options.createdAt ?? Date.now(),
        },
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

  const recordUntilDoneActions = useCallback(
    (
      records: readonly UntilDoneActionRecord[],
      options?: RecordUntilDoneActionsOptions,
    ) => {
      if (records.length === 0) return
      const recordedActions = records.map((record): AsyncAction => {
        const id = nextId.current++
        openSessionHandlers.current.set(id, record.onOpenSession)
        return {
          id,
          kind: record.kind,
          sessionId: record.sessionId,
          sessionTitle: record.sessionTitle,
          ...(record.untilDoneTarget === undefined
            ? {}
            : { untilDoneTarget: record.untilDoneTarget }),
          status: record.status,
          createdAt: record.createdAt,
          completedAt: record.createdAt,
          ...(record.error === undefined ? {} : { error: record.error }),
        }
      })
      setActions((current) => [...recordedActions, ...current])
      if (options?.showToast !== true) return

      const resumedActionIds = recordedActions
        .filter((action) => action.status === 'untilDoneResumed')
        .map((action) => action.id)
      setToastIds((current) => [
        ...recordedActions.map((action) => action.id),
        ...current,
      ])
      for (const id of resumedActionIds) {
        const timer = setTimeout(() => {
          dismissToast(id)
        }, AUTO_DISMISS_MS)
        timers.current.set(id, timer)
      }
    },
    [dismissToast],
  )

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

  const shiftActionTimelineIndices = useCallback(
    (options: ShiftActionTimelineIndicesOptions) => {
      setActions((current) => rebaseActionTimelineIndices(current, options))
    },
    [],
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
        toastIds,
        toastRef,
        activityOpen,
        activityPosition,
        toastBottomOffset,
        setToastBottomOffset,
        pendingMergeRetryActionIds,
        pendingCommandOutputActionIds,
        activeMergeRetryConfirmationActionId,
        start,
        recordUntilDoneActions,
        retry,
        retryWith,
        shiftActionTimelineIndices,
        requestMergeRetryConfirmation,
        consumeMergeRetryConfirmation,
        finishMergeRetryConfirmation,
        requestCommandOutput,
        consumeCommandOutput,
        dismissToast,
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
        toastRef={toastRef}
        activityOpen={activityOpen}
        activityPosition={activityPosition}
        toastBottomOffset={toastBottomOffset}
        selectedActionId={selectedActionId}
        retry={retry}
        dismissToast={dismissToast}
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
      />
    </AsyncActionFeedbackContext.Provider>
  )
}

function useAsyncActionFeedback(): Result<AsyncActionFeedbackValue, Error> {
  const context = useContext(AsyncActionFeedbackContext)
  return context === null
    ? err(
        new Error(
          'useAsyncActionFeedback must be used inside AsyncActionFeedbackProvider',
        ),
      )
    : ok(context)
}

export function useAsyncActionStarter(onProviderError: (error: Error) => void) {
  const feedback = useAsyncActionFeedback()
  return feedback.match(
    ({ start }) => start,
    (error) => (options: StartAsyncActionOptions) => {
      onProviderError(error)
      void options.run()
      return -1
    },
  )
}

export function useOptionalAsyncActionFeedback() {
  return useContext(AsyncActionFeedbackContext)
}
