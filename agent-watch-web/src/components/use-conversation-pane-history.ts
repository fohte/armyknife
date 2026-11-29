import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import { shareUnchangedMessages } from '#components/conversation-message-sharing'
import {
  mergeMessageImageSources,
  shiftMessageImageSources,
} from '#components/conversation-pane-data-helpers'
import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { ConversationResponse } from '#types'

type UseConversationPaneHistoryOptions = {
  sessionId: string
  pageLimit: number
  conversationRef: RefObject<ConversationResponse>
  conversationSessionId: RefObject<string | null>
  updateConversation: (next: ConversationResponse) => void
  markMessagesLoaded: () => void
  onOlderPagePrepended?: (count: number) => void
  clearErrors: () => void
  setError: (message: string | null) => void
}

export function useConversationPaneHistory({
  sessionId,
  pageLimit,
  conversationRef,
  conversationSessionId,
  updateConversation,
  markMessagesLoaded,
  onOlderPagePrepended,
  clearErrors,
  setError,
}: UseConversationPaneHistoryOptions) {
  const shiftActionTimelineIndices =
    useOptionalAsyncActionFeedback()?.shiftActionTimelineIndices
  const [loadingOlder, setLoadingOlder] = useState(false)
  const loadingOlderRef = useRef(false)
  const olderRequestGeneration = useRef(0)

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
        ? `before=${String(current.start)}&limit=${String(pageLimit)}`
        : current.start > 0
          ? `before=${String(current.start)}&limit=${String(pageLimit)}&epoch=${encodeURIComponent(current.epoch)}${current.olderCursor == null ? '' : `&olderCursor=${encodeURIComponent(current.olderCursor)}`}`
          : `olderCursor=${encodeURIComponent(current.olderCursor ?? '')}&limit=${String(pageLimit)}&epoch=${encodeURIComponent(current.epoch)}`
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
        if (!epochReset) {
          shiftActionTimelineIndices?.({
            sessionId,
            from: latest.start,
            through: latest.start + latest.messages.length,
            offset: start + response.messages.length - latest.start,
          })
        }
        if (epochChanged && !epochReset) {
          onOlderPagePrepended?.(response.messages.length)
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
    conversationRef,
    conversationSessionId,
    markMessagesLoaded,
    onOlderPagePrepended,
    pageLimit,
    sessionId,
    shiftActionTimelineIndices,
    setError,
    updateConversation,
  ])

  useEffect(() => {
    return () => {
      olderRequestGeneration.current += 1
      loadingOlderRef.current = false
    }
  }, [sessionId])

  return { loadOlder, loadingOlder }
}
