import type { ReactNode } from 'react'

import type { ChatItem } from '#types'

type ConversationTimelineMessage = {
  element: ReactNode
  index?: number
}

type ConversationMessageRange = {
  start: number
  messages: readonly ChatItem[]
}

type ConversationMessageElements = {
  elements: readonly ReactNode[]
  conversationMessageIndices: readonly (number | undefined)[]
}

export function mergeConversationMessageRanges(
  ...ranges: readonly ConversationMessageRange[]
): ChatItem[] {
  return ranges
    .flatMap(({ messages, start }) =>
      messages.map((message, offset) => ({ index: start + offset, message })),
    )
    .toSorted((left, right) => left.index - right.index)
    .map(({ message }) => message)
}

export function createConversationTimelineMessages(
  elements: readonly ReactNode[],
  indices: readonly (number | undefined)[],
): ConversationTimelineMessage[] {
  return elements.flatMap((element, offset) => {
    const index = indices[offset]
    return [{ element, ...(index === undefined ? {} : { index }) }]
  })
}

export function mergeConversationTimelineMessages(
  ...groups: readonly (readonly ConversationTimelineMessage[])[]
): ConversationTimelineMessage[] {
  return groups
    .flat()
    .toSorted((left, right) => (left.index ?? 0) - (right.index ?? 0))
}

export function createConversationTimelineGroups({
  conversation,
  newer,
  linkedWindow,
  conversationStart,
  linkedWindowActive,
  newerStart,
  newerCount,
  latestStart,
}: {
  conversation: ConversationMessageElements
  newer: ConversationMessageElements
  linkedWindow: ConversationMessageElements
  conversationStart: number
  linkedWindowActive: boolean
  newerStart: number
  newerCount: number
  latestStart: number
}) {
  const latestTimelineMessages = createConversationTimelineMessages(
    conversation.elements,
    conversation.conversationMessageIndices,
  )
  const shiftedLatestMessages = latestTimelineMessages.map((message) => ({
    ...message,
    ...(message.index === undefined
      ? {}
      : { index: latestStart + message.index - conversationStart }),
  }))
  const linkedWindowTimelineMessages = createConversationTimelineMessages(
    linkedWindow.elements,
    linkedWindow.conversationMessageIndices,
  )
  const gapTimelineMessages = createConversationTimelineMessages(
    newer.elements,
    newer.conversationMessageIndices,
  )
  return {
    conversation: linkedWindowActive
      ? linkedWindowTimelineMessages
      : latestTimelineMessages,
    newer: linkedWindowActive
      ? mergeConversationTimelineMessages(
          gapTimelineMessages,
          shiftedLatestMessages,
        )
      : [],
    gapCount: linkedWindowActive
      ? Math.max(0, latestStart - (newerStart + newerCount))
      : 0,
  }
}
