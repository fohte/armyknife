import type { UntilDoneTarget } from '#types'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isUntilDoneTarget(value: unknown): value is UntilDoneTarget {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    (value['kind'] === 'tq_task' ||
      value['kind'] === 'github_issue' ||
      value['kind'] === 'github_pull_request') &&
    typeof value['reference'] === 'string' &&
    typeof value['title'] === 'string' &&
    (value['url'] === null || typeof value['url'] === 'string') &&
    (value['state'] === 'waiting' ||
      value['state'] === 'resolved' ||
      value['state'] === 'failed') &&
    (value['condition'] === undefined ||
      value['condition'] === 'merged' ||
      value['condition'] === 'approved' ||
      value['condition'] === 'changes_requested' ||
      value['condition'] === 'not_found')
  )
}

export function hasValidOptionalUntilDoneTargets(
  value: Record<string, unknown>,
): boolean {
  const targets = value['targets']
  const setAt = value['setAt']
  if (targets === undefined && setAt === undefined) return true
  return (
    Array.isArray(targets) &&
    targets.every(isUntilDoneTarget) &&
    typeof setAt === 'string'
  )
}
