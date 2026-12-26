import { useCallback, useEffect, useMemo, useOptimistic, useRef } from 'react'

import { commandResultMatchesCommands } from '#components/command-result-message'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import type { LinkedConversationMessage } from '#components/use-conversation-message-highlight'
import { useConversationPaneData } from '#components/use-conversation-pane-data'
import { useConversationPaneOperation } from '#components/use-conversation-pane-operation'
import { useConversationPanePendingPermissionActions } from '#components/use-conversation-pane-pending-permission-actions'
import { useConversationPaneResumeRetry } from '#components/use-conversation-pane-resume-retry'
import { useConversationPaneTerminalAction } from '#components/use-conversation-pane-terminal-action'
import { useStartupDeadlineRefresh } from '#components/use-startup-deadline-refresh'
import { useSessionOperations } from '#session-operation-context'
import {
  applyConversationOperation,
  type SessionOperation,
} from '#session-operations'
import type { ConversationResponse, Session } from '#types'

type UseConversationPaneSessionOptions = {
  session: Session
  refreshKey: number
  linkedMessage?: LinkedConversationMessage | null
  onLinkedMessageMissing?: (messageId: string, requestId: number) => void
  onOptimisticSessionOperation?:
    ((operation: SessionOperation) => void) | undefined
  errorScope?: string
}

// The conversation of a session and what can be done to it, for every screen
// that shows a part of it.
export function useConversationPaneSession({
  session,
  refreshKey,
  linkedMessage = null,
  onLinkedMessageMissing,
  onOptimisticSessionOperation,
  errorScope,
}: UseConversationPaneSessionOptions) {
  const { pendingOperations, run, confirm } = useSessionOperations()
  const data = useConversationPaneData({
    sessionId: session.id,
    linkedMessageId: linkedMessage?.id ?? null,
    linkedMessageRequestId: linkedMessage?.requestId ?? 0,
    ...(linkedMessage === null || onLinkedMessageMissing === undefined
      ? {}
      : { onLinkedMessageMissing }),
    dropLinkedMessageJump: linkedMessage?.onLookupFailed,
    refreshKey,
    pendingOperations,
    confirm,
  })
  const {
    actions,
    clearErrors,
    conversation,
    conversationRef,
    currentSessionId,
    refresh,
    refreshActions,
    refreshForOperation,
    setError,
  } = data
  useStartupDeadlineRefresh({
    startup: actions?.startup,
    startupAt: actions?.startupAt,
    refreshActions,
  })
  const cache = useSessionConversationCache()
  // A cancelled message leaves the server's list, which would bring back the
  // stand-in of a send that is not confirmed yet.
  const applyOperation = useCallback(
    (current: ConversationResponse, operation: SessionOperation) =>
      operation.type === 'message' &&
      operation.queuedPromptId !== undefined &&
      cache?.isPromptCancelled(operation.queuedPromptId) === true
        ? current
        : applyConversationOperation(current, operation),
    [cache],
  )
  const [optimisticConversation, dispatchConversationOperation] = useOptimistic(
    conversation,
    applyOperation,
  )
  const pendingConversationOperations = useMemo(
    () =>
      pendingOperations.filter(({ operation }) => {
        if (operation.sessionId === session.id) return true
        if (
          operation.type !== 'proposal_answer' &&
          operation.type !== 'todo_resolve'
        ) {
          return false
        }
        return (
          conversation.pendingDescendantCards?.some(
            (card) =>
              card.sessionId === operation.sessionId &&
              card.item.type ===
                (operation.type === 'proposal_answer' ? 'proposal' : 'todo') &&
              card.item.seq === operation.seq,
          ) === true
        )
      }),
    [conversation.pendingDescendantCards, pendingOperations, session.id],
  )
  const nextMessageCountBefore = useRef<number | null>(null)
  useEffect(() => {
    nextMessageCountBefore.current = pendingConversationOperations.reduce(
      (nextCount, pending) =>
        pending.operation.type === 'message' &&
        pending.operation.messageCountBefore !== undefined
          ? Math.max(nextCount, pending.operation.messageCountBefore + 1)
          : nextCount,
      conversation.total,
    )
  }, [conversation.total, pendingConversationOperations])
  const displayedConversation = useMemo(
    () =>
      pendingConversationOperations.reduce(
        (current, { operation }) => applyOperation(current, operation),
        optimisticConversation,
      ),
    [applyOperation, optimisticConversation, pendingConversationOperations],
  )
  const { onOpenInTerminal, openInTerminalStatus } =
    useConversationPaneTerminalAction({
      sessionId: session.id,
      currentSessionId,
      run,
    })
  const setPaneError = useCallback(
    (nextError: string | null) => {
      if (nextError === null) {
        clearErrors()
      } else {
        setError(nextError)
      }
    },
    [clearErrors, setError],
  )
  const { retryResume, isRetrying: isRetryingResume } =
    useConversationPaneResumeRetry({
      sessionId: session.id,
      sessionTitle: session.title,
      refreshActions,
      setError: setPaneError,
      run,
    })
  const onCommandStarted = useCallback(
    () =>
      conversationRef.current.start + conversationRef.current.messages.length,
    [conversationRef],
  )
  const onCommandExecuted = useCallback(
    async (commands: readonly string[], startIndex: number | null) => {
      await refresh()
      const current = conversationRef.current
      const index = current.messages.findLastIndex(
        (message, localIndex) =>
          (startIndex === null || current.start + localIndex >= startIndex) &&
          commandResultMatchesCommands(message, commands),
      )
      return index < 0 ? null : current.start + index
    },
    [conversationRef, refresh],
  )
  const { error: operationError, onAction } = useConversationPaneOperation({
    sessionId: session.id,
    errorScope,
    conversationRef,
    nextMessageCountBefore,
    dispatchConversationOperation,
    onOptimisticSessionOperation,
    refreshForOperation,
    clearErrors,
    run,
  })
  const pendingPermissionActions = useConversationPanePendingPermissionActions(
    session.id,
    pendingOperations,
  )
  const displayOpenInTerminalStatus = pendingOperations.some(
    ({ operation }) =>
      operation.sessionId === session.id && operation.type === 'focus',
  )
    ? { state: 'sending' as const }
    : openInTerminalStatus
  const interruptPending = pendingOperations.some(
    ({ operation }) =>
      operation.sessionId === session.id && operation.type === 'interrupt',
  )

  return {
    ...data,
    pendingOperations,
    run,
    pendingConversationOperations,
    displayedConversation,
    onOpenInTerminal,
    openInTerminalStatus: displayOpenInTerminalStatus,
    setPaneError,
    retryResume,
    isRetryingResume,
    onCommandStarted,
    onCommandExecuted,
    operationError,
    onAction,
    pendingPermissionActions,
    interruptPending,
  }
}
