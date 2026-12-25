import type { Result } from 'neverthrow'
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import { isLinkTarget, messageHasId } from '#card-references'
import { shiftMessageImageSources } from '#components/conversation-pane-data-helpers'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import { useLinkedMessageWindowPagination } from '#components/use-linked-message-window-pagination'
import type { ConversationResponse } from '#types'

type UseLinkedMessageWindowOptions = {
  sessionId: string
  conversationSessionId: RefObject<string | null>
  setLoading: (loading: boolean) => void
  setError: (message: string | null) => void
  clearErrors: () => void
  onMessageMissing?: (messageId: string, requestId: number) => void
  pageLimit: number
}

type RefreshLinkedMessageWindowOptions = {
  sessionPath: string
  requestedLinkedMessageId: string | null
  requestedLinkedMessageRequestId: number
  loadedConversation: ConversationResponse | null
  pendingPromptIdsQuery: string
  isCurrent: () => boolean
}

export type LinkedMessageWindowRefresh =
  | { kind: 'unchanged' }
  | {
      kind: 'lookup'
      messageResult: Result<ConversationResponse, Error>
      aroundFailure: { didFail: boolean; messageNotFound: boolean }
      aroundMessageId: string
    }

type ConversationMessage = ConversationResponse['messages'][number]

function transcriptMessageCount(
  messages: readonly ConversationMessage[],
): number {
  return messages.filter((message) => message.type !== 'queued_user').length
}

function transcriptEnd(response: ConversationResponse): number {
  const transcriptCount = transcriptMessageCount(response.messages)
  return (
    response.start +
    transcriptCount +
    (response.newerCount ?? response.total - response.start - transcriptCount)
  )
}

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
  const newerMessageImageSourcesRef = useRef<
    Record<string, Record<string, string | null>> | undefined
  >(undefined)
  const [newerStart, setNewerStart] = useState(0)
  const newerStartRef = useRef(newerStart)
  const newerCursorStartRef = useRef(newerStart)
  const [latestStart, setLatestStart] = useState(0)
  const latestStartRef = useRef(latestStart)
  const latestCursorStartRef = useRef(latestStart)
  const linkedWindowDisplayOffsetRef = useRef(0)
  const [loadingNewer, setLoadingNewer] = useState(false)
  const [loadingNewerCount, setLoadingNewerCount] = useState(0)
  const loadingNewerRef = useRef(false)
  const [loadingWindowOlder, setLoadingWindowOlder] = useState(false)
  const loadingWindowOlderRef = useRef(false)
  const onMessageMissingRef = useRef(onMessageMissing)
  onMessageMissingRef.current = onMessageMissing
  const resolvedMissingMessageRef = useRef<{
    id: string
    requestId: number
    sessionId: string
  } | null>(null)
  const failedLinkedMessageIdRef = useRef<string | null>(null)
  const lastRequestedLinkedMessageIdRef = useRef<string | null>(null)
  const lastRequestedLinkedMessageRequestIdRef = useRef<number | null>(null)
  const linkedWindowRef = useRef(false)
  const linkedWindowMessageIdRef = useRef<string | null>(null)
  const linkedWindowEpochRef = useRef<string | undefined>(undefined)
  const linkedWindowOlderEpochRef = useRef<string | undefined>(undefined)
  const linkedWindowOlderCursorRef = useRef<string | undefined>(undefined)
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
    setLoadingNewerCount(0)
    setLoadingWindowOlder(false)
    setWindow(null)
    setGapMessages([])
    newerMessageImageSourcesRef.current = undefined
    newerStartRef.current = 0
    setNewerStart(0)
    newerCursorStartRef.current = 0
    latestCursorStartRef.current = 0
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
          ? latestConversation.start
          : current.start + overlappingIndex
      const windowMessageEnd =
        overlappingIndex !== undefined
          ? current.start + overlappingIndex
          : Math.min(
              current.start + current.messages.length,
              Math.max(current.start, latestConversationStart),
            )
      const windowMessages = current.messages.slice(
        0,
        windowMessageEnd - current.start,
      )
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
        requestedLinkedMessageRequestId,
        loadedConversation,
        pendingPromptIdsQuery,
        isCurrent,
      } = options
      if (
        requestedLinkedMessageId !== lastRequestedLinkedMessageIdRef.current ||
        requestedLinkedMessageRequestId !==
          lastRequestedLinkedMessageRequestIdRef.current
      ) {
        lastRequestedLinkedMessageIdRef.current = requestedLinkedMessageId
        lastRequestedLinkedMessageRequestIdRef.current =
          requestedLinkedMessageRequestId
        failedLinkedMessageIdRef.current = null
      }
      if (
        linkedWindowRef.current &&
        (requestedLinkedMessageId === null ||
          (requestedLinkedMessageId === linkedWindowMessageIdRef.current &&
            // A full window drops its oldest messages while pages are read.
            windowConversationRef.current?.messages.some((message) =>
              messageHasId(message, requestedLinkedMessageId),
            ) === true))
      ) {
        return { kind: 'unchanged' }
      }
      if (requestedLinkedMessageId === null) return { kind: 'unchanged' }
      if (failedLinkedMessageIdRef.current === requestedLinkedMessageId) {
        if (linkedWindowRef.current) exitLinkedWindow()
        return { kind: 'unchanged' }
      }

      const shouldLookupLinkedMessage =
        loadedConversation === null ||
        !loadedConversation.messages.some((message) =>
          isLinkTarget(message, requestedLinkedMessageId),
        )
      if (!shouldLookupLinkedMessage) {
        if (linkedWindowRef.current) exitLinkedWindow()
        return { kind: 'unchanged' }
      }

      const aroundMessageId = requestedLinkedMessageId
      setLoading(true)
      const messageResult = await requestJson(
        `${sessionPath}/messages?around=${encodeURIComponent(aroundMessageId)}${pendingPromptIdsQuery}`,
        isConversationResponse,
      )
      const messageNotFound = messageResult.isErr()
        ? messageResult.error.message === 'message_not_found'
        : !messageResult.value.messages.some((message) =>
            messageHasId(message, aroundMessageId),
          )
      const linkedMessageWindowRefresh: LinkedMessageWindowRefresh = {
        kind: 'lookup',
        messageResult,
        aroundFailure: {
          didFail: messageResult.isErr(),
          messageNotFound,
        },
        aroundMessageId,
      }

      if (!isCurrent()) return linkedMessageWindowRefresh

      const notifyMessageMissing = () => {
        const resolvedMissingMessage = resolvedMissingMessageRef.current
        if (
          resolvedMissingMessage?.id === aroundMessageId &&
          resolvedMissingMessage.requestId ===
            requestedLinkedMessageRequestId &&
          resolvedMissingMessage.sessionId === sessionId
        ) {
          return
        }
        resolvedMissingMessageRef.current = {
          id: aroundMessageId,
          requestId: requestedLinkedMessageRequestId,
          sessionId,
        }
        onMessageMissingRef.current?.(
          aroundMessageId,
          requestedLinkedMessageRequestId,
        )
      }

      if (messageResult.isOk() && messageNotFound) {
        exitLinkedWindow()
        notifyMessageMissing()
        return linkedMessageWindowRefresh
      }

      if (messageResult.isOk()) {
        const response = messageResult.value
        const latestSideStartEstimate = Math.max(
          response.start,
          transcriptEnd(response) - pageLimit,
        )
        const overlappingIndex =
          loadedConversation === null
            ? undefined
            : firstSharedMessageIndex(
                response.messages,
                loadedConversation.messages,
              )
        const latestSideStart =
          overlappingIndex === undefined
            ? (loadedConversation?.start ?? latestSideStartEstimate)
            : response.start + overlappingIndex
        const windowMessages =
          loadedConversation !== null &&
          latestSideStart < response.start + response.messages.length
            ? response.messages.slice(
                0,
                Math.max(0, latestSideStart - response.start),
              )
            : response.messages
        // An open window stays on screen until here, and takes its pages along.
        if (linkedWindowRef.current) exitLinkedWindow()
        linkedWindowRef.current = true
        linkedWindowMessageIdRef.current = aroundMessageId
        linkedWindowEpochRef.current = response.epoch
        linkedWindowOlderEpochRef.current = response.epoch
        linkedWindowOlderCursorRef.current = response.olderCursor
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
        if (!messageNotFound) {
          failedLinkedMessageIdRef.current = aroundMessageId
        } else {
          notifyMessageMissing()
        }
      }

      return linkedMessageWindowRefresh
    },
    [exitLinkedWindow, pageLimit, sessionId, setLoading, setWindow],
  )

  const { loadNewer, loadWindowOlder, newerPosition } =
    useLinkedMessageWindowPagination({
      sessionId,
      pageLimit,
      conversationSessionId,
      windowConversationRef,
      newerMessagesRef,
      newerMessageImageSourcesRef,
      newerStartRef,
      newerCursorStartRef,
      latestCursorStartRef,
      linkedWindowDisplayOffsetRef,
      linkedWindowRef,
      linkedWindowEpochRef,
      linkedWindowOlderEpochRef,
      linkedWindowOlderCursorRef,
      newerRequestGeneration,
      olderRequestGeneration,
      loadingNewerRef,
      loadingWindowOlderRef,
      setLoadingNewer,
      setLoadingNewerCount,
      setLoadingWindowOlder,
      setNewerStart,
      setWindow,
      setGapMessages,
      clearErrors,
      setError,
      exitLinkedWindow,
      shiftDisplayOffset,
    })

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
    exitLinkedWindow,
    linkedWindow: windowConversation !== null,
    linkedWindowEpoch: windowConversation?.epoch,
    linkedWindowMessages: windowConversation?.messages ?? [],
    linkedWindowMessageImageSources: windowConversation?.messageImageSources,
    linkedWindowOlderCursor: windowConversation?.olderCursor,
    linkedWindowStart: windowConversation?.start ?? 0,
    loadNewer,
    loadWindowOlder,
    loadingNewer,
    loadingNewerCount,
    loadingWindowOlder,
    newerMessages,
    newerPosition,
    newerMessageImageSources: shiftMessageImageSources(
      newerMessageImageSourcesRef.current,
      linkedWindowDisplayOffsetRef.current,
    ),
    newerStart,
    latestStart,
    shiftLatestStart,
    refreshLinkedMessageWindow,
  }
}
