import type { AsyncActionOutcome } from '#async-action-model'
import type {
  CancelRestartAllResponse,
  RestartAllPreview,
  RestartAllResponse,
} from '#restart-all-types'

export function restartAllActionOutcome(
  preview: RestartAllPreview,
  response: RestartAllResponse,
): AsyncActionOutcome {
  const restarted = response.results.filter(
    ({ outcome }) => outcome === 'restarted',
  ).length
  const scheduled = response.results.filter(
    ({ outcome }) => outcome === 'scheduled',
  ).length
  const excluded =
    preview.excluded.length +
    response.results.filter(({ outcome }) => outcome === 'excluded').length
  const failed = response.results.filter(({ outcome }) => outcome === 'failed')
  const message = `Restarted ${String(restarted)} · Scheduled ${String(scheduled)} · Excluded ${String(excluded)} · Unknown ${String(preview.unknown.length)} · Failed ${String(failed.length)}`

  if (failed.length === 0) return { status: 'restartedAll', message }

  return {
    status: 'restartAllPartial',
    message,
    retryable: false,
    error: failed
      .map(
        ({ sessionId, reason }) =>
          `${sessionId}: ${reason ?? 'The restart failed.'}`,
      )
      .join(' · '),
  }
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
