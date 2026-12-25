import { tqTaskHref } from '#tq-task-href'
import type { Session, UntilDoneResult, UntilDoneTarget } from '#types'

const RESUMED_RESULT_PREVIEW_DURATION_MS = 5 * 60 * 1_000

export function untilDoneTargetReference(target: UntilDoneTarget) {
  if (target.kind === 'tq_task') {
    const taskReference = target.reference.replace(/^#/, '')
    return /^\d+$/.test(taskReference)
      ? `tq-${taskReference}`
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
  return tqTaskHref(target.id)
}

// What a pending wait needs from the target.
export function untilDoneTargetGoal(target: UntilDoneTarget) {
  if (target.kind !== 'github_pull_request') return 'is closed'
  return target.condition === 'approved' ? 'is approved' : 'is merged'
}

export function untilDoneTargetAction(target: UntilDoneTarget) {
  switch (`${target.kind}:${target.state}`) {
    case 'github_pull_request:resolved':
      if (target.condition === 'changes_requested') return 'was not approved'
      return target.condition === 'approved' ? 'was approved' : 'was merged'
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

function isChangesRequestedTarget(target: UntilDoneTarget) {
  return target.condition === 'changes_requested' && target.state === 'resolved'
}

export function isUntilDoneChangesRequested(result: UntilDoneResult) {
  return (
    result.outcome === 'resumed' &&
    result.targets.some(isChangesRequestedTarget)
  )
}

// A resume for changes requested leaves the other waited targets unmentioned.
export function untilDoneNamedTargets(result: UntilDoneResult) {
  return isUntilDoneChangesRequested(result)
    ? result.targets.filter(isChangesRequestedTarget)
    : result.targets
}

function untilDoneResultDetail(result: UntilDoneResult) {
  const completedDetail = untilDoneNamedTargets(result)
    .filter((target) => target.state !== 'waiting')
    .map(
      (target) =>
        `${untilDoneTargetReference(target)} ${untilDoneTargetAction(target)}`,
    )
    .join(', ')
  return completedDetail.length > 0 ? completedDetail : (result.reason ?? '')
}

// What happened to the waited work, without the resume.
export function untilDoneResultNote(result: UntilDoneResult) {
  const detail = untilDoneResultDetail(result)
  if (isUntilDoneChangesRequested(result)) {
    return `${detail} · changes requested`
  }
  if (result.outcome !== 'failed') return detail
  return detail.length > 0 ? `${detail} · Wait failed` : 'Wait failed'
}

export function untilDoneResultPreview(result: UntilDoneResult) {
  if (isUntilDoneChangesRequested(result)) {
    return `${untilDoneResultNote(result)} · resumed`
  }
  if (result.outcome === 'failed') return `! ${untilDoneResultNote(result)}`
  const detail = untilDoneResultDetail(result)
  return `✓ ${detail.length > 0 ? `${detail} · ` : ''}resumed`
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
  const elapsedMs = Math.max(0, nowMs - occurredAtMs)
  return (
    Number.isFinite(occurredAtMs) &&
    elapsedMs < RESUMED_RESULT_PREVIEW_DURATION_MS
  )
}
