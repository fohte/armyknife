import type { AsyncActionNote, AsyncActionOutcome } from '#async-action-model'
import type {
  CancelRestartAllResponse,
  RestartAllMode,
  RestartAllPreview,
  RestartAllResponse,
} from '#restart-all-types'

// `stopped`: nothing restarts, only stopped sessions change their model.
type RestartAllActionMode = RestartAllMode | 'stopped'

export function restartAllRunningTitle(mode: RestartAllActionMode) {
  return {
    immediate: 'Restarting all sessions',
    whenIdle: 'Scheduling restarts',
    stopped: 'Updating stopped sessions',
  }[mode]
}

function sessionNoun(count: number) {
  return count === 1 ? 'session' : 'sessions'
}

function resultTitle(
  mode: RestartAllActionMode,
  counts: {
    restarted: number
    scheduled: number
    updated: number
    failed: number
  },
) {
  const { restarted, scheduled, updated, failed } = counts
  // The heading gives a total only when some failed.
  const of = (done: number) =>
    failed === 0 ? String(done) : `${String(done)} of ${String(done + failed)}`
  if (mode === 'stopped') {
    return `Updated ${of(updated)} stopped ${sessionNoun(updated + failed)}`
  }
  if (scheduled === 0) {
    return `Restarted ${of(restarted)} ${sessionNoun(restarted + failed)}`
  }
  if (failed === 0) {
    return scheduled === 1
      ? '1 session restarts when idle'
      : `${String(scheduled)} sessions restart when idle`
  }
  return `${String(scheduled)} of ${String(restarted + scheduled + failed)} sessions restart when idle`
}

function updatedNote(mode: RestartAllActionMode, updated: number) {
  if (mode === 'stopped') {
    return updated === 1
      ? 'It stays stopped and gets the latest model the next time it resumes.'
      : 'They stay stopped and get the latest model the next time they resume.'
  }
  return updated === 1
    ? '1 stopped session gets the latest model the next time it resumes.'
    : `${String(updated)} stopped sessions get the latest model the next time they resume.`
}

export function restartAllActionOutcome(
  mode: RestartAllActionMode,
  preview: RestartAllPreview,
  response: RestartAllResponse,
): AsyncActionOutcome {
  // Stopped sessions count only as updated or failed, never as excluded.
  const running = new Set(preview.targets.map(({ sessionId }) => sessionId))
  const countRunning = (outcome: string) =>
    response.results.filter(
      (result) => result.outcome === outcome && running.has(result.sessionId),
    ).length
  const restarted = countRunning('restarted')
  const scheduled = countRunning('scheduled')
  const excluded = preview.excluded.length + countRunning('excluded')
  const updated = response.results.filter(
    ({ outcome }) => outcome === 'updatesOnResume',
  ).length
  const failures = response.results.filter(
    ({ outcome }) => outcome === 'failed',
  )
  const title = resultTitle(mode, {
    restarted,
    scheduled,
    updated,
    failed: mode === 'stopped' ? failures.length : countRunning('failed'),
  })

  const notes: AsyncActionNote[] = []
  // Sessions that were already idle restart at once.
  if (scheduled > 0 && restarted > 0) {
    notes.push({
      tone: 'body',
      text: `${String(restarted)} idle ${sessionNoun(restarted)} already restarted.`,
    })
  }
  if (updated > 0) {
    notes.push({ tone: 'body', text: updatedNote(mode, updated) })
  }
  if (failures.length > 0) {
    const text = failures
      .map(
        ({ sessionId, reason }) =>
          `${sessionId}: ${reason ?? 'The restart failed.'}`,
      )
      .join(' · ')
    notes.push({ tone: 'error', text })
  }
  const skipped = [
    excluded > 0 ? `${String(excluded)} excluded` : '',
    preview.unknown.length > 0
      ? `${String(preview.unknown.length)} unknown`
      : '',
  ].filter(Boolean)
  if (skipped.length > 0) {
    notes.push({ tone: 'muted', text: skipped.join(' · ') })
  }

  if (failures.length === 0) return { status: 'restartedAll', title, notes }
  return { status: 'restartAllPartial', title, notes, retryable: false }
}

export function cancelAllRestartsActionOutcome(
  response: CancelRestartAllResponse,
): AsyncActionOutcome {
  const canceled = response.cancelled.length
  const message = `Canceled ${String(canceled)} scheduled restart${canceled === 1 ? '' : 's'} · Failed ${String(response.failed.length)}`
  if (response.failed.length === 0) {
    return { status: 'canceledAllRestarts', message }
  }

  return {
    status: 'cancelAllRestartsPartial',
    message,
    retryable: false,
    error: response.failed
      .map(({ sessionId, reason }) => `${sessionId}: ${reason}`)
      .join(' · '),
  }
}

export function restartAllRequestError(message: string): AsyncActionOutcome {
  return { status: 'restartAllFailed', error: message }
}

export function cancelAllRestartsRequestError(
  message: string,
): AsyncActionOutcome {
  return { status: 'cancelAllRestartsFailed', error: message }
}
