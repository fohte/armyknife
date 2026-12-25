import { useCallback } from 'react'

import {
  mergeMessageImageSources,
  shiftMessageImageSources,
} from '#components/conversation-pane-data-helpers'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import {
  cutWindow,
  placeLatestSide,
  sharedHeadPosition,
} from '#components/linked-message-window-position'
import type { ConversationResponse } from '#types'

type MutableRef<T> = { current: T }
type MessageImageSources = NonNullable<
  ConversationResponse['messageImageSources']
>

type UseLinkedMessageWindowPaginationOptions = {
  sessionId: string
  pageLimit: number
  conversationSessionId: MutableRef<string | null>
  windowConversationRef: MutableRef<ConversationResponse | null>
  newerMessagesRef: MutableRef<ConversationResponse['messages']>
  newerMessageImageSourcesRef: MutableRef<MessageImageSources | undefined>
  newerStartRef: MutableRef<number>
  newerCursorStartRef: MutableRef<number>
  latestCursorStartRef: MutableRef<number>
  conversationRef: { readonly current: ConversationResponse }
  moveLatestStart: (position: number) => void
  linkedWindowDisplayOffsetRef: MutableRef<number>
  linkedWindowRef: MutableRef<boolean>
  linkedWindowEpochRef: MutableRef<string | undefined>
  linkedWindowOlderEpochRef: MutableRef<string | undefined>
  linkedWindowOlderCursorRef: MutableRef<string | undefined>
  newerRequestGeneration: MutableRef<number>
  olderRequestGeneration: MutableRef<number>
  loadingNewerRef: MutableRef<boolean>
  loadingWindowOlderRef: MutableRef<boolean>
  setLoadingNewer: (loading: boolean) => void
  setLoadingNewerCount: (count: number) => void
  setLoadingWindowOlder: (loading: boolean) => void
  setNewerStart: (start: number) => void
  setWindow: (next: ConversationResponse | null) => void
  setGapMessages: (next: ConversationResponse['messages']) => void
  clearErrors: () => void
  setError: (message: string | null) => void
  exitLinkedWindow: () => void
  shiftDisplayOffset: (count: number) => void
}

export const MAX_LINKED_MESSAGE_PAGE_SIZE = 300

function keepMessageImageSourcesFrom(
  sources: MessageImageSources | undefined,
  start: number,
): MessageImageSources | undefined {
  if (sources === undefined) return undefined
  return Object.fromEntries(
    Object.entries(sources).filter(([index]) => Number(index) >= start),
  )
}

export function useLinkedMessageWindowPagination({
  sessionId,
  pageLimit,
  conversationSessionId,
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
}: UseLinkedMessageWindowPaginationOptions) {
  // Where `loadNewer` reads from.
  const newerPosition = useCallback(
    () => ({
      from: newerCursorStartRef.current + newerMessagesRef.current.length,
      epoch: linkedWindowEpochRef.current,
    }),
    [newerCursorStartRef, newerMessagesRef, linkedWindowEpochRef],
  )

  const loadNewer = useCallback(() => {
    if (!linkedWindowRef.current || loadingNewerRef.current) return
    const { from, epoch: requestedEpoch } = newerPosition()
    if (from >= latestCursorStartRef.current) return
    loadingNewerRef.current = true
    setLoadingNewer(true)
    setLoadingNewerCount(
      Math.min(pageLimit, latestCursorStartRef.current - from),
    )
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
        const latestSide = conversationRef.current
        const assumedHead = latestCursorStartRef.current
        const sharedHead = sharedHeadPosition(response, latestSide)
        const windowPage = windowConversationRef.current
        if (
          windowPage !== null &&
          sharedHead !== undefined &&
          sharedHead < newerCursorStartRef.current
        ) {
          // Older pages of a new epoch move the positions of the window only.
          const offset = linkedWindowDisplayOffsetRef.current
          const cut = cutWindow(windowPage, sharedHead + offset)
          setWindow(cut)
          newerCursorStartRef.current = cut.start + cut.messages.length - offset
        }
        // A shared message tells where the latest side starts, which may also
        // drop messages already read into the gap. Without one, the position
        // only moves further, so that no message is skipped.
        const placement =
          // Without a latest page there is nothing to place.
          latestSide.messages.length === 0
            ? null
            : placeLatestSide(response, latestSide, assumedHead)
        const latestHead =
          placement === null
            ? assumedHead
            : Math.max(
                newerCursorStartRef.current,
                sharedHead ?? Math.max(assumedHead, placement.head),
              )
        if (latestHead !== assumedHead) moveLatestStart(latestHead)
        const readMessages =
          placement === null
            ? response.messages
            : cutWindow(response, placement.windowEnd).messages
        const allNewerMessages = [
          ...newerMessagesRef.current,
          ...readMessages,
        ].slice(0, Math.max(0, latestHead - newerCursorStartRef.current))
        const allNewerImageSources = mergeMessageImageSources(
          newerMessageImageSourcesRef.current,
          response.messageImageSources,
        )
        const promoteCount = Math.max(
          0,
          allNewerMessages.length - MAX_LINKED_MESSAGE_PAGE_SIZE,
        )
        const promotedMessages = allNewerMessages.slice(0, promoteCount)
        const retainedMessages = allNewerMessages.slice(promoteCount)
        if (promoteCount > 0) {
          const current = windowConversationRef.current
          if (current === null) {
            loadingNewerRef.current = false
            setLoadingNewer(false)
            setLoadingNewerCount(0)
            return
          }
          const messageImageSources = mergeMessageImageSources(
            current.messageImageSources,
            allNewerImageSources,
          )
          const unboundedWindowMessages = [
            ...current.messages,
            ...promotedMessages,
          ]
          const droppedCount = Math.max(
            0,
            unboundedWindowMessages.length - MAX_LINKED_MESSAGE_PAGE_SIZE,
          )
          const nextStart = current.start + droppedCount
          const nextMessageImageSources = keepMessageImageSourcesFrom(
            messageImageSources,
            nextStart,
          )
          const nextWindow: ConversationResponse = {
            ...current,
            start: nextStart,
            messages: unboundedWindowMessages.slice(droppedCount),
            ...(nextMessageImageSources === undefined
              ? {}
              : { messageImageSources: nextMessageImageSources }),
          }
          if (nextMessageImageSources === undefined) {
            delete nextWindow.messageImageSources
          }
          if (
            droppedCount > 0 ||
            nextWindow.messages.length >= MAX_LINKED_MESSAGE_PAGE_SIZE
          ) {
            if (loadingWindowOlderRef.current) {
              olderRequestGeneration.current += 1
              loadingWindowOlderRef.current = false
              setLoadingWindowOlder(false)
            }
            delete nextWindow.olderCursor
            linkedWindowOlderCursorRef.current = undefined
          }
          setWindow(nextWindow)
          newerCursorStartRef.current += promoteCount
        }
        newerMessageImageSourcesRef.current = keepMessageImageSourcesFrom(
          allNewerImageSources,
          newerCursorStartRef.current,
        )
        setGapMessages(retainedMessages)
        newerStartRef.current =
          newerCursorStartRef.current + linkedWindowDisplayOffsetRef.current
        setNewerStart(newerStartRef.current)
        clearErrors()
        loadingNewerRef.current = false
        setLoadingNewer(false)
        setLoadingNewerCount(0)
      },
      (requestError) => {
        if (newerRequestGeneration.current !== generation) return
        setError(requestError.message)
        loadingNewerRef.current = false
        setLoadingNewer(false)
        setLoadingNewerCount(0)
      },
    )
  }, [
    clearErrors,
    conversationSessionId,
    exitLinkedWindow,
    latestCursorStartRef,
    conversationRef,
    linkedWindowDisplayOffsetRef,
    linkedWindowOlderCursorRef,
    linkedWindowRef,
    loadingNewerRef,
    moveLatestStart,
    newerCursorStartRef,
    newerMessageImageSourcesRef,
    newerMessagesRef,
    newerPosition,
    newerRequestGeneration,
    newerStartRef,
    pageLimit,
    sessionId,
    setError,
    setGapMessages,
    setLoadingNewer,
    setLoadingNewerCount,
    setNewerStart,
    setWindow,
    windowConversationRef,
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
    if (current.messages.length >= MAX_LINKED_MESSAGE_PAGE_SIZE) {
      const next = { ...current }
      delete next.olderCursor
      linkedWindowOlderCursorRef.current = undefined
      setWindow(next)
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
        const latest = windowConversationRef.current
        if (latest === null || linkedWindowOlderCursorRef.current !== cursor) {
          loadingWindowOlderRef.current = false
          setLoadingWindowOlder(false)
          return
        }
        if (response.messages.length === 0) {
          linkedWindowOlderCursorRef.current = response.olderCursor
          const next = { ...latest }
          if (response.olderCursor === undefined) delete next.olderCursor
          setWindow(next)
          clearErrors()
          loadingWindowOlderRef.current = false
          setLoadingWindowOlder(false)
          return
        }
        const epochChanged = response.epoch !== latest.epoch
        const messageImageSources = mergeMessageImageSources(
          response.messageImageSources,
          shiftMessageImageSources(
            latest.messageImageSources,
            response.messages.length,
          ),
        )
        const nextMessages = [...response.messages, ...latest.messages]
        const droppedCount = Math.max(
          0,
          nextMessages.length - MAX_LINKED_MESSAGE_PAGE_SIZE,
        )
        const nextStart = (epochChanged ? 0 : response.start) + droppedCount
        const nextMessageImageSources = keepMessageImageSourcesFrom(
          messageImageSources,
          nextStart,
        )
        const nextWindow: ConversationResponse = {
          ...response,
          ...(nextMessageImageSources === undefined
            ? {}
            : { messageImageSources: nextMessageImageSources }),
          start: nextStart,
          messages: nextMessages.slice(droppedCount),
        }
        if (nextMessageImageSources === undefined) {
          delete nextWindow.messageImageSources
        }
        if (
          droppedCount > 0 ||
          nextWindow.messages.length >= MAX_LINKED_MESSAGE_PAGE_SIZE
        ) {
          delete nextWindow.olderCursor
        }
        setWindow(nextWindow)
        linkedWindowOlderEpochRef.current = response.epoch
        linkedWindowOlderCursorRef.current = nextWindow.olderCursor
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
    linkedWindowOlderCursorRef,
    linkedWindowOlderEpochRef,
    linkedWindowRef,
    loadingWindowOlderRef,
    olderRequestGeneration,
    pageLimit,
    sessionId,
    setError,
    setLoadingWindowOlder,
    setWindow,
    shiftDisplayOffset,
    windowConversationRef,
  ])

  return { loadNewer, loadWindowOlder, newerPosition }
}
