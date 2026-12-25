// Picks the own message that a move up or down from the screen leads to.
import type { OwnMessageEntry, OwnMessages } from '#components/own-message-list'
import {
  isOwnMessageElement,
  ownMessagesIn,
} from '#components/use-own-message-move'

// The entry to move to, null when there is none, or undefined when the list is
// not complete enough to tell.
export function ownMessageTarget(
  up: boolean,
  scrollContainer: HTMLElement,
  { entries, complete, gap }: OwnMessages,
  isLastTarget: (element: HTMLElement) => boolean,
): OwnMessageEntry | null | undefined {
  const viewportTop =
    scrollContainer.getBoundingClientRect().top + scrollContainer.clientTop
  const viewportBottom = viewportTop + scrollContainer.clientHeight
  const isVisible = (element: HTMLElement) => {
    const { top, bottom } = element.getBoundingClientRect()
    return bottom > viewportTop && top < viewportBottom
  }
  const isGap = (element: HTMLElement) =>
    element.classList.contains('conversation-message-gap')
  // The first and last position an element stands for.
  const span = (element: HTMLElement): [number, number] | undefined => {
    if (isGap(element)) {
      return gap === null ? undefined : [gap.first, gap.end - 1]
    }
    const entry = entries.find((entry) => isOwnMessageElement(entry, element))
    return entry === undefined ? undefined : [entry.index, entry.index]
  }

  // Going up leads to the last entry before the bound, going down to the first
  // one from it.
  const findBound = () => {
    const ownMessages = ownMessagesIn(scrollContainer)
    const reference =
      ownMessages.find(
        (element) => isLastTarget(element) && isVisible(element),
      ) ?? ownMessages.find(isVisible)
    if (reference !== undefined) {
      const position = span(reference)?.[0]
      return position === undefined ? undefined : up ? position : position + 1
    }
    // Without an own message on screen, the screen is where the move starts,
    // and a gap that is wholly on it lies either way.
    const isAhead = (element: HTMLElement) => {
      const { top, bottom } = element.getBoundingClientRect()
      if (up) {
        return isGap(element)
          ? top < viewportTop || bottom < viewportBottom
          : bottom <= viewportTop
      }
      return isGap(element)
        ? bottom > viewportBottom || top > viewportTop
        : top >= viewportBottom
    }
    const markers = Array.from(
      scrollContainer.querySelectorAll<HTMLElement>(
        '[data-own-message="true"], .conversation-message-gap',
      ),
    )
    const ahead = up ? markers.findLast(isAhead) : markers.find(isAhead)
    if (ahead !== undefined) {
      const positions = span(ahead)
      return positions && (up ? positions[1] + 1 : positions[0])
    }
    const behind = up ? markers[0] : markers.at(-1)
    if (behind === undefined) return Infinity
    const positions = span(behind)
    return positions && (up ? positions[0] : positions[1] + 1)
  }

  const bound = findBound()
  const target =
    bound === undefined
      ? undefined
      : up
        ? entries.findLast((entry) => entry.index < bound)
        : entries.find((entry) => entry.index >= bound)
  if (target !== undefined) return target
  // Nothing comes after the latest side, but something may come before it.
  return complete || (!up && bound !== undefined) ? null : undefined
}
