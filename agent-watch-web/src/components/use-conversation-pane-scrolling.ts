import { useMemo } from 'react'

import { mergeConversationMessageRanges } from '#components/conversation-pane-timeline-messages'
import { useConversationCommandOutputHighlight } from '#components/use-conversation-command-output-highlight'
import {
  type LinkedConversationMessage,
  useConversationMessageHighlight,
} from '#components/use-conversation-message-highlight'
import { useConversationMessageKeyboardNavigation } from '#components/use-conversation-message-keyboard-navigation'
import { useConversationScroll } from '#components/use-conversation-scroll'
import { useOwnMessageKeyboardNavigation } from '#components/use-own-message-keyboard-navigation'
import type { ChatItem } from '#types'

type UseConversationPaneScrollingOptions = {
  messages: readonly ChatItem[]
  newerMessages: readonly ChatItem[]
  newerStart: number
  linkedWindowMessages: readonly ChatItem[]
  linkedWindowStart: number
  latestStart: number
  linkedWindow: boolean
  loading: boolean
  linkedMessageLookupFailed: boolean
  linkedMessage: LinkedConversationMessage | null
  loadingOlder: boolean
  onLoadOlder: () => void
  onPruneOldMessages: () => void
  sessionId: string
  start: number
  epoch: string | undefined
  olderCursor: string | undefined
  isMobile: boolean
}

export function useConversationPaneScrolling({
  messages,
  newerMessages,
  newerStart,
  linkedWindowMessages,
  linkedWindowStart,
  latestStart,
  linkedWindow,
  loading,
  linkedMessageLookupFailed,
  linkedMessage,
  loadingOlder,
  onLoadOlder,
  onPruneOldMessages,
  sessionId,
  start,
  epoch,
  olderCursor,
  isMobile,
}: UseConversationPaneScrollingOptions) {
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
    sessionId,
    start,
    epoch,
    olderCursor,
  })
  useConversationMessageHighlight({
    loading,
    linkedMessageLookupFailed,
    linkedMessage,
    messages,
    scrollRef: conversationScroll.scrollRef,
  })
  useConversationCommandOutputHighlight({
    loading,
    messages,
    scrollRef: conversationScroll.scrollRef,
    sessionId,
  })
  useConversationMessageKeyboardNavigation({
    isMobile,
    scrollRef: conversationScroll.scrollRef,
  })
  useOwnMessageKeyboardNavigation({
    isMobile,
    scrollRef: conversationScroll.scrollRef,
  })

  return conversationScroll
}
