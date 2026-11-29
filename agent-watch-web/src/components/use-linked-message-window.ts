import type { Result } from 'neverthrow'
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import {
  mergeMessageImageSources,
  shiftMessageImageSources,
} from '#components/conversation-pane-data-helpers'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { ConversationResponse } from '#types'

type UseLinkedMessageWindowOptions = {
  sessionId: string
  conversationSessionId: RefObject<string | null>
  setLoading: (loading: boolean) => void
  setError: (message: string | null) => void
  clearErrors: () => void
  onMessageMissing?: () => void
  pageLimit: number
}

type RefreshLinkedMessageWindowOptions = {
  sessionPath: string
  requestedLinkedMessageId: string | null
  loadedConversation: ConversationResponse | null
  pendingPromptIdsQuery: string
  isCurrent: () => boolean
}

type LinkedMessageWindowRefresh =
  | { kind: 'unchanged' }
  | {
      kind: 'lookup'
      messageResult: Result<ConversationResponse, Error>
      aroundFailure: { didFail: boolean; messageNotFound: boolean }
      aroundMessageId: string
    }

type ConversationMessage = ConversationResponse['messages'][number]

function firstSharedMessageIndex(
  messages: readonly ConversationMessage[],
  otherMessages: readonly ConversationMessage[],
): number | undefined {
  const otherIds = new Set(
    otherMessages.flatMap((message) => ('id' in message ? [message.id] : [])),
  )
  const index = messages.findIndex(
    (message) => 'id' in message && otherIds.has(message.id),
  )
  return index === -1 ? undefined : index
}

export function useLinkedMessageWindow({
  sessionId,
  conversationSessionId,
  setLoading,
  setError,
  clearErrors,
  onMessageMissing,
  pageLimit,
}: UseLinkedMessageWindowOptions) {
  const [windowConversation, setWindowConversation] =
    useState<ConversationResponse | null>(null)
  const windowConversationRef = useRef(windowConversation)
  const [newerMessages, setNewerMessages] = useState<
    ConversationResponse['messages']
  >([])
  const newerMessagesRef = useRef(newerMessages)
  const [newerStart, setNewerStart] = useState(0)
  const newerStartRef = useRef(newerStart)
  const newerCursorStartRef = useRef(newerStart)
  const [latestStart, setLatestStart] = useState(0)
  const latestStartRef = useRef(latestStart)
  const latestCursorStartRef = useRef(latestStart)
  const linkedWindowDisplayOffsetRef = useRef(0)
  const [loadingNewer, setLoadingNewer] = useState(false)
  const loadingNewerRef = useRef(false)
  const [loadingWindowOlder, setLoadingWindowOlder] = useState(false)
  const loadingWindowOlderRef = useRef(false)
  const onMessageMissingRef = useRef(onMessageMissing)
  onMessageMissingRef.current = onMessageMissing
  const resolvedMissingMessageIdRef = useRef<string | null>(null)
  const linkedWindowRef = useRef(false)
  const linkedWindowMessageIdRef = useRef<string | null>(null)
  const linkedWindowEpochRef = useRef<string | undefined>(undefined)
  const linkedWindowOlderEpochRef = useRef<string | undefined>(undefined)
  const linkedWindowOlderCursorRef = useRef<string | undefined>(undefined)
  const latestBoundaryNeedsAlignmentRef = useRef(false)
  const newerRequestGeneration = useRef(0)
  const olderRequestGeneration = useRef(0)

  const setWindow = useCallback((next: ConversationResponse | null) => {
    windowConversationRef.current = next
    setWindowConversation(next)
  }, [])

  const setGapMessages = useCallback(
    (next: ConversationResponse['messages']) => {
      newerMessagesRef.current = next
      setNewerMessages(next)
    },
    [],
  )

  const resetPages = useCallback(() => {
    newerRequestGeneration.current += 1
    olderRequestGeneration.current += 1
    loadingNewerRef.current = false
    loadingWindowOlderRef.current = false
    setLoadingNewer(false)
    setLoadingWindowOlder(false)
    setWindow(null)
    setGapMessages([])
    newerStartRef.current = 0
    setNewerStart(0)
    newerCursorStartRef.current = 0
    latestCursorStartRef.current = 0
    latestBoundaryNeedsAlignmentRef.current = false
    latestStartRef.current = 0
    setLatestStart(0)
    linkedWindowDisplayOffsetRef.current = 0
  }, [setGapMessages, setWindow])

  const exitLinkedWindow = useCallback(() => {
    linkedWindowRef.current = false
    linkedWindowMessageIdRef.current = null
    linkedWindowEpochRef.current = undefined
    linkedWindowOlderEpochRef.current = undefined
    linkedWindowOlderCursorRef.current = undefined
    resetPages()
  }, [resetPages])

  const shiftDisplayOffset = useCallback((count: number) => {
    if (count <= 0) return
    linkedWindowDisplayOffsetRef.current += count
    newerStartRef.current += count
    setNewerStart(newerStartRef.current)
    latestStartRef.current += count
    setLatestStart(latestStartRef.current)
  }, [])

  const alignLatestStart = useCallback(
    (latestConversation: ConversationResponse) => {
      if (!linkedWindowRef.current) return
      const current = windowConversationRef.current
      if (current === null || latestConversation.messages.length === 0) return
      const overlappingIndex = firstSharedMessageIndex(
        current.messages,
        latestConversation.messages,
      )
      const latestConversationStart =
        overlappingIndex === undefined
          ? latestBoundaryNeedsAlignmentRef.current
            ? Math.max(0, current.total - latestConversation.messages.length)
            : latestCursorStartRef.current
          : current.start + overlappingIndex
      const windowMessages =
        overlappingIndex === undefined
          ? current.messages
          : current.messages.slice(0, overlappingIndex)
      if (windowMessages.length !== current.messages.length) {
        setWindow({
          ...current,
          messages: windowMessages,
        })
      }
      const cursorStart = current.start + windowMessages.length
      newerCursorStartRef.current = cursorStart
      newerStartRef.current = cursorStart + linkedWindowDisplayOffsetRef.current
      setNewerStart(newerStartRef.current)
      latestCursorStartRef.current = Math.max(
        cursorStart,
        latestConversationStart,
      )
      latestBoundaryNeedsAlignmentRef.current = false
      latestStartRef.current =
        latestCursorStartRef.current + linkedWindowDisplayOffsetRef.current
      setLatestStart(latestStartRef.current)
    },
    [setWindow],
  )

  const shiftLatestStart = useCallback((count: number) => {
    if (!linkedWindowRef.current || count <= 0) return
    latestCursorStartRef.current += count
    latestStartRef.current += count
    setLatestStart(latestStartRef.current)
  }, [])

  const refreshLinkedMessageWindow = useCallback(
    async (
      options: RefreshLinkedMessageWindowOptions,
    ): Promise<LinkedMessageWindowRefresh> => {
      const {
        sessionPath,
        requestedLinkedMessageId,
        loadedConversation,
        pendingPromptIdsQuery,
        isCurrent,
      } = options
      if (
        linkedWindowRef.current &&
        (requestedLinkedMessageId === null ||
          requestedLinkedMessageId === linkedWindowMessageIdRef.current)
      ) {
        return { kind: 'unchanged' }
      }
      if (linkedWindowRef.current) exitLinkedWindow()
      if (requestedLinkedMessageId === null) return { kind: 'unchanged' }

      const shouldLookupLinkedMessage =
        loadedConversation === null ||
        !loadedConversation.messages.some(
          (message) =>
            'id' in message && message.id === requestedLinkedMessageId,
        )
      if (!shouldLookupLinkedMessage) return { kind: 'unchanged' }

      const aroundMessageId = requestedLinkedMessageId
      setLoading(true)
      const messageResult = await requestJson(
        `${sessionPath}/messages?around=${encodeURIComponent(aroundMessageId)}${pendingPromptIdsQuery}`,
        isConversationResponse,
      )
      if (!isCurrent()) {
        return {
          kind: 'lookup',
          messageResult,
          aroundFailure: {
            didFail: messageResult.isErr(),
            messageNotFound:
              messageResult.isErr() &&
              messageResult.error.message === 'message_not_found',
          },
          aroundMessageId,
        }
      }

      const messageNotFound =
        messageResult.isErr() &&
        messageResult.error.message === 'message_not_found'
      if (messageResult.isOk()) {
        const response = messageResult.value
        const latestSideStartEstimate =
          response.total - (loadedConversation?.messages.length ?? pageLimit)
        const overlappingIndex =
          loadedConversation === null
            ? undefined
            : firstSharedMessageIndex(
                response.messages,
                loadedConversation.messages,
              )
        const latestSideStart =
          overlappingIndex === undefined
            ? latestSideStartEstimate
            : response.start + overlappingIndex
        const windowMessages =
          loadedConversation !== null &&
          latestSideStart < response.start + response.messages.length
            ? response.messages.slice(
                0,
                Math.max(0, latestSideStart - response.start),
              )
            : response.messages
        linkedWindowRef.current = true
        linkedWindowMessageIdRef.current = aroundMessageId
        linkedWindowEpochRef.current = response.epoch
        linkedWindowOlderEpochRef.current = response.epoch
        linkedWindowOlderCursorRef.current = response.olderCursor
        latestBoundaryNeedsAlignmentRef.current = loadedConversation === null
        setWindow({ ...response, messages: windowMessages })
        const cursorStart = response.start + windowMessages.length
        newerCursorStartRef.current = cursorStart
        newerStartRef.current =
          cursorStart + linkedWindowDisplayOffsetRef.current
        setNewerStart(newerStartRef.current)
        latestCursorStartRef.current = Math.max(cursorStart, latestSideStart)
        latestStartRef.current =
          latestCursorStartRef.current + linkedWindowDisplayOffsetRef.current
        setLatestStart(latestStartRef.current)
      } else {
        exitLinkedWindow()
        if (
          messageNotFound &&
          resolvedMissingMessageIdRef.current !== aroundMessageId
        ) {
          resolvedMissingMessageIdRef.current = aroundMessageId
          onMessageMissingRef.current?.()
        }
      }

      return {
        kind: 'lookup',
        messageResult,
        aroundFailure: {
          didFail: messageResult.isErr(),
          messageNotFound,
        },
        aroundMessageId,
      }
    },
    [exitLinkedWindow, pageLimit, setLoading, setWindow],
  )

  const loadNewer = useCallback(() => {
    if (!linkedWindowRef.current || loadingNewerRef.current) return
    const requestedEpoch = linkedWindowEpochRef.current
    const from = newerCursorStartRef.current + newerMessagesRef.current.length
    if (from >= latestCursorStartRef.current) return
    loadingNewerRef.current = true
    setLoadingNewer(true)
    const generation = newerRequestGeneration.current + 1
    newerRequestGeneration.current = generation
    const epochQuery =
      requestedEpoch === undefined
        ? ''
        : `&epoch=${encodeURIComponent(requestedEpoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?from=${String(from)}&limit=${String(pageLimit)}${epochQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (newerRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        if (!linkedWindowRef.current) return
        if (
          response.epochReset === true ||
          response.start !== from ||
          response.epoch !== requestedEpoch ||
          (response.messages.length === 0 &&
            from < latestCursorStartRef.current)
        ) {
          exitLinkedWindow()
          return
        }
        const uniqueCount = Math.max(0, latestCursorStartRef.current - from)
        const nextMessages = [
          ...newerMessagesRef.current,
          ...response.messages.slice(0, uniqueCount),
        ]
        setGapMessages(nextMessages)
        newerStartRef.current =
          newerCursorStartRef.current + linkedWindowDisplayOffsetRef.current
        setNewerStart(newerStartRef.current)
        clearErrors()
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
      (requestError) => {
        if (newerRequestGeneration.current !== generation) return
        setError(requestError.message)
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
    )
  }, [
    clearErrors,
    conversationSessionId,
    exitLinkedWindow,
    pageLimit,
    sessionId,
    setError,
    setGapMessages,
  ])

  const loadWindowOlder = useCallback(() => {
    const current = windowConversationRef.current
    const epoch = linkedWindowOlderEpochRef.current
    const cursor = linkedWindowOlderCursorRef.current
    if (
      current === null ||
      epoch === undefined ||
      cursor === undefined ||
      loadingWindowOlderRef.current
    ) {
      return
    }
    loadingWindowOlderRef.current = true
    setLoadingWindowOlder(true)
    const generation = olderRequestGeneration.current + 1
    olderRequestGeneration.current = generation
    const paginationQuery =
      current.start > 0
        ? `before=${String(current.start)}&limit=${String(pageLimit)}&epoch=${encodeURIComponent(epoch)}&olderCursor=${encodeURIComponent(cursor)}`
        : `olderCursor=${encodeURIComponent(cursor)}&limit=${String(pageLimit)}&epoch=${encodeURIComponent(epoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?${paginationQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (olderRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        if (!linkedWindowRef.current) return
        if (response.epochReset === true) {
          exitLinkedWindow()
          return
        }
        if (response.messages.length === 0) {
          linkedWindowOlderCursorRef.current = response.olderCursor
          const next = { ...current }
          if (response.olderCursor === undefined) delete next.olderCursor
          setWindow(next)
          clearErrors()
          loadingWindowOlderRef.current = false
          setLoadingWindowOlder(false)
          return
        }
        const epochChanged = response.epoch !== current.epoch
        const messageImageSources = mergeMessageImageSources(
          response.messageImageSources,
          shiftMessageImageSources(
            current.messageImageSources,
            response.messages.length,
          ),
        )
        const nextMessages = [...response.messages, ...current.messages]
        const nextWindow: ConversationResponse = {
          ...response,
          ...(messageImageSources === undefined ? {} : { messageImageSources }),
          start: epochChanged ? 0 : response.start,
          messages: nextMessages,
        }
        setWindow(nextWindow)
        linkedWindowOlderEpochRef.current = response.epoch
        linkedWindowOlderCursorRef.current = response.olderCursor
        if (epochChanged) shiftDisplayOffset(response.messages.length)
        clearErrors()
        loadingWindowOlderRef.current = false
        setLoadingWindowOlder(false)
      },
      (requestError) => {
        if (olderRequestGeneration.current !== generation) return
        setError(requestError.message)
        loadingWindowOlderRef.current = false
        setLoadingWindowOlder(false)
      },
    )
  }, [
    clearErrors,
    conversationSessionId,
    exitLinkedWindow,
    pageLimit,
    sessionId,
    setError,
    setWindow,
    shiftDisplayOffset,
  ])

  const returnToLatest = useCallback(() => {
    exitLinkedWindow()
  }, [exitLinkedWindow])

  const dropLinkedWindow = useCallback(() => {
    exitLinkedWindow()
  }, [exitLinkedWindow])

  useEffect(() => {
    exitLinkedWindow()
    return () => {
      newerRequestGeneration.current += 1
      olderRequestGeneration.current += 1
      loadingNewerRef.current = false
      loadingWindowOlderRef.current = false
    }
  }, [exitLinkedWindow, sessionId])

  return {
    alignLatestStart,
    dropLinkedWindow,
    linkedWindow: windowConversation !== null,
    linkedWindowEpoch: windowConversation?.epoch,
    linkedWindowMessages: windowConversation?.messages ?? [],
    linkedWindowMessageImageSources: windowConversation?.messageImageSources,
    linkedWindowOlderCursor: windowConversation?.olderCursor,
    linkedWindowStart: windowConversation?.start ?? 0,
    loadNewer,
    loadWindowOlder,
    loadingNewer,
    loadingWindowOlder,
    newerMessages,
    newerStart,
    returnToLatest,
    latestStart,
    shiftLatestStart,
    refreshLinkedMessageWindow,
  }
}
