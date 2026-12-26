import { useEffect, useRef } from 'react'

import {
  type AsyncActionOutcome,
  isAsyncActionRunningStatus,
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import {
  isUnread,
  isWaitingForIdle,
  userCommandResult,
  type UserMessage,
} from '#components/own-message'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import { prependSessionAttachments } from '#components/use-attachments'
import { prependComposerDraftForSession } from '#components/use-composer-draft'
import { isOkResponse, postQueuedPromptAction } from '#queued-prompt-http'
import type { ChatItem, Session } from '#types'

export type HeldPromptProps = {
  // Send now and Cancel cannot be used: one of them is running, the message is
  // already cancelled, or the server does not have it yet.
  busy: boolean
  sendLabel?: string
  // How many messages a failed turn left unsent. Set on the last of them.
  unsentCount?: number
  // Left out on all but the last of several queued messages, which sends them all.
  onSendNow?: () => void
  // Left out where the engine cannot take the message back.
  onCancel?: () => void
}

type CancelResponse = {
  ok: true
  content: string
  attachments: { name: string; mimeType?: string; data: string }[]
}

function isCancelResponse(value: unknown): value is CancelResponse {
  return (
    isOkResponse(value) &&
    'content' in value &&
    typeof value.content === 'string' &&
    'attachments' in value &&
    Array.isArray(value.attachments) &&
    value.attachments.every(
      (attachment: unknown) =>
        typeof attachment === 'object' &&
        attachment !== null &&
        'name' in attachment &&
        typeof attachment.name === 'string' &&
        'data' in attachment &&
        typeof attachment.data === 'string' &&
        (!('mimeType' in attachment) ||
          typeof attachment.mimeType === 'string'),
    )
  )
}

function failure(
  status: 'sendMessageFailed' | 'cancelMessageFailed',
  { message }: Error,
): AsyncActionOutcome {
  return message === 'queued prompt is not held'
    ? {
        status,
        error: 'The message is no longer waiting.',
        retryable: false,
      }
    : { status, error: message }
}

// Handed to the agent from watch-web and not read yet.
function isQueued(message: UserMessage) {
  return (
    isUnread(message) &&
    !isWaitingForIdle(message) &&
    message.queuedPromptId !== undefined &&
    userCommandResult(message) === null
  )
}

// Send now and Cancel of the messages the agent has not read.
export function useHeldPromptActions({
  sessionId,
  sessionTitle,
  sessionEngine,
  messages,
  onRefresh,
}: {
  sessionId: string
  sessionTitle: string
  sessionEngine: Session['engine']
  // Every loaded range, the latest last. The ranges can overlap.
  messages: readonly ChatItem[]
  onRefresh: () => Promise<void>
}) {
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  // Read from the actions, so it holds after leaving the session and on Retry.
  const actions = useOptionalAsyncActionFeedback()?.actions ?? []

  const cache = useSessionConversationCache()
  const onRefreshRef = useRef(onRefresh)
  onRefreshRef.current = onRefresh
  useEffect(
    () => cache?.subscribeReload(sessionId, () => onRefreshRef.current()),
    [cache, sessionId],
  )
  // The result can arrive, or be retried, after this conversation is replaced.
  const reload = async () => {
    await (cache === null ? onRefresh() : cache.reloadConversation(sessionId))
  }

  const sendNow = (queuedPromptId: string) => {
    startAsyncAction({
      kind: 'send_held_message',
      sessionId,
      sessionTitle,
      queuedPromptId,
      run: async () => {
        const result = await postQueuedPromptAction(
          sessionId,
          queuedPromptId,
          'send-now',
          isOkResponse,
        )
        await reload()
        return result.match(
          (): AsyncActionOutcome => ({ status: 'messageSent' }),
          (error) => failure('sendMessageFailed', error),
        )
      },
    })
  }

  const cancel = (queuedPromptId: string) => {
    startAsyncAction({
      kind: 'cancel_held_message',
      sessionId,
      sessionTitle,
      queuedPromptId,
      run: async () => {
        const result = await postQueuedPromptAction(
          sessionId,
          queuedPromptId,
          'cancel',
          isCancelResponse,
        )
        // Cancel returns the same message every time, and a failed one can be
        // retried after another has restored it.
        if (
          result.isOk() &&
          cache?.isPromptCancelled(queuedPromptId) !== true
        ) {
          cache?.markPromptCancelled(queuedPromptId)
          prependSessionAttachments(sessionId, result.value.attachments)
          prependComposerDraftForSession(sessionId, result.value.content)
        }
        await reload()
        return result.match(
          (): AsyncActionOutcome => ({ status: 'messageCancelled' }),
          (error) => failure('cancelMessageFailed', error),
        )
      },
    })
  }

  const queuedIds = messages.flatMap((message) =>
    message.type === 'queued_user' && isQueued(message)
      ? [message.queuedPromptId]
      : [],
  )
  const queuedCount = new Set(queuedIds).size
  const lastQueuedId = queuedIds.at(-1)
  const unsentIds = messages.flatMap((message) =>
    message.type === 'queued_user' && message.turnFailed === true
      ? [message.queuedPromptId]
      : [],
  )
  const runningActions = actions.filter((action) =>
    isAsyncActionRunningStatus(action.status),
  )
  // Send now on a queued message hands over all of them.
  const sendingQueued = runningActions.some(
    (action) =>
      action.kind === 'send_held_message' &&
      queuedIds.includes(action.queuedPromptId),
  )

  return (message: ChatItem): HeldPromptProps | undefined => {
    if (message.type !== 'queued_user') return
    const queued = isQueued(message)
    if (!queued && message.whenIdle !== true) return
    const id = message.queuedPromptId
    const sends = !queued || queuedCount === 1 || id === lastQueuedId
    const cancels = !queued || sessionEngine !== 'codex'
    if (!sends && !cancels) return
    return {
      busy:
        // The server does not have the message yet.
        message.sending === true ||
        id === undefined ||
        cache?.isPromptCancelled(id) === true ||
        (queued && sendingQueued) ||
        runningActions.some((action) => action.queuedPromptId === id),
      ...(queued && queuedCount > 1
        ? { sendLabel: `Send all ${String(queuedCount)} now` }
        : {}),
      ...(message.turnFailed === true && id === unsentIds.at(-1)
        ? { unsentCount: new Set(unsentIds).size }
        : {}),
      ...(sends
        ? {
            onSendNow: () => {
              if (id !== undefined) sendNow(id)
            },
          }
        : {}),
      ...(cancels
        ? {
            onCancel: () => {
              if (id !== undefined) cancel(id)
            },
          }
        : {}),
    }
  }
}
