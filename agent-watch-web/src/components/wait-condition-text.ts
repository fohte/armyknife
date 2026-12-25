// The words for what a wait waits for, shared by the palette and the notice of a
// saved wait.
import type { WaitCandidate } from '#components/wait-palette-types'

export type SavedWait = {
  conditions: string
  sessions: string
}

// A session and its task are one condition.
export function uniqueWaitConditions(candidates: readonly WaitCandidate[]) {
  return Array.from(
    new Map(
      candidates.map((candidate) => [
        candidate.reference ?? candidate.id,
        candidate,
      ]),
    ).values(),
  )
}

export function waitConditionSeparator(index: number, count: number) {
  if (index === 0) return ''
  return index === count - 1 ? ' and ' : ', '
}

export function waitConditionSubject(candidate: WaitCandidate) {
  const { kind, number, title } = candidate
  switch (kind) {
    case 'task':
      return number === undefined ? title : `tq-${String(number)}`
    case 'pull-request':
      return number === undefined ? title : `PR #${String(number)}`
    case 'issue':
      return number === undefined ? title : `issue #${String(number)}`
    case 'session': {
      const task = candidate.sessionDetails?.task
      return task === null || task === undefined
        ? `the tq task for session “${title}”`
        : `tq-${String(task.number)}`
    }
  }
}

function waitConditionState(candidate: WaitCandidate) {
  return candidate.kind === 'pull-request'
    ? (candidate.condition ?? 'merged')
    : 'closed'
}

export function waitConditionText(candidate: WaitCandidate) {
  return `${waitConditionSubject(candidate)} is ${waitConditionState(candidate)}`
}

export function describeSavedWait(
  candidates: readonly WaitCandidate[],
  task: WaitCandidate | null,
  sessionCount: number,
): SavedWait {
  const conditions = uniqueWaitConditions(candidates)
  return {
    conditions: conditions
      .map(
        (candidate, index) =>
          waitConditionSeparator(index, conditions.length) +
          waitConditionText(candidate),
      )
      .join(''),
    sessions: [
      ...(task?.number === undefined ? [] : [`tq-${String(task.number)}`]),
      ...(sessionCount <= 0
        ? []
        : [`${String(sessionCount)} session${sessionCount === 1 ? '' : 's'}`]),
    ].join(' · '),
  }
}
