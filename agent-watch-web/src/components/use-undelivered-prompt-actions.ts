import { ResultAsync } from 'neverthrow'
import { useCallback, useRef, useState } from 'react'

import { jsonFromResponse, requestJson } from '#api-requests'
import { isSessionActions } from '#components/conversation-pane-response'

type BusyAction = 'resend' | 'discard'
type UndeliveredPromptAction = 'resend' | 'discard'

function toError(error: unknown) {
  return error instanceof Error
    ? error
    : new Error('Undelivered prompt request failed', { cause: error })
}

function requestPostJson<T>(
  url: string,
  validate: (value: unknown) => value is T,
) {
  return ResultAsync.fromPromise(
    // The queued prompt routes only accept POST requests.
    // eslint-disable-next-line no-restricted-syntax -- This API mutation requires POST.
    fetch(url, { method: 'POST' }),
    toError,
  ).andThen((response) => jsonFromResponse(response, validate))
}

type UseUndeliveredPromptActionsOptions = {
  sessionId: string
  onAction: (action: string) => Promise<boolean>
  onRefresh: () => Promise<void>
}

function isResendResponse(
  value: unknown,
): value is { ok: true; queuedPromptId: string } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'ok' in value &&
    value.ok === true &&
    'queuedPromptId' in value &&
    typeof value.queuedPromptId === 'string'
  )
}

function isDiscardResponse(value: unknown): value is { ok: true } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'ok' in value &&
    value.ok === true
  )
}

function wait(milliseconds: number) {
  return new Promise<void>((resolve) => {
    window.setTimeout(resolve, milliseconds)
  })
}

async function waitForSessionToRun(sessionId: string): Promise<string | null> {
  const deadline = Date.now() + 35_000
  const url = `/api/sessions/${encodeURIComponent(sessionId)}/actions`

  while (Date.now() < deadline) {
    const result = await requestJson(url, isSessionActions)
    if (result.isErr()) return result.error.message
    if (result.value.message && result.value.startup === undefined) return null
    if (result.value.startup === 'stuck') {
      return 'The session could not be resumed.'
    }
    await wait(250)
  }

  return 'The session did not resume in time.'
}

export function useUndeliveredPromptActions({
  sessionId,
  onAction,
  onRefresh,
}: UseUndeliveredPromptActionsOptions) {
  const [busyActions, setBusyActions] = useState<Record<string, BusyAction>>({})
  const [errors, setErrors] = useState<Record<string, string>>({})
  const busyActionsRef = useRef<Record<string, BusyAction>>({})

  const run = useCallback(
    async (
      messageIds: readonly string[],
      action: UndeliveredPromptAction,
      resume: boolean,
    ) => {
      const uniqueMessageIds = [...new Set(messageIds)]
      if (
        uniqueMessageIds.length === 0 ||
        uniqueMessageIds.some((id) => busyActionsRef.current[id] !== undefined)
      ) {
        return
      }

      const busy = Object.fromEntries(
        uniqueMessageIds.map((id) => [id, action]),
      )
      busyActionsRef.current = { ...busyActionsRef.current, ...busy }
      setBusyActions({ ...busyActionsRef.current })
      setErrors((current) => {
        return Object.fromEntries(
          Object.entries(current).filter(
            ([id]) => !uniqueMessageIds.includes(id),
          ),
        )
      })

      let resumeError: string | null = null
      if (resume) {
        const resumed = await onAction('resume')
        if (!resumed) {
          resumeError = 'The session could not be resumed.'
        } else {
          resumeError = await waitForSessionToRun(sessionId)
        }
      }

      const nextErrors: Record<string, string> = {}
      for (const messageId of uniqueMessageIds) {
        if (resumeError !== null) {
          nextErrors[messageId] = resumeError
          continue
        }
        const endpoint =
          `/api/sessions/${encodeURIComponent(sessionId)}/queued-prompts/` +
          `${encodeURIComponent(messageId)}/${action}`
        const result = await requestPostJson(
          endpoint,
          action === 'resend' ? isResendResponse : isDiscardResponse,
        )
        if (result.isErr()) nextErrors[messageId] = result.error.message
      }

      await onRefresh()
      busyActionsRef.current = Object.fromEntries(
        Object.entries(busyActionsRef.current).filter(
          ([id]) => !uniqueMessageIds.includes(id),
        ),
      )
      setBusyActions({ ...busyActionsRef.current })
      setErrors((current) => ({ ...current, ...nextErrors }))
    },
    [onAction, onRefresh, sessionId],
  )

  const resend = useCallback(
    (messageIds: readonly string[], resume: boolean) => {
      void run(messageIds, 'resend', resume)
    },
    [run],
  )
  const discard = useCallback(
    (messageIds: readonly string[]) => {
      void run(messageIds, 'discard', false)
    },
    [run],
  )

  const getBusyAction = useCallback(
    (messageIds: readonly string[]) =>
      messageIds.some((id) => busyActions[id] === 'resend')
        ? 'resend'
        : messageIds.some((id) => busyActions[id] === 'discard')
          ? 'discard'
          : null,
    [busyActions],
  )
  const getError = useCallback(
    (messageIds: readonly string[]) => {
      const messages = [
        ...new Set(messageIds.flatMap((id) => errors[id] ?? [])),
      ]
      if (messages.length === 0) return undefined
      if (messageIds.length === 1) return messages[0]
      const failedCount = messageIds.filter(
        (id) => errors[id] !== undefined,
      ).length
      return `${String(failedCount)} of ${String(messageIds.length)} messages failed: ${messages.join('; ')}`
    },
    [errors],
  )

  return { discard, getBusyAction, getError, resend }
}
