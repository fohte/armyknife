import { useCallback, useEffect, useRef, useState } from 'react'

import { isLinkTarget, messageHasId } from '#card-references'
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
import { useLinkedMessageLookupFailure } from '#components/use-linked-message-lookup-failure'
import { useLinkedMessageWindow } from '#components/use-linked-message-window'
import { useTranscriptEventRefresh } from '#components/use-transcript-event-refresh'
import type { useSessionOperations } from '#session-operation-context'
import {
  isConversationOperationConfirmed,
  type SessionOperation,
} from '#session-operations'
import type { ConversationResponse } from '#types'

export const INITIAL_MESSAGE_LIMIT = 100
const MAX_LOADED_MESSAGES = 300
const RETAINED_MESSAGE_COUNT = 200
type UseConversationPaneDataOptions = {
  sessionId: string
  linkedMessageId?: string | null
  linkedMessageRequestId?: number
  onLinkedMessageMissing?: (messageId: string, requestId: number) => void
  // Set while the linked message is a keyboard jump rather than a link.
  dropLinkedMessageJump?: (() => void) | undefined
  refreshKey: number
  pendingOperations: ReturnType<
    typeof useSessionOperations
  >['pendingOperations']
  confirm: ReturnType<typeof useSessionOperations>['confirm']
}

export function useConversationPaneData({
  sessionId,
  linkedMessageId = null,
  linkedMessageRequestId = 0,
  onLinkedMessageMissing,
  dropLinkedMessageJump,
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
        !initialCachedConversation.conversation.messages.some((message) =>
          messageHasId(message, linkedMessageId),
        )),
  )
  // The link request that the messages have been fetched for.
  const [checkedLinkRequestId, setCheckedLinkRequestId] = useState<
    number | null
  >(null)
  const [error, setError] = useState<string | null>(null)
  const { failedMessageId: failedLinkedMessageId, settleLookup } =
    useLinkedMessageLookupFailure(sessionId, dropLinkedMessageJump)
  const isJump = dropLinkedMessageJump !== undefined
  const currentSessionId = useRef(sessionId)
  currentSessionId.current = sessionId
  const linkRequest = `${String(linkedMessageRequestId)} ${String(linkedMessageId)}`
  const linkRequestRef = useRef(linkRequest)
  linkRequestRef.current = linkRequest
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
  // A page of the linked window says nothing about a latest side that has never
  // loaded, so the error of that one stays.
  const clearWindowErrors = useCallback(() => {
    if (conversationSessionId.current === sessionId) clearErrors()
  }, [clearErrors, sessionId])
  const linkedMessageWindow = useLinkedMessageWindow({
    sessionId,
    holdNewer: loading || messagesLoadedAt === null,
    conversationRef,
    setLoading,
    setError,
    clearErrors: clearWindowErrors,
    onMessageMissing: onLinkedMessageMissing,
    pageLimit: INITIAL_MESSAGE_LIMIT,
  })
  const {
    alignLatestStart,
    exitLinkedWindow,
    linkedWindow,
    linkedWindowEpoch,
    linkedWindowMessages,
    linkedWindowMessageImageSources,
    linkedWindowOlderCursor,
    linkedWindowStart,
    loadWindowOlder,
    loadingWindowOlder,
    latestStart,
    shiftLatestStart,
    loadNewer,
    loadingNewer,
    loadingNewerCount,
    newerMessages,
    newerMessageImageSources,
    newerStart,
    refreshLinkedMessageWindow,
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
    shiftLatestStart(dropCount)
    updateConversation({
      ...current,
      start: current.start + dropCount,
      stableStart: undefined,
      stableEnd: undefined,
      stableDigest: undefined,
      messages: current.messages.slice(dropCount),
    })
  }, [shiftLatestStart, updateConversation])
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
    const normalMessagesUrl =
      loadedConversation === null
        ? `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`
        : `${sessionPath}/messages?from=${String(loadedConversation.start)}${epochQuery}${stableDigestQuery}${pendingPromptIdsQuery}`
    // The link or jump can be dropped or replaced while its message is fetched.
    const linkSuperseded = () =>
      linkedMessageId !== null && linkRequestRef.current !== linkRequest
    try {
      const linkedRefreshRequest = refreshLinkedMessageWindow({
        sessionPath,
        requestedLinkedMessageId: linkedMessageId,
        requestedLinkedMessageRequestId: linkedMessageRequestId,
        loadedConversation,
        pendingPromptIdsQuery,
        keepWindowOnFailure: isJump,
        isCurrent: () =>
          requestGeneration.current === generation &&
          currentSessionId.current === sessionId &&
          !linkSuperseded(),
      })
      const normalMessagesRequest = (async () =>
        await requestJson(normalMessagesUrl, isConversationResponse))()
      void refreshActions()
      const [linkedRefresh, messagesResult] = await Promise.all([
        linkedRefreshRequest,
        normalMessagesRequest,
      ])
      if (
        requestGeneration.current !== generation ||
        currentSessionId.current !== sessionId
      ) {
        return
      }
      const lookupError = settleLookup(
        linkedRefresh.kind === 'lookup' && !linkSuperseded()
          ? linkedRefresh
          : null,
        linkRequest,
      )
      let refreshedConversation: ConversationResponse | null = null
      if (messagesResult.isOk()) {
        const alreadyLoaded = conversationSessionId.current === sessionId
        const previous = alreadyLoaded
          ? conversationRef.current
          : EMPTY_CONVERSATION
        const sameEpoch = previous.epoch === messagesResult.value.epoch
        const preserveLoadedPrefix =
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
        conversationSessionId.current = sessionId
        markMessagesLoaded()
        updateConversation(refreshedConversation)
        setCheckedLinkRequestId(linkedMessageRequestId)
      }
      // A window opened while the latest side failed to load is placed by the
      // first latest side that arrives.
      if (
        (linkedRefresh.kind === 'lookup' &&
          linkedRefresh.messageResult.isOk()) ||
        (loadedConversation === null && refreshedConversation !== null)
      ) {
        const latestConversation =
          refreshedConversation ??
          (conversationSessionId.current === sessionId
            ? conversationRef.current
            : EMPTY_CONVERSATION)
        const linkedMessageIsLoaded =
          linkedRefresh.kind === 'lookup' &&
          latestConversation.messages.some((message) =>
            messageHasId(message, linkedRefresh.aroundMessageId),
          )
        if (linkedMessageIsLoaded) {
          exitLinkedWindow()
        } else if (
          refreshedConversation !== null ||
          conversationSessionId.current === sessionId
        ) {
          alignLatestStart(latestConversation)
        }
      }
      if (
        messagesResult.isOk() &&
        messagesResult.value.epochReset === true &&
        (linkedRefresh.kind === 'unchanged' ||
          linkedRefresh.messageResult.isErr())
      ) {
        exitLinkedWindow()
      }
      messagesError.current = messagesResult.isErr()
        ? messagesResult.error.message
        : lookupError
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
    alignLatestStart,
    confirmPendingOperations,
    exitLinkedWindow,
    markMessagesLoaded,
    refreshActions,
    refreshLinkedMessageWindow,
    linkedMessageId,
    linkedMessageRequestId,
    isJump,
    sessionId,
    settleLookup,
    updateConversation,
  ])
  refreshRef.current = refresh
  const refreshFromTranscriptEvent = useCallback(() => {
    void refreshRef.current?.()
  }, [])
  useTranscriptEventRefresh(sessionId, refreshFromTranscriptEvent)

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
      const isConfirmed = isConversationOperationConfirmed(
        conversationRef.current,
        operation,
        actionsRef.current,
        sessionId,
      )
      if (isConfirmed) {
        confirm(operation)
      }
    },
    [confirm, refresh, sessionId],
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

  const linkedMessageLookupFailed =
    linkedMessageId !== null && failedLinkedMessageId === linkedMessageId
  // A loaded pending card may have been resolved since, so it counts only once
  // fetched for this request.
  const linkedMessageIsLoaded =
    linkedMessageId !== null &&
    conversationSessionId.current === sessionId &&
    conversationRef.current.messages.some(
      (message) =>
        isLinkTarget(message, linkedMessageId) ||
        (checkedLinkRequestId === linkedMessageRequestId &&
          messageHasId(message, linkedMessageId)),
    )
  const linkedMessageLookupPending =
    linkedMessageId !== null &&
    !linkedMessageLookupFailed &&
    !linkedMessageIsLoaded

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
    loadWindowOlder,
    newerMessages,
    newerMessageImageSources,
    newerStart,
    latestStart,
    linkedWindow,
    linkedWindowEpoch,
    linkedWindowMessages,
    linkedWindowMessageImageSources,
    linkedWindowOlderCursor,
    linkedWindowStart,
    loadingNewer,
    loadingNewerCount,
    loadingWindowOlder,
    linkedMessageLookupFailed,
    linkedMessageLookupPending,
    exitLinkedWindow,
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
