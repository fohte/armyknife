import { useCallback, useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import {
  reuseEqualValue,
  shareUnchangedMessages,
} from '#components/conversation-message-sharing'
import {
  isConversationResponse,
  isSessionActions,
} from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import type { useSessionOperations } from '#session-operation-context'
import {
  isConversationOperationConfirmed,
  type SessionOperation,
} from '#session-operations'
import type { ConversationResponse, SessionActions } from '#types'

const EMPTY_CONVERSATION: ConversationResponse = {
  messages: [],
  backgroundTasks: [],
  skills: [],
  start: 0,
  total: 0,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
}
const INITIAL_MESSAGE_LIMIT = 100
const MAX_LOADED_MESSAGES = 300
const RETAINED_MESSAGE_COUNT = 200

function mergeMessageImageSources(
  ...maps: readonly (
    Record<string, Record<string, string | null>> | undefined
  )[]
): Record<string, Record<string, string | null>> | undefined {
  const merged: Record<string, Record<string, string | null>> = {}
  for (const map of maps) {
    if (map === undefined) continue
    for (const [index, sources] of Object.entries(map)) {
      merged[index] = sources
    }
  }
  return Object.keys(merged).length === 0 ? undefined : merged
}

function shiftMessageImageSources(
  sources: Record<string, Record<string, string | null>> | undefined,
  offset: number,
): Record<string, Record<string, string | null>> | undefined {
  if (sources === undefined || offset === 0) return sources
  return Object.fromEntries(
    Object.entries(sources).map(([index, source]) => [
      String(Number(index) + offset),
      source,
    ]),
  )
}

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
  const shiftActionTimelineIndices =
    useOptionalAsyncActionFeedback()?.shiftActionTimelineIndices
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
  const [actions, setActions] = useState<SessionActions | null>(null)
  const actionsRef = useRef<SessionActions | null>(null)
  const [actionsReady, setActionsReady] = useState(false)
  const [actionsSettled, setActionsSettled] = useState(false)
  const [loading, setLoading] = useState(
    initialCachedConversation === undefined ||
      (linkedMessageId !== null &&
        !initialCachedConversation.conversation.messages.some(
          (message) => 'id' in message && message.id === linkedMessageId,
        )),
  )
  const [loadingOlder, setLoadingOlder] = useState(false)
  const [newerMessages, setNewerMessages] = useState<
    ConversationResponse['messages']
  >([])
  const newerMessagesRef = useRef(newerMessages)
  const [newerStart, setNewerStart] = useState(0)
  const newerStartRef = useRef(newerStart)
  const [latestMessages, setLatestMessages] = useState<
    ConversationResponse['messages']
  >([])
  const [latestStart, setLatestStart] = useState(0)
  const latestStartRef = useRef(latestStart)
  const [loadingNewer, setLoadingNewer] = useState(false)
  const loadingNewerRef = useRef(false)
  const linkedMessageIdRef = useRef(linkedMessageId)
  linkedMessageIdRef.current = linkedMessageId
  const onLinkedMessageMissingRef = useRef(onLinkedMessageMissing)
  onLinkedMessageMissingRef.current = onLinkedMessageMissing
  const resolvedMissingMessageIdRef = useRef<string | null>(null)
  const linkedWindowRef = useRef(false)
  const linkedWindowMessageIdRef = useRef<string | null>(null)
  const forceLatestRequestRef = useRef(false)
  const newerRequestGeneration = useRef(0)
  const loadingOlderRef = useRef(false)
  const [error, setError] = useState<string | null>(null)
  const currentSessionId = useRef(sessionId)
  currentSessionId.current = sessionId
  const requestGeneration = useRef(0)
  const messagesRequestInFlight = useRef(false)
  const refreshQueued = useRef(false)
  const pendingPromptIdsForNextRefresh = useRef(new Set<string>())
  const refreshRef = useRef<(() => Promise<void>) | null>(null)
  const actionsRequestGeneration = useRef(0)
  const olderRequestGeneration = useRef(0)
  const messagesError = useRef<string | null>(null)
  const actionsError = useRef<string | null>(null)
  const pendingOperationsRef = useRef(pendingOperations)
  pendingOperationsRef.current = pendingOperations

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
  const clearErrors = useCallback(() => {
    messagesError.current = null
    actionsError.current = null
    setError(null)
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

  const confirmPendingOperations = useCallback(
    (
      confirmedConversation: ConversationResponse,
      confirmedActions: SessionActions | null,
    ) => {
      for (const pending of pendingOperationsRef.current) {
        if (
          pending.status === 'sent' &&
          pending.operation.sessionId === sessionId &&
          isConversationOperationConfirmed(
            confirmedConversation,
            pending.operation,
            confirmedActions,
          )
        ) {
          confirm(pending.operation)
        }
      }
    },
    [confirm, sessionId],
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
    setError(messagesError.current ?? actionsError.current)
    return result.isOk()
  }, [confirmPendingOperations, sessionId])

  const refresh = useCallback(async () => {
    if (messagesRequestInFlight.current) {
      void refreshActions()
      refreshQueued.current = true
      return
    }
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
        : forceLatestRequestRef.current
          ? `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`
          : loadedConversation === null
            ? `${sessionPath}/messages?limit=${String(INITIAL_MESSAGE_LIMIT)}${pendingPromptIdsQuery}`
            : `${sessionPath}/messages?from=${String(loadedConversation.start)}${epochQuery}${stableDigestQuery}${pendingPromptIdsQuery}`,
      isConversationResponse,
    )
    const aroundFailure = { didFail: false }
    const resolvedMessagesRequest = shouldFetchAround
      ? messagesRequest.orElse(() => {
          aroundFailure.didFail = true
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
          aroundMessageId !== null &&
          resolvedMissingMessageIdRef.current !== aroundMessageId
        ) {
          resolvedMissingMessageIdRef.current = aroundMessageId
          onLinkedMessageMissingRef.current?.()
        }
      }
      if (
        requestGeneration.current !== generation ||
        currentSessionId.current !== sessionId
      ) {
        return
      }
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
        if (openedAround) {
          const anchorEnd =
            refreshedConversation.start + refreshedConversation.messages.length
          const tailStart = Math.max(
            anchorEnd,
            refreshedConversation.total - INITIAL_MESSAGE_LIMIT,
          )
          newerStartRef.current = anchorEnd
          newerMessagesRef.current = []
          latestStartRef.current = 0
          setLatestStart(0)
          setLatestMessages([])
          setNewerStart(anchorEnd)
          setNewerMessages([])
          const epochQuery =
            refreshedConversation.epoch === undefined
              ? ''
              : `&epoch=${encodeURIComponent(refreshedConversation.epoch)}`
          const tailResult =
            tailStart < refreshedConversation.total
              ? await requestJson(
                  `${sessionPath}/messages?from=${String(tailStart)}${epochQuery}`,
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
            latestStartRef.current = tailStart
            setLatestStart(tailStart)
            setLatestMessages([])
          }
        } else if (linkedWindowRef.current) {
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
                  `${sessionPath}/messages?from=${String(tailStart)}${epochQuery}`,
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
          }
        }
        conversationSessionId.current = sessionId
        markMessagesLoaded()
        updateConversation(refreshedConversation)
      }
      messagesError.current = messagesResult.isErr()
        ? messagesResult.error.message
        : null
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
    }
  }, [
    confirmPendingOperations,
    markMessagesLoaded,
    refreshActions,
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

  const loadNewer = useCallback(() => {
    if (!linkedWindowRef.current || loadingNewerRef.current) return
    const current = conversationRef.current
    const from = newerStartRef.current + newerMessagesRef.current.length
    if (from >= latestStartRef.current) return
    loadingNewerRef.current = true
    setLoadingNewer(true)
    const generation = newerRequestGeneration.current + 1
    newerRequestGeneration.current = generation
    const epochQuery =
      current.epoch === undefined
        ? ''
        : `&epoch=${encodeURIComponent(current.epoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?from=${String(from)}&limit=${String(INITIAL_MESSAGE_LIMIT)}${epochQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (newerRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        const expectedStart =
          newerStartRef.current + newerMessagesRef.current.length
        if (response.start !== expectedStart) {
          loadingNewerRef.current = false
          setLoadingNewer(false)
          void refreshRef.current?.()
          return
        }
        const uniqueCount = Math.max(0, latestStartRef.current - expectedStart)
        const nextMessages = [
          ...newerMessagesRef.current,
          ...response.messages.slice(0, uniqueCount),
        ]
        newerMessagesRef.current = nextMessages
        setNewerMessages(nextMessages)
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
      () => {
        if (newerRequestGeneration.current !== generation) return
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
    )
  }, [sessionId])

  const returnToLatest = useCallback(() => {
    requestGeneration.current += 1
    linkedWindowRef.current = false
    linkedWindowMessageIdRef.current = null
    forceLatestRequestRef.current = true
    newerRequestGeneration.current += 1
    loadingNewerRef.current = false
    setLoadingNewer(false)
    newerMessagesRef.current = []
    setNewerMessages([])
    setLatestMessages([])
    void refreshRef.current?.()
  }, [])

  const loadOlder = useCallback(() => {
    const current = conversationRef.current
    const hasEpochCursor =
      current.epoch !== undefined && current.olderCursor != null
    if (
      conversationSessionId.current !== sessionId ||
      (current.start <= 0 && !hasEpochCursor) ||
      loadingOlderRef.current
    ) {
      return
    }
    loadingOlderRef.current = true
    const generation = olderRequestGeneration.current + 1
    olderRequestGeneration.current = generation
    const requestedEpoch = current.epoch
    setLoadingOlder(true)
    const paginationQuery =
      current.epoch === undefined
        ? `before=${String(current.start)}&limit=${String(INITIAL_MESSAGE_LIMIT)}`
        : current.start > 0
          ? `before=${String(current.start)}&limit=${String(INITIAL_MESSAGE_LIMIT)}&epoch=${encodeURIComponent(current.epoch)}${current.olderCursor == null ? '' : `&olderCursor=${encodeURIComponent(current.olderCursor)}`}`
          : `olderCursor=${encodeURIComponent(current.olderCursor ?? '')}&limit=${String(INITIAL_MESSAGE_LIMIT)}&epoch=${encodeURIComponent(current.epoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?${paginationQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (olderRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        const latest = conversationRef.current
        if (requestedEpoch !== undefined && latest.epoch !== requestedEpoch) {
          loadingOlderRef.current = false
          setLoadingOlder(false)
          return
        }
        const noMoreOlderPages =
          latest.epoch !== undefined &&
          response.epoch === latest.epoch &&
          response.messages.length === 0 &&
          response.olderCursor === undefined
        if (noMoreOlderPages) {
          const latestWithoutCursor = { ...latest }
          delete latestWithoutCursor.olderCursor
          updateConversation({
            ...latestWithoutCursor,
            stableStart: undefined,
            stableEnd: undefined,
            stableDigest: undefined,
          })
          clearErrors()
          loadingOlderRef.current = false
          setLoadingOlder(false)
          return
        }
        const epochReset = response.epochReset === true
        const messages = epochReset
          ? response.messages
          : [...response.messages, ...latest.messages]
        const epochChanged = response.epoch !== latest.epoch
        const start = epochChanged ? 0 : response.start
        const messageImageSources = epochReset
          ? response.messageImageSources
          : mergeMessageImageSources(
              response.messageImageSources,
              shiftMessageImageSources(
                latest.messageImageSources,
                start + response.messages.length - latest.start,
              ),
            )
        // Epoch changes can renumber retained messages, so rebase their action results.
        if (!epochReset) {
          shiftActionTimelineIndices?.({
            sessionId,
            from: latest.start,
            through: latest.start + latest.messages.length,
            offset: start + response.messages.length - latest.start,
          })
        }
        markMessagesLoaded()
        updateConversation({
          ...response,
          ...(messageImageSources === undefined ? {} : { messageImageSources }),
          start,
          total: response.total,
          stableStart: undefined,
          stableEnd: undefined,
          stableDigest: undefined,
          messages:
            epochReset || epochChanged
              ? messages
              : shareUnchangedMessages(
                  latest.messages,
                  messages,
                  latest.start,
                  start,
                ),
        })
        clearErrors()
        loadingOlderRef.current = false
        setLoadingOlder(false)
      },
      (requestError) => {
        if (olderRequestGeneration.current !== generation) return
        setError(requestError.message)
        loadingOlderRef.current = false
        setLoadingOlder(false)
      },
    )
  }, [
    clearErrors,
    markMessagesLoaded,
    sessionId,
    shiftActionTimelineIndices,
    updateConversation,
  ])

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
      pendingPromptIdsForNextRefresh.current.clear()
    }
  }, [sessionId])

  useEffect(() => {
    if (conversationSessionId.current !== sessionId) {
      newerRequestGeneration.current += 1
      linkedWindowRef.current = false
      linkedWindowMessageIdRef.current = null
      newerMessagesRef.current = []
      setNewerMessages([])
      setLatestMessages([])
      setNewerStart(0)
      setLatestStart(0)
      updateConversation(EMPTY_CONVERSATION)
      messagesLoadedAtRef.current = null
      setMessagesLoadedAt(null)
      setLoadingOlder(false)
      loadingOlderRef.current = false
    }
    return () => {
      olderRequestGeneration.current += 1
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
