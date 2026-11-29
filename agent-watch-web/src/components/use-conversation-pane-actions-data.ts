import { type RefObject, useCallback, useRef, useState } from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import { isSessionActions } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { useSessionOperations } from '#session-operation-context'
import { isConversationOperationConfirmed } from '#session-operations'
import type { ConversationResponse, SessionActions } from '#types'

type UseConversationPaneActionsDataOptions = {
  sessionId: string
  currentSessionId: RefObject<string>
  conversationRef: RefObject<ConversationResponse>
  latestConversationRef: RefObject<ConversationResponse | null>
  pendingOperations: ReturnType<
    typeof useSessionOperations
  >['pendingOperations']
  messageError: RefObject<string | null>
  confirm: ReturnType<typeof useSessionOperations>['confirm']
  setError: (message: string | null) => void
}

export function useConversationPaneActionsData({
  sessionId,
  currentSessionId,
  conversationRef,
  latestConversationRef,
  pendingOperations,
  messageError,
  confirm,
  setError,
}: UseConversationPaneActionsDataOptions) {
  const [actions, setActions] = useState<SessionActions | null>(null)
  const actionsRef = useRef<SessionActions | null>(null)
  const [actionsReady, setActionsReady] = useState(false)
  const [actionsSettled, setActionsSettled] = useState(false)
  const actionsRequestGeneration = useRef(0)
  const actionsError = useRef<string | null>(null)
  const pendingOperationsRef = useRef(pendingOperations)
  pendingOperationsRef.current = pendingOperations

  const confirmPendingOperations = useCallback(
    (
      confirmedConversation: ConversationResponse,
      confirmedActions: SessionActions | null,
    ) => {
      for (const pending of pendingOperationsRef.current) {
        const isConfirmed = [
          confirmedConversation,
          latestConversationRef.current,
        ].some(
          (candidate) =>
            candidate !== null &&
            isConversationOperationConfirmed(
              candidate,
              pending.operation,
              confirmedActions,
            ),
        )
        if (
          pending.status === 'sent' &&
          pending.operation.sessionId === sessionId &&
          isConfirmed
        ) {
          confirm(pending.operation)
        }
      }
    },
    [confirm, latestConversationRef, sessionId],
  )

  const refreshActions = useCallback(async () => {
    const generation = actionsRequestGeneration.current + 1
    actionsRequestGeneration.current = generation
    const result = await requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/actions`,
      isSessionActions,
    )
    if (
      actionsRequestGeneration.current !== generation ||
      currentSessionId.current !== sessionId
    ) {
      return false
    }
    if (result.isOk()) {
      actionsRef.current = result.value
      setActions((previous) => reuseEqualValue(previous, result.value))
      setActionsReady(true)
      actionsError.current = null
      confirmPendingOperations(conversationRef.current, result.value)
    } else {
      actionsError.current = result.error.message
    }
    setActionsSettled(true)
    setError(messageError.current ?? actionsError.current)
    return result.isOk()
  }, [
    confirmPendingOperations,
    conversationRef,
    currentSessionId,
    messageError,
    sessionId,
    setError,
  ])

  return {
    actions,
    actionsError,
    actionsReady,
    actionsRef,
    actionsSettled,
    actionsRequestGeneration,
    confirmPendingOperations,
    refreshActions,
  }
}
