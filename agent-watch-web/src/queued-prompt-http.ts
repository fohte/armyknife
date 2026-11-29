import { ResultAsync } from 'neverthrow'

import { jsonFromResponse } from '#api-requests'

function toError(error: unknown) {
  return error instanceof Error
    ? error
    : new Error('Queued prompt request failed', { cause: error })
}

export function postQueuedPromptAction<T>(
  sessionId: string,
  messageId: string,
  action: 'resend' | 'discard',
  validate: (value: unknown) => value is T,
) {
  const url =
    `/api/sessions/${encodeURIComponent(sessionId)}/queued-prompts/` +
    `${encodeURIComponent(messageId)}/${action}`
  return ResultAsync.fromPromise(
    fetch(url, { method: 'POST' }),
    toError,
  ).andThen((response) => jsonFromResponse(response, validate))
}

export function requestSessionActions<T>(
  sessionId: string,
  signal: AbortSignal,
  validate: (value: unknown) => value is T,
) {
  const url = `/api/sessions/${encodeURIComponent(sessionId)}/actions`
  return ResultAsync.fromPromise(fetch(url, { signal }), toError).andThen(
    (response) => jsonFromResponse(response, validate),
  )
}
