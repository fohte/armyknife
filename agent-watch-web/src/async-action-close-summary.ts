import type { CloseWorktreeChecks } from '#session-operation-types'

export function formatCloseFailureSummary(checks: CloseWorktreeChecks) {
  const remaining: string[] = []
  if (checks.files.length > 0) {
    remaining.push(
      `${String(checks.files.length)} uncommitted ${checks.files.length === 1 ? 'file' : 'files'}`,
    )
  }
  if (checks.merged === false) remaining.push('branch not merged')
  else if (checks.branch !== null && checks.merged === null) {
    remaining.push('branch merge status unknown')
  }
  if (checks.processes.length > 0) {
    remaining.push(
      `${String(checks.processes.length)} running ${checks.processes.length === 1 ? 'process' : 'processes'}`,
    )
  } else if (checks.processInspectionUnavailable) {
    remaining.push('process inspection unavailable')
  }
  return remaining.length === 0
    ? 'The worktree is clear'
    : `Left in the worktree: ${remaining.join(', ')}`
}
