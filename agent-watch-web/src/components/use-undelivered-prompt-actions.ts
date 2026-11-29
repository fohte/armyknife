import { useCallback, useRef, useState } from 'react'

import { isSessionActions } from '#components/conversation-pane-response'
import {
  postQueuedPromptAction,
  requestSessionActions,
} from '#queued-prompt-http'

type BusyAction = 'resend' | 'discard'
type UndeliveredPromptAction = 'resend' | 'discard'
const actionPollTimeoutMs = 5_000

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

  while (Date.now() < deadline) {
    const controller = new AbortController()
    const timeout = window.setTimeout(() => {
      controller.abort()
    }, actionPollTimeoutMs)
    const result = await requestSessionActions(
      sessionId,
      controller.signal,
      isSessionActions,
    )
    window.clearTimeout(timeout)
    if (result.isErr()) {
      return controller.signal.aborted
        ? 'Timed out waiting for the session to resume.'
        : result.error.message
    }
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
        const result = await postQueuedPromptAction(
          sessionId,
          messageId,
          action,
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
