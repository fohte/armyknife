import { errAsync } from 'neverthrow'
import { useCallback, useEffect, useRef, useState } from 'react'

import { shareUnchangedMessages } from '#components/conversation-message-sharing'
import {
  EMPTY_CONVERSATION,
  mergeMessageImageSources,
} from '#components/conversation-pane-data-helpers'
import { ConversationPaneRefreshWaiters } from '#components/conversation-pane-refresh-waiters'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import { useConversationPaneActionsData } from '#components/use-conversation-pane-actions-data'
import { useConversationPaneHistory } from '#components/use-conversation-pane-history'
import { useLinkedMessageWindow } from '#components/use-linked-message-window'
import type { useSessionOperations } from '#session-operation-context'
import {
  isConversationOperationConfirmed,
  type SessionOperation,
} from '#session-operations'
import type { ConversationResponse } from '#types'

const INITIAL_MESSAGE_LIMIT = 100
const MAX_LOADED_MESSAGES = 300
const RETAINED_MESSAGE_COUNT = 200

type UseConversationPaneDataOptions = {
  sessionId: string
  linkedMessageId?: string | null
  onLinkedMessageMissing?: () => void
  refreshKey: number
  pendingOperations: ReturnType<
    typeof useSessionOperations
  >['pendingOperations']
  confirm: ReturnType<typeof useSessionOperations>['confirm']
}

export function useConversationPaneData({
  sessionId,
  linkedMessageId = null,
  onLinkedMessageMissing,
  refreshKey,
  pendingOperations,
  confirm,
}: UseConversationPaneDataOptions) {
  const sessionConversationCache = useSessionConversationCache()
  const setCachedConversation = sessionConversationCache?.setCachedConversation
  const [initialCachedConversation] = useState(() =>
    sessionConversationCache?.getCachedConversation(sessionId),
  )
  const [conversation, setConversation] = useState<ConversationResponse>(
    initialCachedConversation?.conversation ?? EMPTY_CONVERSATION,
  )
  const conversationRef = useRef(conversation)
  const conversationSessionId = useRef<string | null>(
    initialCachedConversation === undefined ? null : sessionId,
  )
  const [messagesLoadedAt, setMessagesLoadedAt] = useState<number | null>(
    initialCachedConversation?.messagesLoadedAt ?? null,
  )
  const messagesLoadedAtRef = useRef(messagesLoadedAt)
  const [loading, setLoading] = useState(
    initialCachedConversation === undefined ||
      (linkedMessageId !== null &&
        !initialCachedConversation.conversation.messages.some(
          (message) => 'id' in message && message.id === linkedMessageId,
        )),
  )
  const [error, setError] = useState<string | null>(null)
  const [failedLinkedMessageId, setFailedLinkedMessageId] = useState<
    string | null
  >(null)
  const currentSessionId = useRef(sessionId)
  currentSessionId.current = sessionId
  const requestGeneration = useRef(0)
  const messagesRequestInFlight = useRef(false)
  const refreshQueued = useRef(false)
  const refreshWaiters = useRef(new ConversationPaneRefreshWaiters())
  const pendingPromptIdsForNextRefresh = useRef(new Set<string>())
  const refreshRef = useRef<(() => Promise<void>) | null>(null)
  const messagesError = useRef<string | null>(null)
  const pendingOperationsRef = useRef(pendingOperations)
  pendingOperationsRef.current = pendingOperations
  const {
    actions,
    actionsError,
    actionsReady,
    actionsRef,
    actionsSettled,
    actionsRequestGeneration,
    confirmPendingOperations,
    refreshActions,
  } = useConversationPaneActionsData({
    sessionId,
    currentSessionId,
    conversationRef,
    pendingOperations,
    messageError: messagesError,
    confirm,
    setError,
  })
  const clearErrors = useCallback(() => {
    messagesError.current = null
    actionsError.current = null
    setError(null)
  }, [actionsError])
  const linkedMessageWindow = useLinkedMessageWindow({
    sessionId,
    linkedMessageId,
    conversationRef,
    conversationSessionId,
    requestGeneration,
    refreshRef,
    setError,
    clearErrors,
    ...(onLinkedMessageMissing === undefined
      ? {}
      : { onMessageMissing: onLinkedMessageMissing }),
    pageLimit: INITIAL_MESSAGE_LIMIT,
  })
  const {
    forceLatestRequestRef,
    latestMessages,
    latestStart,
    latestStartRef,
    linkedMessageIdRef,
    linkedWindowMessageIdRef,
    linkedWindowRef,
    loadNewer,
    loadingNewer,
    newerMessages,
    resetPages,
    newerStart,
    onMessageMissingRef,
    resolvedMissingMessageIdRef,
    returnToLatest,
    setLatestMessages,
    setLatestStart,
  } = linkedMessageWindow

  const updateConversation = useCallback(
    (next: ConversationResponse) => {
      conversationRef.current = next
      setConversation(next)
      if (
        setCachedConversation &&
        conversationSessionId.current === sessionId
      ) {
        const loadedAt = messagesLoadedAtRef.current
        if (loadedAt !== null) {
          setCachedConversation(sessionId, {
            conversation: next,
            messagesLoadedAt: loadedAt,
          })
        }
      }
    },
    [sessionId, setCachedConversation],
  )
  const markMessagesLoaded = useCallback(() => {
    const loadedAt = Date.now()
    messagesLoadedAtRef.current = loadedAt
    setMessagesLoadedAt(loadedAt)
  }, [])
  const pruneOldMessages = useCallback(() => {
    const current = conversationRef.current
    if (current.messages.length <= MAX_LOADED_MESSAGES) return
    const dropCount = current.messages.length - RETAINED_MESSAGE_COUNT
    updateConversation({
      ...current,
      start: current.start + dropCount,
      stableStart: undefined,
      stableEnd: undefined,
      stableDigest: undefined,
      messages: current.messages.slice(dropCount),
    })
  }, [updateConversation])
  const { loadOlder, loadingOlder } = useConversationPaneHistory({
    sessionId,
    pageLimit: INITIAL_MESSAGE_LIMIT,
    conversationRef,
    conversationSessionId,
    updateConversation,
    markMessagesLoaded,
    clearErrors,
    setError,
  })

  const refresh = useCallback(async () => {
    if (messagesRequestInFlight.current) {
      void refreshActions()
      refreshQueued.current = true
      return refreshWaiters.current.waitForNextRefresh(sessionId)
    }
    const refreshWaitersForRequest =
      refreshWaiters.current.claimForRefresh(sessionId)
    messagesRequestInFlight.current = true
    const generation = requestGeneration.current
    const sessionPath = `/api/sessions/${encodeURIComponent(sessionId)}`
    const loadedConversation =
      conversationSessionId.current === sessionId
        ? conversationRef.current
        : null
    const stableDigestQuery =
      loadedConversation !== null &&
      loadedConversation.stableStart === loadedConversation.start &&
      loadedConversation.stableEnd !== undefined &&
      loadedConversation.stableDigest !== undefined
        ? `&stableStart=${String(loadedConversation.stableStart)}&stableEnd=${String(loadedConversation.stableEnd)}&stableDigest=${loadedConversation.stableDigest}`
        : ''
    const epochQuery =
      loadedConversation?.epoch === undefined
        ? ''
        : `&epoch=${encodeURIComponent(loadedConversation.epoch)}${loadedConversation.olderCursor == null ? '' : `&olderCursor=${encodeURIComponent(loadedConversation.olderCursor)}`}`
    const pendingPromptIds = new Set(
      pendingOperationsRef.current.flatMap((pending) =>
        pending.status === 'sent' &&
        pending.operation.type === 'message' &&
        pending.operation.sessionId === sessionId &&
        pending.operation.queuedPromptId !== undefined
          ? [pending.operation.queuedPromptId]
          : [],
      ),
    )
    for (const messageId of pendingPromptIdsForNextRefresh.current) {
      pendingPromptIds.add(messageId)
    }
    pendingPromptIdsForNextRefresh.current.clear()
    const pendingPromptIdsQuery =
      pendingPromptIds.size === 0
        ? ''
        : `&pendingPromptIds=${encodeURIComponent([...pendingPromptIds].join(','))}`
    const requestedLinkedMessageId = linkedMessageIdRef.current
    if (
      requestedLinkedMessageId !== null &&
      linkedWindowRef.current &&
      requestedLinkedMessageId !== linkedWindowMessageIdRef.current
    ) {
      linkedWindowRef.current = false
      linkedWindowMessageIdRef.current = null
    }
    const forceLatestRequest = forceLatestRequestRef.current
    const shouldFetchAround =
      linkedWindowRef.current ||
      (requestedLinkedMessageId !== null &&
        (loadedConversation === null ||
          !loadedConversation.messages.some(
            (message) =>
              'id' in message && message.id === requestedLinkedMessageId,
          )))
    const aroundMessageId = linkedWindowRef.current
      ? linkedWindowMessageIdRef.current
      : requestedLinkedMessageId
    const messagesRequest = requestJson(
      shouldFetchAround
        ? `${sessionPath}/messages?around=${encodeURIComponent(aroundMessageId ?? '')}`
        : forceLatestRequest
          ? `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`
          : loadedConversation === null
            ? `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`
            : `${sessionPath}/messages?from=${String(loadedConversation.start)}${epochQuery}${stableDigestQuery}${pendingPromptIdsQuery}`,
      isConversationResponse,
    )
    const aroundFailure = { didFail: false, messageNotFound: false }
    const resolvedMessagesRequest = shouldFetchAround
      ? messagesRequest.orElse((requestError) => {
          aroundFailure.didFail = true
          if (requestError.message !== 'message_not_found') {
            return errAsync(requestError)
          }
          aroundFailure.messageNotFound = true
          return requestJson(
            `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`,
            isConversationResponse,
          )
        })
      : messagesRequest
    forceLatestRequestRef.current = false
    if (shouldFetchAround) setLoading(true)
    void refreshActions()
    try {
      const messagesResult = await resolvedMessagesRequest
      if (
        requestGeneration.current !== generation ||
        currentSessionId.current !== sessionId
      ) {
        return
      }
      if (shouldFetchAround) {
        setFailedLinkedMessageId(
          messagesResult.isErr() &&
            !aroundFailure.messageNotFound &&
            aroundMessageId !== null
            ? aroundMessageId
            : null,
        )
      }
      let openedAround = false
      if (
        shouldFetchAround &&
        messagesResult.isOk() &&
        !aroundFailure.didFail
      ) {
        openedAround = !linkedWindowRef.current
        linkedWindowRef.current = true
        linkedWindowMessageIdRef.current = aroundMessageId
      } else if (shouldFetchAround) {
        linkedWindowRef.current = false
        if (
          aroundFailure.messageNotFound &&
          aroundMessageId !== null &&
          resolvedMissingMessageIdRef.current !== aroundMessageId
        ) {
          resolvedMissingMessageIdRef.current = aroundMessageId
          onMessageMissingRef.current?.()
        }
      }
      let linkedTailError: string | null = null
      let refreshedConversation: ConversationResponse | null = null
      if (messagesResult.isOk()) {
        const alreadyLoaded = conversationSessionId.current === sessionId
        const previous = alreadyLoaded
          ? conversationRef.current
          : EMPTY_CONVERSATION
        const sameEpoch = previous.epoch === messagesResult.value.epoch
        const preserveLoadedPrefix =
          !forceLatestRequest &&
          alreadyLoaded &&
          sameEpoch &&
          previous.start < messagesResult.value.start
        const start = preserveLoadedPrefix
          ? previous.start
          : messagesResult.value.start
        const messages = preserveLoadedPrefix
          ? [
              ...previous.messages.slice(
                0,
                messagesResult.value.start - previous.start,
              ),
              ...messagesResult.value.messages,
            ]
          : messagesResult.value.messages
        const messageImageSources = preserveLoadedPrefix
          ? mergeMessageImageSources(
              previous.messageImageSources,
              messagesResult.value.messageImageSources,
            )
          : messagesResult.value.messageImageSources
        refreshedConversation = {
          ...messagesResult.value,
          ...(messageImageSources === undefined ? {} : { messageImageSources }),
          start,
          messages:
            alreadyLoaded && !sameEpoch
              ? messagesResult.value.messages
              : shareUnchangedMessages(
                  previous.messages,
                  messages,
                  previous.start,
                  start,
                ),
        }
        const resetLinkedWindow =
          openedAround || (linkedWindowRef.current && !sameEpoch)
        if (resetLinkedWindow) {
          const anchorEnd =
            refreshedConversation.start + refreshedConversation.messages.length
          resetPages(anchorEnd)
        }
        if (linkedWindowRef.current) {
          const current = refreshedConversation
          const tailStart = Math.max(
            current.start + current.messages.length,
            current.total - INITIAL_MESSAGE_LIMIT,
          )
          const epochQuery =
            current.epoch === undefined
              ? ''
              : `&epoch=${encodeURIComponent(current.epoch)}`
          const tailResult =
            tailStart < current.total
              ? await requestJson(
                  `${sessionPath}/messages?from=${String(tailStart)}&limit=${String(INITIAL_MESSAGE_LIMIT)}${epochQuery}`,
                  isConversationResponse,
                )
              : null
          if (
            requestGeneration.current !== generation ||
            currentSessionId.current !== sessionId
          ) {
            return
          }
          if (tailResult !== null && tailResult.isOk()) {
            latestStartRef.current = tailResult.value.start
            setLatestStart(tailResult.value.start)
            setLatestMessages(tailResult.value.messages)
          } else {
            linkedTailError = tailResult?.error.message ?? null
            if (resetLinkedWindow) {
              latestStartRef.current = tailStart
              setLatestStart(tailStart)
              setLatestMessages([])
            }
          }
        }
        conversationSessionId.current = sessionId
        markMessagesLoaded()
        updateConversation(refreshedConversation)
      }
      messagesError.current = messagesResult.isErr()
        ? messagesResult.error.message
        : linkedTailError
      setError(messagesError.current ?? actionsError.current)
      confirmPendingOperations(
        refreshedConversation ?? conversationRef.current,
        actionsRef.current,
      )
      setLoading(false)
    } finally {
      messagesRequestInFlight.current = false
      if (refreshQueued.current) {
        refreshQueued.current = false
        void refreshRef.current?.()
      }
      refreshWaiters.current.resolve(refreshWaitersForRequest)
    }
  }, [
    confirmPendingOperations,
    markMessagesLoaded,
    refreshActions,
    resetPages,
    sessionId,
    updateConversation,
  ])
  refreshRef.current = refresh

  const refreshForOperation = useCallback(
    async (operation: SessionOperation) => {
      if (
        operation.type === 'message' &&
        operation.sessionId === sessionId &&
        operation.queuedPromptId !== undefined
      ) {
        pendingPromptIdsForNextRefresh.current.add(operation.queuedPromptId)
      }
      await refresh()
      if (
        isConversationOperationConfirmed(
          conversationRef.current,
          operation,
          actionsRef.current,
        )
      ) {
        confirm(operation)
      }
    },
    [confirm, refresh],
  )

  useEffect(() => {
    void refresh()
  }, [refresh, refreshKey])

  useEffect(() => {
    return () => {
      requestGeneration.current += 1
      actionsRequestGeneration.current += 1
      if (currentSessionId.current === sessionId) {
        refreshQueued.current = false
      }
      refreshWaiters.current.cancelSession(sessionId)
      pendingPromptIdsForNextRefresh.current.clear()
    }
  }, [sessionId])

  useEffect(() => {
    if (conversationSessionId.current !== sessionId) {
      updateConversation(EMPTY_CONVERSATION)
      messagesLoadedAtRef.current = null
      setMessagesLoadedAt(null)
    }
  }, [sessionId, updateConversation])

  return {
    actions,
    actionsReady,
    actionsSettled,
    actionsRef,
    clearErrors,
    conversation,
    conversationRef,
    currentSessionId,
    error,
    loadOlder,
    loadNewer,
    newerMessages,
    newerStart,
    latestMessages,
    latestStart,
    loadingNewer,
    linkedMessageLookupFailed:
      linkedMessageId !== null && failedLinkedMessageId === linkedMessageId,
    linkedWindow: linkedWindowRef.current,
    returnToLatest,
    loading,
    loadingOlder,
    messagesLoadedAt,
    pruneOldMessages,
    refresh,
    refreshActions,
    refreshForOperation,
    setError,
  }
}
