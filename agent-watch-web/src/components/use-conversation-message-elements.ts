import { createElement, useMemo } from 'react'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { getVisibleConversationMessageEntries } from '#components/conversation-message-timeline'
import type {
  PendingPermissionActions,
  PendingPermissionActionState,
} from '#components/permission-card'
import type { HeldPromptProps } from '#components/use-held-prompt-actions'
import type { UndeliveredMessageProps } from '#components/user-with-content'
import type {
  ChatItem,
  OpenInTerminalStatus,
  RewindMode,
  Session,
  SessionActions,
  UserContentPart,
} from '#types'

export type UseConversationMessageElementsOptions = {
  messages: readonly ChatItem[]
  messageImageSources?: Readonly<
    Record<string, Readonly<Record<string, string | null>>>
  >
  start: number
  questionKeyboardActive?: boolean
  sessionCategory: Session['category']
  isTurnRunning?: boolean
  sessionId?: string
  compactingStartedAt: string | undefined
  sessionEngine: Session['engine']
  actions: SessionActions | null
  actionsReady: boolean
  isMobile: boolean
  isSessionResuming: boolean
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
  onOpenInTerminal: () => void
  openInTerminalStatus: OpenInTerminalStatus
  onSelectSession: (id: string) => void
  onRewind?: (
    messageId: string,
    mode: RewindMode,
    draft: string,
    messageTimestamp?: string,
  ) => Promise<boolean>
  pendingActions: PendingPermissionActions
  now: Date
  isSessionEnded: boolean
  messageActionsOpenAt?: number | null
  onMobileMessageTap?: (index: number | null) => void
  undeliveredPromptActions: {
    resend: (messageIds: readonly string[], resume: boolean) => void
    discard: (messageIds: readonly string[]) => void
    getBusyAction: (
      messageIds: readonly string[],
    ) => 'resend' | 'discard' | null
    getError: (messageIds: readonly string[]) => string | undefined
  }
  heldPrompt?: (message: ChatItem) => HeldPromptProps | undefined
  hiddenPendingCardKeys?: readonly string[]
}

function contentIdentity(content: readonly UserContentPart[]): string[] {
  return content.flatMap((part) => {
    switch (part.type) {
      case 'text':
        return ['text', part.text]
      case 'image':
        return ['image', part.source, String(part.available)]
      case 'file':
        return ['file', part.name]
    }
  })
}

function getConversationMessageIdentity(message: ChatItem): string {
  switch (message.type) {
    case 'proposal':
    case 'todo':
      return `${message.type}:${message.sourceSession?.id ?? ''}:${String(message.seq)}`
    case 'question':
      return message.requestId === undefined
        ? `${message.type}:${JSON.stringify([
            ...message.questions.map((question) => [
              question.header ?? '',
              question.question,
              String(question.multi_select),
              ...question.choices.flatMap((choice) => [
                choice.label,
                choice.description ?? '',
              ]),
            ]),
            ...(message.timestamp === undefined ? [] : [message.timestamp]),
          ])}`
        : `${message.type}:${message.requestId}`
    case 'permission':
      return message.requestId === undefined
        ? `${message.type}:${JSON.stringify([
            message.tool,
            message.description,
            message.items ?? [],
          ])}`
        : `${message.type}:${message.requestId}`
    case 'permission_denied':
      return `${message.type}:${String(message.seq)}`
    case 'tool_summary': {
      return `${message.type}:${JSON.stringify([
        message.summary,
        message.operations ?? [],
        message.items ?? [],
        ...(message.timestamp === undefined ? [] : [message.timestamp]),
      ])}`
    }
    case 'tool_in_progress':
      return `${message.type}:${JSON.stringify([
        message.tool,
        message.target ?? '',
        message.items ?? [],
      ])}`
    case 'user':
      return message.timestamp === undefined
        ? `${message.type}:${JSON.stringify([message.from ?? '', message.text])}`
        : `${message.type}:${JSON.stringify([message.from ?? '', message.timestamp])}`
    case 'queued_user':
    case 'user_with_content':
      return message.timestamp === undefined
        ? `${message.type}:${JSON.stringify([
            message.from ?? '',
            ...contentIdentity(message.content),
          ])}`
        : `${message.type}:${JSON.stringify([message.from ?? '', message.timestamp])}`
    case 'peer':
      return message.timestamp === undefined
        ? `${message.type}:${JSON.stringify([
            message.direction,
            message.session_id,
            ...contentIdentity(message.content),
          ])}`
        : `${message.type}:${JSON.stringify([message.direction, message.session_id, message.timestamp])}`
    case 'subagent_report':
      return `${message.type}:${JSON.stringify([
        message.agent_id,
        // Not the description, which can be filled in after the report arrives.
        message.text,
        ...(message.timestamp === undefined ? [] : [message.timestamp]),
      ])}`
    case 'event':
      return message.timestamp === undefined
        ? `${message.type}:${JSON.stringify([
            message.kind,
            message.text,
            String(message.failed),
          ])}`
        : `${message.type}:${JSON.stringify([message.kind, message.timestamp])}`
    case 'assistant':
    case 'narration':
      // Several rows can share a timestamp, so the text stays.
      return `${message.type}:${JSON.stringify([
        message.text,
        ...(message.timestamp === undefined ? [] : [message.timestamp]),
      ])}`
    case 'thinking':
      return `${message.type}:${JSON.stringify([message.text])}`
    case 'file_attachment':
      return `${message.type}:${JSON.stringify([
        message.caption ?? '',
        message.timestamp ?? '',
        ...message.files.flatMap((file) => [file.source, file.name]),
      ])}`
  }
}

export function useConversationMessageElements({
  messages,
  messageImageSources,
  start,
  questionKeyboardActive = true,
  sessionCategory,
  isTurnRunning = false,
  sessionId,
  compactingStartedAt,
  sessionEngine,
  actions,
  actionsReady,
  isMobile,
  isSessionResuming,
  onAction,
  onCommandExecuted,
  onCommandStarted,
  onOpenInTerminal,
  openInTerminalStatus,
  onSelectSession,
  onRewind,
  pendingActions,
  now,
  isSessionEnded,
  messageActionsOpenAt = null,
  onMobileMessageTap,
  undeliveredPromptActions,
  heldPrompt,
  hiddenPendingCardKeys = [],
}: UseConversationMessageElementsOptions) {
  return useMemo(() => {
    const activeTool = messages.findLast(
      (message) => message.type === 'tool_in_progress',
    )
    const conversationMessages = getVisibleConversationMessageEntries(
      messages,
      sessionCategory,
      compactingStartedAt,
    )
    const keyOccurrences = new Map<string, number>()
    const hiddenPendingCardKeySet = new Set(hiddenPendingCardKeys)
    const undeliveredStateByIndex = new Map<number, UndeliveredMessageProps>()
    for (let index = 0; index < conversationMessages.length;) {
      const entry = conversationMessages[index]
      if (
        entry === undefined ||
        entry.message.type !== 'queued_user' ||
        entry.message.undelivered !== true
      ) {
        index += 1
        continue
      }
      const group = [entry]
      let end = index + 1
      while (end < conversationMessages.length) {
        const candidate = conversationMessages[end]
        if (
          candidate?.message.type !== 'queued_user' ||
          candidate.message.undelivered !== true
        ) {
          break
        }
        group.push(candidate)
        end += 1
      }
      const messageIds = group.flatMap(({ message }) =>
        message.type === 'queued_user' && message.queuedPromptId !== undefined
          ? [message.queuedPromptId]
          : [],
      )
      const busyAction = undeliveredPromptActions.getBusyAction(messageIds)
      for (const { index: messageIndex } of group.slice(0, -1)) {
        undeliveredStateByIndex.set(messageIndex, {
          state: 'grouped',
          count: group.length,
          messageIds: [],
          pending: busyAction !== null,
          actionsReady: actionsReady && !isSessionResuming,
          canResume: actions?.resume !== false && actions?.startup !== 'stuck',
        })
      }
      const last = group.at(-1)
      if (last !== undefined) {
        const error = undeliveredPromptActions.getError(messageIds)
        undeliveredStateByIndex.set(last.index, {
          state:
            busyAction === 'resend'
              ? 'resending'
              : isSessionEnded
                ? 'resumeResend'
                : 'resend',
          count: group.length,
          messageIds,
          pending: busyAction !== null,
          actionsReady: actionsReady && !isSessionResuming,
          canResume: actions?.resume !== false && actions?.startup !== 'stuck',
          ...(error === undefined ? {} : { error }),
          onResend: undeliveredPromptActions.resend,
          onDiscard: undeliveredPromptActions.discard,
        })
      }
      index = end
    }
    const rows = conversationMessages.map(({ message, index }) => {
      const messagePendingAction: PendingPermissionActionState =
        message.type === 'permission' && message.requestId !== undefined
          ? (pendingActions[message.requestId] ?? null)
          : message.type === 'permission_denied'
            ? (pendingActions[`permission-denied-${String(message.seq)}`] ??
              null)
            : null
      const identity = getConversationMessageIdentity(message)
      const occurrence = keyOccurrences.get(identity) ?? 0
      keyOccurrences.set(identity, occurrence + 1)
      const undelivered = undeliveredStateByIndex.get(index)
      const held = heldPrompt?.(message)
      const messageActionsIndex = start + index
      const supportsMessageActions =
        message.type === 'user' ||
        message.type === 'queued_user' ||
        message.type === 'user_with_content' ||
        message.type === 'assistant'

      return {
        message,
        element:
          (message.type === 'proposal' || message.type === 'todo') &&
          hiddenPendingCardKeySet.has(`${message.type}:${String(message.seq)}`)
            ? null
            : createElement(ConversationMessageRow, {
                key: `${identity}:${String(occurrence)}`,
                actions,
                actionsReady,
                isMobile,
                ...(message.type === 'question'
                  ? { questionKeyboardActive }
                  : {}),
                ...(message.type === 'tool_summary' ? { isTurnRunning } : {}),
                message,
                ...(supportsMessageActions && isMobile
                  ? {
                      messageActionsOpen:
                        messageActionsOpenAt === messageActionsIndex,
                      messageActionsIndex,
                      ...(onMobileMessageTap === undefined
                        ? {}
                        : { onMobileMessageTap }),
                    }
                  : {}),
                ...(undelivered === undefined ? {} : { undelivered }),
                ...(held === undefined ? {} : { held }),
                ...((message.type === 'assistant' ||
                  message.type === 'todo' ||
                  message.type === 'proposal' ||
                  (message.type === 'event' && message.todo !== undefined) ||
                  (message.type === 'user' &&
                    message.proposalAnswer !== undefined)) &&
                messageImageSources?.[String(start + index)] !== undefined
                  ? {
                      imageSources: messageImageSources[String(start + index)],
                    }
                  : {}),
                onAction,
                ...(onCommandExecuted === undefined
                  ? {}
                  : { onCommandExecuted }),
                ...(onCommandStarted === undefined ? {} : { onCommandStarted }),
                conversationIndex: start + index,
                onOpenInTerminal,
                onSelectSession,
                ...(onRewind === undefined ? {} : { onRewind }),
                pendingAction: messagePendingAction,
                openInTerminalStatus,
                sessionEngine,
                ...(sessionId === undefined ? {} : { sessionId }),
                now,
              }),
      }
    })

    return {
      activeTool,
      conversationMessageCount: conversationMessages.length,
      conversationMessageIndices: conversationMessages.map(
        ({ index }) => start + index,
      ),
      conversationMessageTimestamps: conversationMessages.map(({ message }) =>
        'timestamp' in message ? message.timestamp : undefined,
      ),
      elements: rows.map(({ element }) => element),
    }
  }, [
    actions,
    actionsReady,
    compactingStartedAt,
    isMobile,
    isSessionResuming,
    isSessionEnded,
    messageActionsOpenAt,
    messages,
    messageImageSources,
    start,
    now,
    onAction,
    onCommandExecuted,
    onCommandStarted,
    onOpenInTerminal,
    onSelectSession,
    onRewind,
    undeliveredPromptActions,
    heldPrompt,
    openInTerminalStatus,
    onMobileMessageTap,
    pendingActions,
    questionKeyboardActive,
    sessionCategory,
    isTurnRunning,
    sessionEngine,
    sessionId,
    hiddenPendingCardKeys,
  ])
}
