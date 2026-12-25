import type { Result } from 'neverthrow'
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import { isLinkTarget, messageHasId } from '#card-references'
import { shiftMessageImageSources } from '#components/conversation-pane-data-helpers'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import {
  cutWindow,
  placeLatestSide,
  sharedHeadPosition,
  transcriptEnd,
} from '#components/linked-message-window-position'
import { useLinkedMessageWindowPagination } from '#components/use-linked-message-window-pagination'
import type { ConversationResponse } from '#types'

type UseLinkedMessageWindowOptions = {
  sessionId: string
  // Set until the latest side has placed the window.
  holdNewer: boolean
  // The latest side as it is now.
  conversationRef: RefObject<ConversationResponse>
  setLoading: (loading: boolean) => void
  setError: (message: string | null) => void
  clearErrors: () => void
  onMessageMissing: ((messageId: string, requestId: number) => void) | undefined
  pageLimit: number
}

type RefreshLinkedMessageWindowOptions = {
  sessionPath: string
  requestedLinkedMessageId: string | null
  requestedLinkedMessageRequestId: number
  loadedConversation: ConversationResponse | null
  pendingPromptIdsQuery: string
  isCurrent: () => boolean
  // Set for a keyboard jump: the window being read stays open if the lookup
  // fails, though not if the message turns out to be missing.
  keepWindowOnFailure: boolean
}

export type LinkedMessageWindowRefresh =
  | { kind: 'unchanged' }
  | {
      kind: 'lookup'
      messageResult: Result<ConversationResponse, Error>
      aroundFailure: { didFail: boolean; messageNotFound: boolean }
      aroundMessageId: string
    }

export function useLinkedMessageWindow({
  sessionId,
  holdNewer,
  conversationRef,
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
  // The latest side as it was last placed against the window.
  const latestSideRef = useRef<ConversationResponse | null>(null)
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

  // Drops the pages of the gap, both read and being read.
  const resetGap = useCallback(() => {
    newerRequestGeneration.current += 1
    loadingNewerRef.current = false
    setLoadingNewer(false)
    setLoadingNewerCount(0)
    setGapMessages([])
    newerMessageImageSourcesRef.current = undefined
  }, [setGapMessages])

  const resetPages = useCallback(() => {
    resetGap()
    olderRequestGeneration.current += 1
    loadingWindowOlderRef.current = false
    setLoadingWindowOlder(false)
    setWindow(null)
    newerStartRef.current = 0
    setNewerStart(0)
    newerCursorStartRef.current = 0
    latestCursorStartRef.current = 0
    latestStartRef.current = 0
    setLatestStart(0)
    latestSideRef.current = null
    linkedWindowDisplayOffsetRef.current = 0
  }, [resetGap, setWindow])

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

  const moveLatestStart = useCallback((position: number) => {
    latestCursorStartRef.current = position
    latestStartRef.current = position + linkedWindowDisplayOffsetRef.current
    setLatestStart(latestStartRef.current)
  }, [])

  const alignLatestStart = useCallback(
    (latestConversation: ConversationResponse) => {
      if (!linkedWindowRef.current) return
      const current = windowConversationRef.current
      if (current === null || latestConversation.messages.length === 0) return
      const previous = latestSideRef.current
      latestSideRef.current = latestConversation
      // Matching the ends again would move the position by every message that
      // has arrived since, so it is kept while the latest side starts the same.
      const startsAsBefore =
        previous !== null &&
        previous.epoch === latestConversation.epoch &&
        previous.start === latestConversation.start
      const keptHead = startsAsBefore
        ? (sharedHeadPosition(current, latestConversation) ??
          latestStartRef.current)
        : undefined
      const { windowEnd, head } =
        keptHead === undefined
          ? placeLatestSide(current, latestConversation)
          : { windowEnd: keptHead, head: keptHead }
      const window = cutWindow(current, windowEnd)
      if (window.messages.length === 0) {
        // Kept empty, it would still read the pages that the latest side holds.
        exitLinkedWindow()
        return
      }
      if (window !== current) {
        setWindow(window)
        // The pages of the gap continue from where the window ended.
        resetGap()
      }
      // Older pages of a new epoch move the positions of the window, while the
      // pages of the gap are still asked for in those of the linked page.
      const offset = linkedWindowDisplayOffsetRef.current
      const cursorStart = window.start + window.messages.length - offset
      newerCursorStartRef.current = cursorStart
      newerStartRef.current = cursorStart + offset
      setNewerStart(newerStartRef.current)
      moveLatestStart(Math.max(cursorStart, head - offset))
    },
    [exitLinkedWindow, moveLatestStart, resetGap, setWindow],
  )

  const shiftLatestStart = useCallback(
    (count: number) => {
      if (!linkedWindowRef.current || count <= 0) return
      moveLatestStart(latestCursorStartRef.current + count)
    },
    [moveLatestStart],
  )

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
        keepWindowOnFailure,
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
        const placement =
          loadedConversation === null
            ? null
            : placeLatestSide(response, loadedConversation)
        const latestSideStart =
          placement?.head ??
          Math.max(response.start, transcriptEnd(response) - pageLimit)
        const window =
          placement === null
            ? response
            : cutWindow(response, placement.windowEnd)
        // An open window stays on screen until here, and takes its pages along.
        if (linkedWindowRef.current) exitLinkedWindow()
        linkedWindowRef.current = true
        linkedWindowMessageIdRef.current = aroundMessageId
        linkedWindowEpochRef.current = response.epoch
        linkedWindowOlderEpochRef.current = response.epoch
        linkedWindowOlderCursorRef.current = response.olderCursor
        latestSideRef.current = loadedConversation
        setWindow(window)
        const cursorStart = window.start + window.messages.length
        newerCursorStartRef.current = cursorStart
        newerStartRef.current =
          cursorStart + linkedWindowDisplayOffsetRef.current
        setNewerStart(newerStartRef.current)
        moveLatestStart(Math.max(cursorStart, latestSideStart))
      } else if (!messageNotFound) {
        if (!keepWindowOnFailure) exitLinkedWindow()
        failedLinkedMessageIdRef.current = aroundMessageId
      } else {
        exitLinkedWindow()
        notifyMessageMissing()
      }

      return linkedMessageWindowRefresh
    },
    [
      exitLinkedWindow,
      moveLatestStart,
      pageLimit,
      sessionId,
      setLoading,
      setWindow,
    ],
  )

  const { loadNewer, loadWindowOlder } = useLinkedMessageWindowPagination({
    sessionId,
    pageLimit,
    holdNewer,
    windowConversationRef,
    newerMessagesRef,
    newerMessageImageSourcesRef,
    newerStartRef,
    newerCursorStartRef,
    latestCursorStartRef,
    conversationRef,
    moveLatestStart,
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
