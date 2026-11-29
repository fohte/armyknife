import { areJsonValuesEqual } from '#components/json-value-equality'
import type { ChatItem } from '#types'

export function shareUnchangedMessages(
  previous: ChatItem[],
  next: ChatItem[],
  previousStart = 0,
  nextStart = 0,
): ChatItem[] {
  let unchanged = previousStart === nextStart && previous.length === next.length
  const previousByPosition = new Map(
    previous.map((message, index) => [previousStart + index, message]),
  )
  const shared = next.map((message, index) => {
    const previousMessage = previousByPosition.get(nextStart + index)
    if (
      previousMessage !== undefined &&
      areJsonValuesEqual(previousMessage, message)
    ) {
      return previousMessage
    }
    unchanged = false
    return message
  })
  return unchanged ? previous : shared
}

export function reuseEqualValue<T>(previous: T | null, next: T): T {
  return previous !== null && areJsonValuesEqual(previous, next)
    ? previous
    : next
}
