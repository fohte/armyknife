import { requestPostJson } from '#session-operation-http'

export function isOkResponse(value: unknown): value is { ok: true } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'ok' in value &&
    value.ok === true
  )
}

export function postQueuedPromptAction<T>(
  sessionId: string,
  messageId: string,
  action: 'resend' | 'discard' | 'send-now' | 'cancel',
  validate: (value: unknown) => value is T,
  signal?: AbortSignal,
) {
  const url =
    `/api/sessions/${encodeURIComponent(sessionId)}/queued-prompts/` +
    `${encodeURIComponent(messageId)}/${action}`
  return requestPostJson(url, validate, {
    ...(signal === undefined ? {} : { signal }),
  })
}
