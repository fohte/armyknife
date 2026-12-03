import type { WaitCandidate } from '#components/wait-palette-types'

function selectedCondition(candidate: WaitCandidate) {
  switch (candidate.kind) {
    case 'task':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `tq #${String(candidate.number)} is closed`
    case 'pull-request':
      return candidate.number === undefined
        ? `${candidate.title} is merged`
        : `PR #${String(candidate.number)} is merged`
    case 'issue':
      return candidate.number === undefined
        ? `${candidate.title} is closed`
        : `issue #${String(candidate.number)} is closed`
    case 'session': {
      const task = candidate.sessionDetails?.task
      return task === null || task === undefined
        ? `the tq task for session “${candidate.title}” is closed`
        : `tq #${String(task.number)} is closed`
    }
  }
}

export function joinedWaitConditions(candidates: readonly WaitCandidate[]) {
  const seen = new Set<string>()
  const values = candidates.flatMap((candidate) => {
    const key = candidate.reference ?? candidate.id
    if (seen.has(key)) return []
    seen.add(key)
    return [selectedCondition(candidate)]
  })
  if (values.length < 2) return values[0] ?? ''
  return `${values.slice(0, -1).join(', ')} and ${values.at(-1) ?? ''}`
}

export function savedBlockersSentence(task: WaitCandidate) {
  return task.number === undefined
    ? 'Saved on its tq task, so every active session on that task goes to Later.'
    : `Saved on tq #${String(task.number)}, so every active session on that task goes to Later.`
}
