import { requestPostJson } from '#session-operation-http'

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
