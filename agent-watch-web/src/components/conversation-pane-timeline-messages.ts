import { cloneElement, isValidElement, type ReactNode } from 'react'

import type { ChatItem } from '#types'

type ConversationTimelineMessage = {
  element: ReactNode
  index?: number
  timestamp?: string | undefined
}

type ConversationMessageRange = {
  start: number
  messages: readonly ChatItem[]
}

type ConversationMessageElements = {
  elements: readonly ReactNode[]
  conversationMessageIndices: readonly (number | undefined)[]
  conversationMessageTimestamps: readonly (string | undefined)[]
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

function createConversationTimelineMessages({
  elements,
  conversationMessageIndices,
  conversationMessageTimestamps,
}: ConversationMessageElements): ConversationTimelineMessage[] {
  return elements.map((element, offset) => {
    const index = conversationMessageIndices[offset]
    return {
      element,
      ...(index === undefined ? {} : { index }),
      timestamp: conversationMessageTimestamps[offset],
    }
  })
}

function mergeConversationTimelineMessages(
  ...groups: readonly (readonly ConversationTimelineMessage[])[]
): ConversationTimelineMessage[] {
  return groups
    .flat()
    .toSorted((left, right) => (left.index ?? 0) - (right.index ?? 0))
}

// Each range numbers its repeats separately, so rows with the same content would
// share a key, and React then leaves removed rows behind. The latest rows keep
// their keys, or their open state would move to another row. The window and the
// gap share a prefix, as rows move between them.
function withLinkedKey(
  message: ConversationTimelineMessage,
  seenKeys: Set<string>,
): ConversationTimelineMessage {
  const { element } = message
  if (!isValidElement(element) || element.key === null) return message
  let key = `linked:${element.key}`
  while (seenKeys.has(key)) key = `${key}:again`
  seenKeys.add(key)
  return { ...message, element: cloneElement(element, { key }) }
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
  const latestTimelineMessages =
    createConversationTimelineMessages(conversation)
  const shiftedLatestMessages = latestTimelineMessages.map((message) => ({
    ...message,
    ...(message.index === undefined
      ? {}
      : { index: latestStart + message.index - conversationStart }),
  }))
  const linkedWindowTimelineMessages =
    createConversationTimelineMessages(linkedWindow)
  const gapTimelineMessages = createConversationTimelineMessages(newer)
  const seenKeys = new Set<string>()
  const linkedKeyed = (messages: readonly ConversationTimelineMessage[]) =>
    messages.map((message) => withLinkedKey(message, seenKeys))
  return {
    conversation: linkedWindowActive
      ? linkedKeyed(linkedWindowTimelineMessages)
      : latestTimelineMessages,
    newer: linkedWindowActive
      ? mergeConversationTimelineMessages(
          linkedKeyed(gapTimelineMessages),
          shiftedLatestMessages,
        )
      : [],
    gapCount: linkedWindowActive
      ? Math.max(0, latestStart - (newerStart + newerCount))
      : 0,
  }
}
