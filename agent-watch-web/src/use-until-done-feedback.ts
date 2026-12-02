import { useCallback, useRef } from 'react'

import type {
  AsyncActionOutcome,
  StartAsyncActionOptions,
  UntilDoneActionRecord,
} from '#async-action-feedback'
import type { Session } from '#types'

type UseUntilDoneFeedbackOptions = {
  startAsyncAction: (options: StartAsyncActionOptions) => number
  recordUntilDoneActions?: (records: readonly UntilDoneActionRecord[]) => void
  openSession: (sessionId: string) => void
}

export function useUntilDoneFeedback({
  startAsyncAction,
  recordUntilDoneActions,
  openSession,
}: UseUntilDoneFeedbackOptions) {
  const seenResults = useRef(new Map<string, number>())
  const initialized = useRef(false)

  return useCallback(
    (sessions: readonly Session[]) => {
      const isInitialSnapshot = !initialized.current
      const initialRecords: UntilDoneActionRecord[] = []

      for (const session of sessions) {
        const result = session.untilDoneResult
        if (result === undefined) continue

        const occurredAt = Date.parse(result.occurredAt)
        if (Number.isNaN(occurredAt)) continue

        const previous = seenResults.current.get(session.id)
        if (previous !== undefined && occurredAt <= previous) continue
        seenResults.current.set(session.id, occurredAt)

        const record: UntilDoneActionRecord = {
          kind: 'until_done',
          sessionId: session.id,
          sessionTitle: session.title,
          status:
            result.outcome === 'resumed'
              ? 'untilDoneResumed'
              : 'untilDoneFailed',
          createdAt: occurredAt,
          ...(result.outcome === 'failed'
            ? { error: result.reason ?? 'The wait failed.' }
            : {}),
          onOpenSession: () => {
            openSession(session.id)
          },
        }

        if (isInitialSnapshot) {
          initialRecords.push(record)
          continue
        }

        const outcome: AsyncActionOutcome =
          record.status === 'untilDoneResumed'
            ? { status: 'untilDoneResumed' }
            : {
                status: 'untilDoneFailed',
                error: record.error ?? 'The wait failed.',
              }
        startAsyncAction({
          kind: 'until_done',
          sessionId: record.sessionId,
          sessionTitle: record.sessionTitle,
          createdAt: record.createdAt,
          run: () => Promise.resolve(outcome),
          onOpenSession: record.onOpenSession,
        })
      }

      if (isInitialSnapshot) {
        recordUntilDoneActions?.(initialRecords)
        initialized.current = true
      }
    },
    [openSession, recordUntilDoneActions, startAsyncAction],
  )
}
