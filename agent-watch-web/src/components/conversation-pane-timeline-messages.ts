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
  latest,
  newerStart,
  newerCount,
  latestStart,
  linkedWindow,
}: {
  conversation: ConversationMessageElements
  newer: ConversationMessageElements
  latest: ConversationMessageElements
  newerStart: number
  newerCount: number
  latestStart: number
  linkedWindow: boolean
}) {
  return {
    conversation: createConversationTimelineMessages(
      conversation.elements,
      conversation.conversationMessageIndices,
    ),
    newer: mergeConversationTimelineMessages(
      createConversationTimelineMessages(
        newer.elements,
        newer.conversationMessageIndices,
      ),
      createConversationTimelineMessages(
        latest.elements,
        latest.conversationMessageIndices,
      ),
    ),
    gapCount: linkedWindow
      ? Math.max(0, latestStart - (newerStart + newerCount))
      : 0,
  }
}
