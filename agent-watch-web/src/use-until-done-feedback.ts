import { useCallback, useRef } from 'react'

import type {
  AsyncActionOutcome,
  RecordUntilDoneActionsOptions,
  StartAsyncActionOptions,
  UntilDoneActionRecord,
} from '#async-action-feedback'
import type { Session, UntilDoneResult, UntilDoneTarget } from '#types'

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

export function useUntilDoneFeedback({
  startAsyncAction,
  recordUntilDoneActions,
  openSession,
}: UseUntilDoneFeedbackOptions) {
  const seenResults = useRef(new Map<string, number>())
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

        const occurredAt = Date.parse(result.occurredAt)
        if (Number.isNaN(occurredAt)) continue

        const previous = seenResults.current.get(session.id)
        if (previous !== undefined && occurredAt <= previous) continue
        seenResults.current.set(session.id, occurredAt)

        const untilDoneTarget = describeUntilDoneTargets(result)
        const record: UntilDoneActionRecord = {
          kind: 'until_done',
          sessionId: session.id,
          sessionTitle: session.title,
          untilDoneTarget,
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

        if (occurredAt <= pageOpenedAt.current) {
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
      : result.targets
  const relevantTargets =
    result.outcome === 'failed' && targets.length === 0
      ? result.targets
      : targets
  const descriptions = relevantTargets.map((target) => {
    const reference = untilDoneTargetReference(target)
    if (result.outcome === 'failed') return reference

    const completedAs =
      target.kind === 'github_pull_request'
        ? 'was merged'
        : target.kind === 'github_issue'
          ? 'was closed'
          : 'was completed'
    return `${reference} ${completedAs}`
  })

  if (descriptions.length === 0) return 'the waited work'
  if (descriptions.length === 1) return descriptions[0] ?? 'the waited work'
  const last = descriptions.at(-1)
  return last === undefined
    ? 'the waited work'
    : `${descriptions.slice(0, -1).join(', ')} and ${last}`
}

function untilDoneTargetReference(target: UntilDoneTarget): string {
  const number = /(?:pull|issues)\/(\d+)\/?$/u.exec(target.reference)?.[1]
  if (target.kind === 'github_pull_request') {
    return number === undefined
      ? target.title || target.reference
      : `PR #${number}`
  }
  if (target.kind === 'github_issue') {
    return number === undefined
      ? target.title || target.reference
      : `Issue #${number}`
  }

  return target.title || target.reference
}
