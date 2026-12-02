import { useEffect, useRef } from 'react'

import type {
  AsyncActionOutcome,
  StartAsyncActionOptions,
} from '#async-action-feedback'
import type { Session } from '#types'

type UseUntilDoneFeedbackOptions = {
  loaded: boolean
  sessions: readonly Session[]
  startAsyncAction: (options: StartAsyncActionOptions) => number
  openSession: (sessionId: string) => void
}

export function useUntilDoneFeedback({
  loaded,
  sessions,
  startAsyncAction,
  openSession,
}: UseUntilDoneFeedbackOptions) {
  const seenResults = useRef(new Map<string, number>())
  const initialized = useRef(false)
  const loadedAt = useRef<number | null>(null)

  useEffect(() => {
    if (!loaded) return

    const isInitialSnapshot = !initialized.current
    if (isInitialSnapshot) loadedAt.current = Date.now()

    for (const session of sessions) {
      const result = session.untilDoneResult
      if (result === undefined) continue

      const occurredAt = Date.parse(result.occurredAt)
      const previous = seenResults.current.get(session.id)
      const isUnseenResult = previous === undefined || occurredAt > previous
      if (!isUnseenResult) continue

      const isNewResult =
        !isInitialSnapshot &&
        (previous === undefined
          ? occurredAt > (loadedAt.current ?? Number.POSITIVE_INFINITY)
          : occurredAt > previous)
      seenResults.current.set(session.id, occurredAt)
      const outcome: AsyncActionOutcome =
        result.outcome === 'resumed'
          ? { status: 'untilDoneResumed' }
          : {
              status: 'untilDoneFailed',
              error: result.reason ?? 'The wait failed.',
            }

      startAsyncAction({
        kind: 'until_done',
        sessionId: session.id,
        sessionTitle: session.title,
        createdAt: Number.isNaN(occurredAt) ? Date.now() : occurredAt,
        showToast: isNewResult,
        run: () => Promise.resolve(outcome),
        onOpenSession: () => {
          openSession(session.id)
        },
      })
    }

    initialized.current = true
  }, [loaded, openSession, sessions, startAsyncAction])
}
