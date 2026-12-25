import { useCallback, useEffect, useMemo, useRef } from 'react'

import { mergeConversationMessageRanges } from '#components/conversation-pane-timeline-messages'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { isConversationAtBottom } from '#components/conversation-scroll-anchor'
import { useConversationCommandOutputHighlight } from '#components/use-conversation-command-output-highlight'
import { useConversationMessageHighlight } from '#components/use-conversation-message-highlight'
import { useConversationMessageKeyboardNavigation } from '#components/use-conversation-message-keyboard-navigation'
import { useConversationScroll } from '#components/use-conversation-scroll'
import { isOwnMessageJump } from '#components/use-own-message-jump'
import { useOwnMessageKeyboardNavigation } from '#components/use-own-message-keyboard-navigation'
import { useOwnMessageMove } from '#components/use-own-message-move'

export function useConversationPaneScrolling(props: ConversationPaneViewProps) {
  const {
    messages,
    newerMessages = [],
    newerStart = 0,
    linkedWindowMessages = [],
    linkedWindowStart = 0,
    latestStart = 0,
    linkedWindow = false,
    linkedWindowEpoch,
    linkedWindowOlderCursor,
    loading,
    linkedMessageLookupPending = false,
    linkedMessageLookupFailed = false,
    linkedMessage = null,
    ownMessageSource,
    activeSessionTabId = 'conversation',
    loadingOlder = false,
    onLoadOlder = () => undefined,
    onPruneOldMessages = () => undefined,
    onBackToLatest = () => undefined,
    session,
    start = 0,
    epoch,
    olderCursor,
    isMobile = false,
  } = props
  const scrollMessages = useMemo(
    () =>
      mergeConversationMessageRanges(
        {
          messages: linkedWindow ? linkedWindowMessages : [],
          start: linkedWindowStart,
        },
        {
          messages: linkedWindow ? newerMessages : [],
          start: newerStart,
        },
        { messages, start: linkedWindow ? latestStart : start },
      ),
    [
      latestStart,
      linkedWindow,
      linkedWindowMessages,
      linkedWindowStart,
      messages,
      newerMessages,
      newerStart,
      start,
    ],
  )
  const conversationScroll = useConversationScroll({
    messages: scrollMessages,
    loadingOlder,
    onLoadOlder,
    onPruneOldMessages,
    sessionId: session.id,
    start: linkedWindow ? linkedWindowStart : start,
    epoch: linkedWindow ? linkedWindowEpoch : epoch,
    olderCursor: linkedWindow ? linkedWindowOlderCursor : olderCursor,
  })
  const ownMessageMove = useOwnMessageMove(
    conversationScroll.scrollRef,
    ownMessageSource,
  )
  const { announceMove, giveUp } = ownMessageMove
  useEffect(() => {
    // A link from outside moves the conversation.
    if (linkedMessage !== null && !isOwnMessageJump(linkedMessage)) {
      giveUp()
    }
  }, [giveUp, linkedMessage])
  useConversationMessageHighlight({
    sessionId: session.id,
    loading,
    linkedMessageLookupPending,
    linkedMessageLookupFailed,
    linkedMessage,
    messages: scrollMessages,
    scrollRef: conversationScroll.scrollRef,
    placeOwnMessage: ownMessageMove.place,
  })
  useConversationCommandOutputHighlight({
    onMove: announceMove,
    loading,
    messages,
    scrollRef: conversationScroll.scrollRef,
    sessionId: session.id,
  })
  useConversationMessageKeyboardNavigation({
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    scrollRef: conversationScroll.scrollRef,
  })
  const { resumeFollowingLatest, scrollRef } = conversationScroll
  const handleBackToLatest = useCallback(() => {
    giveUp()
    resumeFollowingLatest()
    onBackToLatest()
  }, [giveUp, onBackToLatest, resumeFollowingLatest])
  const handleBackToLatestRef = useRef(handleBackToLatest)
  handleBackToLatestRef.current = handleBackToLatest
  // Where a move down leads with no own message of yours left. It stays the
  // same function, so that the key listener does not give up a waiting move.
  const moveDownToLatest = useCallback(
    (onTheWay: boolean) => {
      const scroll = scrollRef.current
      // At the bottom there is nowhere to go, but a move that has not arrived
      // is still given up.
      if (scroll === null || (!onTheWay && isConversationAtBottom(scroll))) {
        return false
      }
      handleBackToLatestRef.current()
      return true
    },
    [scrollRef],
  )
  useOwnMessageKeyboardNavigation({
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    scrollRef: conversationScroll.scrollRef,
    source: ownMessageSource,
    moves: ownMessageMove,
    moveDownToLatest,
  })

  return {
    ...conversationScroll,
    ownMessageMove,
    handleBackToLatest,
    moveDownToLatest,
  }
}
