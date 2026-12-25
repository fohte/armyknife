import { useEffect, useMemo } from 'react'

import { mergeConversationMessageRanges } from '#components/conversation-pane-timeline-messages'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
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
  const { announceMove } = ownMessageMove
  useEffect(() => {
    // A link from outside moves the conversation.
    if (linkedMessage !== null && !isOwnMessageJump(linkedMessage)) {
      announceMove()
    }
  }, [announceMove, linkedMessage])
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
  useOwnMessageKeyboardNavigation({
    isConversationTabActive: activeSessionTabId === 'conversation',
    isMobile,
    scrollRef: conversationScroll.scrollRef,
    source: ownMessageSource,
    moves: ownMessageMove,
  })

  return { ...conversationScroll, ownMessageMove }
}
