// The user's own messages of a whole conversation. In a complete list, `index`
// and `head` count from the start of the conversation.
import { sharedHeadPosition } from '#components/linked-message-window-position'
import { isOwnMessage } from '#components/own-message'
import type { ConversationResponse } from '#types'

export type OwnMessageEntry = {
  id?: string | undefined
  index: number
  // `data-conversation-index` of a loaded message.
  displayIndex?: number
}

export type OwnMessages = {
  entries: readonly OwnMessageEntry[]
  // False while the part before the latest side is unknown, which leaves
  // `entries` with the latest side only, counted from its head.
  complete: boolean
  // What the gap of a linked window hides.
  gap: { first: number; end: number } | null
}

export type OwnMessageList = {
  // The position of the first message of `conversation`.
  head: number
  prefix: readonly OwnMessageEntry[]
  conversation: ConversationResponse
}

type Page = { start: number; messages: ConversationResponse['messages'] }

export type LinkedWindowPages = {
  latestStart: number
  window: Page
  newer: Page
}

export function ownEntries(
  messages: ConversationResponse['messages'],
  head: number,
  displayStart: number,
): OwnMessageEntry[] {
  return messages.flatMap((message, offset) =>
    isOwnMessage(message)
      ? [
          {
            id: 'id' in message ? message.id : undefined,
            index: head + offset,
            displayIndex: displayStart + offset,
          },
        ]
      : [],
  )
}

// The list of a conversation that is loaded from its start, or null when the
// part before it has to be asked for.
export function loadedOwnMessageList(
  conversation: ConversationResponse,
): OwnMessageList | null {
  const { start, epoch, olderCursor } = conversation
  return start > 0 || (epoch !== undefined && olderCursor != null)
    ? null
    : { head: 0, prefix: [], conversation }
}

// Carries the list over to a newer state of the conversation, or returns null
// when it has to be asked for again.
export function advanceOwnMessageList(
  list: OwnMessageList,
  next: ConversationResponse,
): OwnMessageList | null {
  const previous = list.conversation
  // A reset replaces the messages, so nothing tells where they are.
  if (next.epochReset === true && next.epoch !== previous.epoch) return null
  // Positions count from the head of the epoch. A new one comes with an older
  // page, which leaves the end as it was.
  const head =
    next.epoch === previous.epoch
      ? list.head + next.start - previous.start
      : (sharedHeadPosition({ ...previous, start: list.head }, next) ??
        list.head + previous.messages.length - next.messages.length)
  if (head === list.head) return { ...list, conversation: next }
  // Messages that arrived and were dropped since `previous` were never held.
  if (head - list.head > previous.messages.length) return null
  const prefix =
    head < list.head
      ? list.prefix.filter((entry) => entry.index < head)
      : [
          ...list.prefix,
          ...ownEntries(
            previous.messages.slice(0, head - list.head),
            list.head,
            previous.start,
          ).filter((entry) => entry.id !== undefined),
        ]
  return { head, prefix, conversation: next }
}

// The pages of a linked window count from another message than the list does.
// A message that both hold places them exactly, and `latestStart`, which may be
// an estimate, places them otherwise.
export function ownMessageGap(
  entries: readonly OwnMessageEntry[],
  head: number,
  { latestStart, window, newer }: LinkedWindowPages,
): { first: number; end: number } {
  const positions = new Map(entries.map((entry) => [entry.id, entry.index]))
  positions.delete(undefined)
  const [offset = head - latestStart] = [window, newer]
    .flatMap(({ messages, start }) => ownEntries(messages, start, start))
    .flatMap(({ id, index }) => {
      const position = positions.get(id)
      return position === undefined ? [] : [position - index]
    })
  return {
    first: Math.min(newer.start + newer.messages.length + offset, head),
    end: head,
  }
}
