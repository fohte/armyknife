import { type Dispatch, type SetStateAction, useCallback } from 'react'

import type {
  AsyncAction,
  RecordUntilDoneActionsOptions,
  UntilDoneActionRecord,
} from '#async-action-model'

type UseRecordUntilDoneActionsOptions = {
  autoDismissMs: number
  dismissToast: (id: number) => void
  nextId: { current: number }
  openSessionHandlers: Map<number, () => void>
  setActions: Dispatch<SetStateAction<AsyncAction[]>>
  setToastIds: Dispatch<SetStateAction<number[]>>
  timers: Map<number, ReturnType<typeof setTimeout>>
}

export function useRecordUntilDoneActions({
  autoDismissMs,
  dismissToast,
  nextId,
  openSessionHandlers,
  setActions,
  setToastIds,
  timers,
}: UseRecordUntilDoneActionsOptions) {
  return useCallback(
    (
      records: readonly UntilDoneActionRecord[],
      options?: RecordUntilDoneActionsOptions,
    ) => {
      if (records.length === 0) return
      const recordedActions = records.map((record): AsyncAction => {
        const id = nextId.current++
        openSessionHandlers.set(id, record.onOpenSession)
        return {
          id,
          kind: record.kind,
          sessionId: record.sessionId,
          sessionTitle: record.sessionTitle,
          ...(record.sessionLabel === undefined
            ? {}
            : { sessionLabel: record.sessionLabel }),
          ...(record.untilDoneTarget === undefined
            ? {}
            : { untilDoneTarget: record.untilDoneTarget }),
          ...(record.changesRequested === true
            ? { changesRequested: true }
            : {}),
          status: record.status,
          createdAt: record.createdAt,
          completedAt: record.createdAt,
          ...(record.error === undefined ? {} : { error: record.error }),
        }
      })
      setActions((current) => [...recordedActions, ...current])
      if (options?.showToast !== true) return

      const leavingActionIds = recordedActions
        .filter((action) => action.status !== 'untilDoneFailed')
        .map((action) => action.id)
      setToastIds((current) => [
        ...recordedActions.map((action) => action.id),
        ...current,
      ])
      for (const id of leavingActionIds) {
        const timer = setTimeout(() => {
          dismissToast(id)
        }, autoDismissMs)
        timers.set(id, timer)
      }
    },
    [
      autoDismissMs,
      dismissToast,
      nextId,
      openSessionHandlers,
      setActions,
      setToastIds,
      timers,
    ],
  )
}
