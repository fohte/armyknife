// Tells which positions of the whole conversation are on the screen.
import {
  isSameOwnMessage,
  type OwnMessageEntry,
} from '#components/own-message-list'
import { partitionPoint } from '#components/partition-point'
import {
  ownMessageKeyOf,
  type OwnMessageSource,
} from '#components/use-own-message-move'

export type ConversationView = { from: number; to: number }

export function createConversationViewReader() {
  // Kept across scrolls, so that a scroll searches nothing as long as the
  // conversation.
  let marks: NodeListOf<HTMLElement> | null = null
  let indexed: readonly OwnMessageEntry[] | undefined
  let prefixIndexes = new Map<string, number>()

  const read = (
    scroll: HTMLElement,
    source: OwnMessageSource,
    count: number,
  ): ConversationView | null => {
    if (!source.complete || count === 0) return null
    marks ??= scroll.querySelectorAll<HTMLElement>(
      '[data-own-message="true"], .conversation-message-gap',
    )
    const found = marks
    // The start of a linked window may be an estimate below zero.
    const first = Math.max(0, source.gap?.start ?? source.head)
    // Nothing to tell when the screen shows the whole conversation.
    if (
      first === 0 &&
      scroll.scrollHeight <= scroll.clientHeight &&
      scroll.querySelector('.conversation-message-gap') === null
    ) {
      return null
    }
    if (indexed !== source.prefix) {
      indexed = source.prefix
      prefixIndexes = new Map(
        source.prefix.flatMap(({ id, index }) =>
          id === undefined ? [] : [[id, index]],
        ),
      )
    }

    // The positions an element stands for, from its top to its bottom.
    const span = (element: HTMLElement): [number, number] | undefined => {
      if (element.classList.contains('conversation-message-gap')) {
        return source.gap === null
          ? undefined
          : [source.gap.first, source.gap.end]
      }
      const key = ownMessageKeyOf(element)
      const index =
        (key.id === undefined ? undefined : prefixIndexes.get(key.id)) ??
        source.latest.find(
          (entry) =>
            isSameOwnMessage(entry, key) &&
            // The number of a message without an id is not unique across the
            // pages of a linked window.
            (key.id !== undefined ||
              entry.text === element.dataset['ownMessageFirstLine']),
        )?.index
      return index === undefined ? undefined : [index, index + 1]
    }

    const viewportTop = scroll.getBoundingClientRect().top + scroll.clientTop
    const contentTop = viewportTop - scroll.scrollTop

    // Between two known points, positions are in proportion to the height.
    const positionAt = (y: number) => {
      const low = partitionPoint(
        found.length,
        (i) => (found[i]?.getBoundingClientRect().top ?? y) <= y,
      )
      let from = { y: contentTop, position: first }
      let to = { y: contentTop + scroll.scrollHeight, position: count }
      let inside = false
      for (let i = low - 1; i >= 0; i -= 1) {
        const element = found[i]
        const positions = element && span(element)
        if (element === undefined || positions === undefined) continue
        const { top, bottom } = element.getBoundingClientRect()
        inside = y < bottom
        from = inside
          ? { y: top, position: positions[0] }
          : { y: bottom, position: positions[1] }
        if (inside) to = { y: bottom, position: positions[1] }
        break
      }
      for (let i = low; !inside && i < found.length; i += 1) {
        const element = found[i]
        const positions = element && span(element)
        if (element === undefined || positions === undefined) continue
        to = { y: element.getBoundingClientRect().top, position: positions[0] }
        break
      }
      const ratio =
        to.y > from.y
          ? Math.min(1, Math.max(0, (y - from.y) / (to.y - from.y)))
          : 0
      return from.position + (to.position - from.position) * ratio
    }

    return {
      from: positionAt(viewportTop),
      to: positionAt(viewportTop + scroll.clientHeight),
    }
  }

  return {
    read,
    // For when the conversation holds other elements than before.
    forget: () => {
      marks = null
    },
  }
}
