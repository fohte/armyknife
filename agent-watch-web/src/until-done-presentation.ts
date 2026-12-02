import type { Session, UntilDoneResult, UntilDoneTarget } from '#types'

const RESUMED_RESULT_PREVIEW_DURATION_MS = 5 * 60 * 1_000

export function untilDoneTargetReference(target: UntilDoneTarget) {
  if (target.kind === 'tq_task') {
    const taskReference = target.reference.replace(/^#/, '')
    return /^\d+$/.test(taskReference)
      ? `tq #${taskReference}`
      : `tq ${target.reference}`
  }

  const number = /\/(?:issues|pull)\/(\d+)(?:\/|$)/.exec(target.reference)?.[1]
  if (number === undefined) return target.reference

  return `${target.kind === 'github_pull_request' ? 'PR' : 'issue'} #${number}`
}

export function untilDoneTargetRepository(target: UntilDoneTarget) {
  if (target.kind === 'tq_task') return null

  const source = target.url ?? target.reference
  const repository =
    /^https?:\/\/[^/]+\/([^/]+\/[^/]+)\/(?:issues|pull)\/\d+(?:\/|$)/i.exec(
      source,
    )?.[1]
  return repository ?? null
}

export function untilDoneTargetHref(target: UntilDoneTarget) {
  if (target.url !== null) return target.url
  if (target.kind !== 'tq_task') return target.reference
  return `https://tq.fohte.net/tasks/${encodeURIComponent(target.id)}`
}

export function untilDoneTargetStateLabel(
  target: UntilDoneTarget,
): 'Waiting' | 'Done' | 'Failed' {
  switch (target.state) {
    case 'waiting':
      return 'Waiting'
    case 'resolved':
      return 'Done'
    case 'failed':
      return 'Failed'
  }
}

function untilDoneTargetAction(target: UntilDoneTarget) {
  switch (`${target.kind}:${target.state}`) {
    case 'github_pull_request:resolved':
      return 'was merged'
    case 'github_pull_request:failed':
      return 'was closed without merging'
    case 'github_issue:resolved':
      return 'was closed'
    case 'github_issue:failed':
      return 'could not be completed'
    case 'tq_task:resolved':
      return 'was completed'
    case 'tq_task:failed':
      return 'was not completed'
    default:
      return 'failed'
  }
}

export function untilDoneResultPreview(result: UntilDoneResult) {
  const completedTargets = result.targets
    .filter((target) => target.state !== 'waiting')
    .map(
      (target) =>
        `${untilDoneTargetReference(target)} ${untilDoneTargetAction(target)}`,
    )
  const completedDetail = completedTargets.join(', ')
  const detail =
    completedDetail.length > 0 ? completedDetail : (result.reason ?? '')
  const status = result.outcome === 'failed' ? 'Wait failed' : 'resumed'
  const prefix = result.outcome === 'failed' ? '!' : '✓'
  return `${prefix} ${detail.length > 0 ? `${detail} · ` : ''}${status}`
}

export function shouldShowUntilDoneResultPreview(
  result: UntilDoneResult,
  session: Pick<Session, 'category' | 'untilDoneNeedsAction'>,
  nowMs: number,
) {
  if (result.outcome === 'failed') {
    return (
      session.category === 'needs_action' &&
      session.untilDoneNeedsAction === true
    )
  }

  const occurredAtMs = Date.parse(result.occurredAt)
  const elapsedMs = nowMs - occurredAtMs
  return (
    Number.isFinite(occurredAtMs) &&
    elapsedMs >= 0 &&
    elapsedMs < RESUMED_RESULT_PREVIEW_DURATION_MS
  )
}
