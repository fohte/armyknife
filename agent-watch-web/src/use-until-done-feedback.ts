import { useCallback, useRef } from 'react'

import type {
  AsyncActionOutcome,
  RecordUntilDoneActionsOptions,
  StartAsyncActionOptions,
  UntilDoneActionRecord,
} from '#async-action-feedback'
import type { Session, UntilDoneResult } from '#types'
import {
  isUntilDoneChangesRequested,
  shouldShowUntilDoneResultPreview,
  untilDoneNamedTargets,
  untilDoneTargetAction,
  untilDoneTargetReference,
} from '#until-done-presentation'

type UseUntilDoneFeedbackOptions = {
  startAsyncAction: (options: StartAsyncActionOptions) => number
  recordUntilDoneActions?:
    | ((
        records: readonly UntilDoneActionRecord[],
        options?: RecordUntilDoneActionsOptions,
      ) => void)
    | undefined
  openSession: (sessionId: string) => void
}

type SeenUntilDoneResult = {
  timestamp: string
  occurredAt: number
}

type SkippedUntilDoneResult = {
  timestamp: string
  category: Session['category']
  untilDoneNeedsAction: Session['untilDoneNeedsAction']
}

export function useUntilDoneFeedback({
  startAsyncAction,
  recordUntilDoneActions,
  openSession,
}: UseUntilDoneFeedbackOptions) {
  const seenResults = useRef(new Map<string, SeenUntilDoneResult>())
  const skippedResults = useRef(new Map<string, SkippedUntilDoneResult>())
  const pageOpenedAt = useRef(Date.now())
  const openSessionRef = useRef(openSession)
  openSessionRef.current = openSession

  return useCallback(
    (sessions: readonly Session[]) => {
      const activityRecords: UntilDoneActionRecord[] = []
      const newResultRecords: UntilDoneActionRecord[] = []

      for (const session of sessions) {
        const result = session.untilDoneResult
        if (result === undefined) continue

        const previous = seenResults.current.get(session.id)
        if (previous?.timestamp === result.occurredAt) continue
        const skipped = skippedResults.current.get(session.id)
        if (
          result.outcome === 'failed' &&
          skipped?.timestamp === result.occurredAt &&
          skipped.category === session.category &&
          skipped.untilDoneNeedsAction === session.untilDoneNeedsAction
        ) {
          continue
        }

        const occurredAt = Date.parse(result.occurredAt)
        if (Number.isNaN(occurredAt)) continue

        if (previous !== undefined && occurredAt <= previous.occurredAt)
          continue
        const receivedBeforePageOpen = occurredAt <= pageOpenedAt.current
        if (
          receivedBeforePageOpen &&
          !shouldShowUntilDoneResultPreview(result, session, Date.now())
        ) {
          if (result.outcome === 'resumed') {
            seenResults.current.set(session.id, {
              timestamp: result.occurredAt,
              occurredAt,
            })
          } else {
            skippedResults.current.set(session.id, {
              timestamp: result.occurredAt,
              category: session.category,
              untilDoneNeedsAction: session.untilDoneNeedsAction,
            })
          }
          continue
        }
        seenResults.current.set(session.id, {
          timestamp: result.occurredAt,
          occurredAt,
        })
        skippedResults.current.delete(session.id)

        const untilDoneTarget = describeUntilDoneTargets(result)
        const record: UntilDoneActionRecord = {
          kind: 'until_done',
          sessionId: session.id,
          sessionTitle: session.title,
          untilDoneTarget,
          ...(isUntilDoneChangesRequested(result)
            ? { changesRequested: true }
            : {}),
          status:
            result.outcome === 'resumed'
              ? 'untilDoneResumed'
              : 'untilDoneFailed',
          createdAt: occurredAt,
          ...(result.outcome === 'failed'
            ? { error: result.reason ?? 'The wait failed.' }
            : {}),
          onOpenSession: () => {
            openSessionRef.current(session.id)
          },
        }

        if (receivedBeforePageOpen) {
          activityRecords.push(record)
          continue
        }

        newResultRecords.push(record)
      }

      recordUntilDoneActions?.(activityRecords)
      if (recordUntilDoneActions !== undefined) {
        recordUntilDoneActions(newResultRecords, { showToast: true })
        return
      }

      for (const record of newResultRecords) {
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
          ...(record.untilDoneTarget === undefined
            ? {}
            : { untilDoneTarget: record.untilDoneTarget }),
          createdAt: record.createdAt,
          run: () => Promise.resolve(outcome),
          onOpenSession: record.onOpenSession,
        })
      }
    },
    [recordUntilDoneActions, startAsyncAction],
  )
}

function describeUntilDoneTargets(result: UntilDoneResult): string {
  const targets =
    result.outcome === 'failed'
      ? result.targets.filter((target) => target.state === 'failed')
      : untilDoneNamedTargets(result)
  const relevantTargets =
    result.outcome === 'failed' && targets.length === 0
      ? result.targets
      : targets
  const descriptions = relevantTargets.map((target) => {
    const reference = untilDoneTargetReference(target)
    if (result.outcome === 'failed') return reference
    return `${reference} ${untilDoneTargetAction(target)}`
  })

  if (descriptions.length === 0) return 'the waited work'
  if (descriptions.length === 1) return descriptions[0] ?? 'the waited work'
  const last = descriptions.at(-1)
  return last === undefined
    ? 'the waited work'
    : `${descriptions.slice(0, -1).join(', ')} and ${last}`
}
