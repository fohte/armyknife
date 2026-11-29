import { useCallback, useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { isSessionActions } from '#components/conversation-pane-response'
import { postQueuedPromptAction } from '#queued-prompt-http'
import { requestGetJson } from '#session-operation-http'

type BusyAction = 'resend' | 'discard'
type UndeliveredPromptAction = BusyAction
type PromptActionError = {
  message: string
  resendStop?: {
    failedMessagePosition: number
    totalCount: number
    unsentCount: number
  }
}
const actionPollTimeoutMs = 5_000
const resumeActionTimeoutMs = 35_000

function formatResendStop(
  failedMessagePosition: number,
  totalCount: number,
  unsentCount: number,
  reason: string,
) {
  return `Resend stopped at message ${String(failedMessagePosition)} of ${String(totalCount)}; ${String(unsentCount)} ${unsentCount === 1 ? 'message was' : 'messages were'} not sent: ${reason}`
}

function isAborted(signal: AbortSignal) {
  return signal.aborted
}

function waitForResumeAction(
  onResume: () => Promise<boolean>,
  signal: AbortSignal,
  deadline: number,
): Promise<boolean | null> {
  return new Promise((resolve) => {
    const timeoutRef: { current: number | null } = { current: null }
    const finish = (result: boolean | null) => {
      if (timeoutRef.current !== null) {
        window.clearTimeout(timeoutRef.current)
      }
      signal.removeEventListener('abort', abort)
      resolve(result)
    }
    const abort = () => {
      finish(null)
    }
    timeoutRef.current = window.setTimeout(
      () => {
        finish(false)
      },
      Math.max(0, deadline - Date.now()),
    )
    signal.addEventListener('abort', abort, { once: true })
    if (isAborted(signal)) {
      abort()
    }
    void Promise.resolve()
      .then(onResume)
      .then(
        (result) => {
          finish(result)
        },
        () => {
          finish(false)
        },
      )
  })
}

type UseUndeliveredPromptActionsOptions = {
  sessionId: string
  sessionTitle: string
  onResume: () => Promise<boolean>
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

function wait(milliseconds: number, signal: AbortSignal) {
  return new Promise<void>((resolve) => {
    const timeoutRef: { current: number | null } = { current: null }
    const finish = () => {
      if (timeoutRef.current !== null) {
        window.clearTimeout(timeoutRef.current)
      }
      signal.removeEventListener('abort', finish)
      resolve()
    }
    timeoutRef.current = window.setTimeout(finish, milliseconds)
    signal.addEventListener('abort', finish, { once: true })
    if (signal.aborted) finish()
  })
}

async function waitForSessionToRun(
  sessionId: string,
  signal: AbortSignal,
  deadline: number,
): Promise<string | null> {
  while (!isAborted(signal) && Date.now() < deadline) {
    const pollController = new AbortController()
    const abortPoll = () => {
      pollController.abort()
    }
    let timedOut = false
    const pollTimedOut = () => timedOut
    signal.addEventListener('abort', abortPoll, { once: true })
    const timeout = window.setTimeout(
      () => {
        timedOut = true
        pollController.abort()
      },
      Math.min(actionPollTimeoutMs, deadline - Date.now()),
    )
    const result = await requestGetJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/actions`,
      isSessionActions,
      { signal: pollController.signal },
    )
    window.clearTimeout(timeout)
    signal.removeEventListener('abort', abortPoll)
    if (isAborted(signal)) return null
    if (pollTimedOut()) {
      return 'Timed out waiting for the session to resume.'
    }
    if (result.isErr()) {
      return result.error.message
    }
    if (result.value.message && result.value.startup === undefined) return null
    if (result.value.startup === 'stuck') {
      return 'The session could not be resumed.'
    }
    await wait(Math.min(250, deadline - Date.now()), signal)
  }

  return isAborted(signal) ? null : 'The session did not resume in time.'
}

export function useUndeliveredPromptActions({
  sessionId,
  sessionTitle,
  onResume,
  onRefresh,
}: UseUndeliveredPromptActionsOptions) {
  const actionFeedback = useOptionalAsyncActionFeedback()
  const [busyActions, setBusyActions] = useState<Record<string, BusyAction>>({})
  const [errors, setErrors] = useState<Record<string, PromptActionError>>({})
  const busyActionsRef = useRef<Record<string, BusyAction>>({})
  const sessionIdRef = useRef(sessionId)
  const mountedRef = useRef(false)
  const controllersRef = useRef(new Set<AbortController>())
  sessionIdRef.current = sessionId

  useEffect(() => {
    mountedRef.current = true
    busyActionsRef.current = {}
    setBusyActions({})
    setErrors({})
    return () => {
      mountedRef.current = false
      for (const controller of controllersRef.current) controller.abort()
      controllersRef.current.clear()
    }
  }, [sessionId])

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

      const runSessionId = sessionId
      const controller = new AbortController()
      controllersRef.current.add(controller)
      const { signal } = controller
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

      const nextErrors: Record<string, PromptActionError> = {}
      let resumeError: string | null = null
      let attemptedResendCount = 0
      let successfulResendCount = 0
      const finish = () => {
        controllersRef.current.delete(controller)
        if (!mountedRef.current || sessionIdRef.current !== runSessionId) return
        busyActionsRef.current = Object.fromEntries(
          Object.entries(busyActionsRef.current).filter(
            ([id]) => !uniqueMessageIds.includes(id),
          ),
        )
        setBusyActions({ ...busyActionsRef.current })
        setErrors((current) => ({ ...current, ...nextErrors }))
      }
      const isRunStale = () =>
        isAborted(signal) || sessionIdRef.current !== runSessionId
      if (resume) {
        const resumeDeadline = Date.now() + resumeActionTimeoutMs
        const resumed = await waitForResumeAction(
          onResume,
          signal,
          resumeDeadline,
        )
        if (resumed === null || isRunStale()) {
          finish()
          return
        }
        resumeError = resumed
          ? await waitForSessionToRun(runSessionId, signal, resumeDeadline)
          : 'The session could not be resumed.'
      }
      if (isRunStale()) {
        finish()
        return
      }

      if (resumeError !== null) {
        for (const messageId of uniqueMessageIds) {
          nextErrors[messageId] = { message: resumeError }
        }
      } else {
        for (const messageId of uniqueMessageIds) {
          if (isRunStale()) {
            finish()
            return
          }
          if (action === 'resend') attemptedResendCount += 1
          const result = await postQueuedPromptAction(
            runSessionId,
            messageId,
            action,
            action === 'resend' ? isResendResponse : isDiscardResponse,
            signal,
          )
          if (isRunStale()) {
            finish()
            return
          }
          if (result.isErr()) {
            nextErrors[messageId] = {
              message: result.error.message,
              ...(action === 'resend' && uniqueMessageIds.length > 1
                ? {
                    resendStop: {
                      failedMessagePosition: attemptedResendCount,
                      totalCount: uniqueMessageIds.length,
                      unsentCount:
                        uniqueMessageIds.length - successfulResendCount,
                    },
                  }
                : {}),
            }
            if (action === 'resend') break
          } else if (action === 'resend') {
            successfulResendCount += 1
          }
        }
      }

      if (isRunStale()) {
        finish()
        return
      }
      await onRefresh()
      if (isRunStale()) {
        finish()
        return
      }

      const failureDetails = [
        ...new Set(Object.values(nextErrors).map(({ message }) => message)),
      ]
      const failedMessageCount = Object.keys(nextErrors).length
      const unsentMessageCount = uniqueMessageIds.length - successfulResendCount
      const resendFailureSummary =
        uniqueMessageIds.length > 1
          ? formatResendStop(
              attemptedResendCount,
              uniqueMessageIds.length,
              unsentMessageCount,
              failureDetails.join('; '),
            )
          : `Resend failed for message ${String(attemptedResendCount)} of ${String(uniqueMessageIds.length)}: ${failureDetails.join('; ')}`
      const failureSummary =
        action === 'resend' && resumeError === null
          ? resendFailureSummary
          : failedMessageCount < uniqueMessageIds.length
            ? `${String(failedMessageCount)} of ${String(uniqueMessageIds.length)} messages failed: ${failureDetails.join('; ')}`
            : failureDetails.join('; ')
      if (failureDetails.length > 0 && actionFeedback !== null) {
        const prefix =
          resumeError === null ? 'Discard failed' : 'Resume and resend failed'
        const error =
          action === 'resend' && resumeError === null
            ? failureSummary
            : `${prefix}: ${failureSummary}`
        actionFeedback.start({
          kind: 'undelivered_message',
          sessionId: runSessionId,
          sessionTitle,
          run: () =>
            Promise.resolve({
              status: 'undeliveredMessageActionFailed',
              error,
              retryable: false,
            }),
        })
      }
      finish()
    },
    [actionFeedback, onRefresh, onResume, sessionId, sessionTitle],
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
      const messageErrors = messageIds.flatMap((id) =>
        errors[id] === undefined ? [] : [errors[id]],
      )
      if (messageErrors.length === 0) return undefined
      if (messageIds.length === 1) return messageErrors[0]?.message
      const resendError = messageErrors.find(
        (error) => error.resendStop !== undefined,
      )
      if (resendError?.resendStop !== undefined) {
        const resendStop = resendError.resendStop
        return formatResendStop(
          resendStop.failedMessagePosition,
          resendStop.totalCount,
          resendStop.unsentCount,
          resendError.message,
        )
      }
      const messages = [...new Set(messageErrors.map(({ message }) => message))]
      return `${String(messageErrors.length)} of ${String(messageIds.length)} messages failed: ${messages.join('; ')}`
    },
    [errors],
  )

  return { discard, getBusyAction, getError, resend }
}
