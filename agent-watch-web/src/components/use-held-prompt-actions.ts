import {
  type AsyncActionOutcome,
  isAsyncActionRunningStatus,
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { prependSessionAttachments } from '#components/use-attachments'
import { prependComposerDraftForSession } from '#components/use-composer-draft'
import { isOkResponse, postQueuedPromptAction } from '#queued-prompt-http'
import type { ChatItem } from '#types'

export type HeldPromptProps = {
  // Send now and Cancel cannot be used: one of them is running, or the server
  // does not have the message yet.
  busy: boolean
  onSendNow: () => void
  onCancel: () => void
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
        error: 'The message was already sent or cancelled.',
        retryable: false,
      }
    : { status, error: message }
}

// Send now and Cancel of the messages the server holds until the session is
// idle.
export function useHeldPromptActions({
  sessionId,
  sessionTitle,
  onRefresh,
}: {
  sessionId: string
  sessionTitle: string
  onRefresh: () => Promise<void>
}) {
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  // Read from the actions, so it holds after leaving the session and on Retry.
  const actions = useOptionalAsyncActionFeedback()?.actions ?? []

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
        await onRefresh()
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
        if (result.isOk()) {
          prependSessionAttachments(sessionId, result.value.attachments)
          prependComposerDraftForSession(sessionId, result.value.content)
        }
        await onRefresh()
        return result.match(
          (): AsyncActionOutcome => ({ status: 'messageCancelled' }),
          (error) => failure('cancelMessageFailed', error),
        )
      },
    })
  }

  return (message: ChatItem): HeldPromptProps | undefined => {
    if (message.type !== 'queued_user' || message.whenIdle !== true) return
    const id = message.queuedPromptId
    return {
      busy:
        // The server does not have the message yet.
        message.sending === true ||
        id === undefined ||
        actions.some(
          (action) =>
            action.queuedPromptId === id &&
            isAsyncActionRunningStatus(action.status),
        ),
      onSendNow: () => {
        if (id !== undefined) sendNow(id)
      },
      onCancel: () => {
        if (id !== undefined) cancel(id)
      },
    }
  }
}
