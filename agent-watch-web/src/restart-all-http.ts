import type { SessionEngine } from '#new-session-api'
import type {
  CancelRestartAllResponse,
  RestartAllMode,
  RestartAllPreview,
  RestartAllResponse,
} from '#restart-all-types'
import { requestGetJson, requestPostJson } from '#session-operation-http'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isSessionReason(value: unknown) {
  return (
    isRecord(value) &&
    typeof value['sessionId'] === 'string' &&
    typeof value['reason'] === 'string'
  )
}

function isRestartAllPreview(value: unknown): value is RestartAllPreview {
  return (
    isRecord(value) &&
    Array.isArray(value['targets']) &&
    value['targets'].every(
      (target) =>
        isRecord(target) &&
        typeof target['sessionId'] === 'string' &&
        (target['engine'] === 'claude' || target['engine'] === 'codex'),
    ) &&
    Array.isArray(value['stopped']) &&
    value['stopped'].every(
      (session) =>
        isRecord(session) && typeof session['sessionId'] === 'string',
    ) &&
    Array.isArray(value['excluded']) &&
    value['excluded'].every(isSessionReason) &&
    Array.isArray(value['unknown']) &&
    value['unknown'].every(isSessionReason)
  )
}

function isRestartAllResponse(value: unknown): value is RestartAllResponse {
  return (
    isRecord(value) &&
    Array.isArray(value['results']) &&
    value['results'].every(
      (result) =>
        isRecord(result) &&
        typeof result['sessionId'] === 'string' &&
        (result['outcome'] === 'restarted' ||
          result['outcome'] === 'scheduled' ||
          result['outcome'] === 'excluded' ||
          result['outcome'] === 'failed' ||
          result['outcome'] === 'updatesOnResume') &&
        (result['reason'] === undefined ||
          typeof result['reason'] === 'string'),
    )
  )
}

function isCancelRestartAllResponse(
  value: unknown,
): value is CancelRestartAllResponse {
  return (
    isRecord(value) &&
    Array.isArray(value['cancelled']) &&
    value['cancelled'].every((sessionId) => typeof sessionId === 'string') &&
    Array.isArray(value['failed']) &&
    value['failed'].every(isSessionReason)
  )
}

export function getRestartAllPreview(engine?: SessionEngine) {
  const search = new URLSearchParams()
  if (engine !== undefined) search.set('engine', engine)
  const suffix = search.size === 0 ? '' : `?${search.toString()}`
  return requestGetJson(`/api/restart-all${suffix}`, isRestartAllPreview)
}

// Passing `stoppedSessionIds`, even empty, asks for the latest model.
export function restartAllSessions(
  mode: RestartAllMode,
  sessionIds: string[],
  stoppedSessionIds?: string[],
) {
  return requestPostJson('/api/restart-all', isRestartAllResponse, {
    payload: {
      mode,
      sessionIds,
      ...(stoppedSessionIds === undefined
        ? {}
        : { updateToLatestModel: true, stoppedSessionIds }),
    },
  })
}

export function cancelAllRestarts() {
  return requestPostJson('/api/restart-all/cancel', isCancelRestartAllResponse)
}
