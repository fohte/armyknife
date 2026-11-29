import type { ReactNode } from 'react'

type ConversationTimelineMessage = {
  element: ReactNode
  index?: number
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
