// The user's own messages of a whole conversation. In a complete list, `index`
// and `head` count from the start of the conversation.
import { sharedHeadPosition } from '#components/linked-message-window-position'
import { isOwnMessage, isUnread } from '#components/own-message'
import { ownMessageFirstLine } from '#components/own-message-first-line'
import type { ConversationResponse } from '#types'

export type OwnMessageEntry = {
  id?: string | undefined
  index: number
  // `data-conversation-index` of a loaded message.
  displayIndex?: number
  queuedPromptId?: string | undefined
  // Missing while the message is unread.
  timestamp?: string | undefined
  // The first line.
  text: string
}

// What tells a message apart, on the page or in the list.
export type OwnMessageKey = {
  id?: string | undefined
  displayIndex?: number | undefined
  // Stays when a queued message is read, unlike what is above.
  queuedPromptId?: string | undefined
}

// The list in the two parts that components hold. `latest` follows `prefix`.
export type OwnMessageParts = {
  prefix: readonly OwnMessageEntry[]
  latest: readonly OwnMessageEntry[]
  complete: boolean
}

export type OwnMessages = {
  entries: readonly OwnMessageEntry[]
  // False while the part before the latest side is unknown, which leaves
  // `entries` with the latest side only, counted from its head.
  complete: boolean
  // What the gap of a linked window hides, and where that window starts.
  gap: { first: number; end: number; start: number } | null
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

const NO_ENTRIES: readonly OwnMessageEntry[] = []

export function isSameOwnMessage(a: OwnMessageKey, b: OwnMessageKey) {
  if (a.queuedPromptId !== undefined && b.queuedPromptId !== undefined) {
    return a.queuedPromptId === b.queuedPromptId
  }
  return b.id === undefined
    ? a.id === undefined && a.displayIndex === b.displayIndex
    : a.id === b.id
}

// The entry before or after `message`, null when there is none, or undefined
// when the list is not complete enough to tell.
export function ownNeighbor(
  { prefix, latest, complete }: OwnMessageParts,
  message: OwnMessageKey,
  up: boolean,
): OwnMessageEntry | null | undefined {
  const isMessage = (entry: OwnMessageEntry) => isSameOwnMessage(entry, message)
  const inLatest = latest.findIndex(isMessage)
  const position =
    inLatest >= 0 ? prefix.length + inLatest : prefix.findIndex(isMessage)
  if (position < 0) return complete ? null : undefined
  const next = position + (up ? -1 : 1)
  const neighbor =
    next < prefix.length ? prefix[next] : latest[next - prefix.length]
  // Nothing comes after the latest side, but something may come before it.
  return neighbor ?? (complete || (!up && inLatest >= 0) ? null : undefined)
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
            queuedPromptId: message.queuedPromptId,
            timestamp:
              'timestamp' in message && !isUnread(message)
                ? message.timestamp
                : undefined,
            text: ownMessageFirstLine(message),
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
    : { head: 0, prefix: NO_ENTRIES, conversation }
}

// Carries the list over to a newer state of the conversation, or returns null
// when it has to be asked for again. `prefix` stays the same array unless what
// it holds changes.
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
  if (head < list.head) {
    const kept = list.prefix.filter((entry) => entry.index < head)
    const prefix = kept.length === list.prefix.length ? list.prefix : kept
    return { head, prefix, conversation: next }
  }
  const moved = ownEntries(
    previous.messages.slice(0, head - list.head),
    list.head,
    previous.start,
  ).filter((entry) => entry.id !== undefined)
  const prefix = moved.length === 0 ? list.prefix : [...list.prefix, ...moved]
  return { head, prefix, conversation: next }
}

// The pages of a linked window count from another message than the list does.
// A message that both hold places them exactly, and `latestStart`, which may be
// an estimate, places them otherwise.
export function ownMessageGap(
  { prefix, latest }: Pick<OwnMessageParts, 'prefix' | 'latest'>,
  head: number,
  { latestStart, window, newer }: LinkedWindowPages,
): NonNullable<OwnMessages['gap']> {
  const inPages = [window, newer].flatMap(({ messages, start }) =>
    ownEntries(messages, start, start),
  )
  const ids = new Set(inPages.flatMap(({ id }) => id ?? []))
  const positions = new Map<string, number>()
  for (const entries of [prefix, latest]) {
    for (const { id, index } of entries) {
      if (id !== undefined && ids.has(id)) positions.set(id, index)
    }
  }
  const [offset = head - latestStart] = inPages.flatMap(({ id, index }) => {
    const position = id === undefined ? undefined : positions.get(id)
    return position === undefined ? [] : [position - index]
  })
  return {
    first: Math.min(newer.start + newer.messages.length + offset, head),
    end: head,
    start: window.start + offset,
  }
}
