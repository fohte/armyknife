// The window around a linked message and the latest side come from separate
// pages, which may count their positions from different messages.
import type { ConversationResponse } from '#types'

type Messages = ConversationResponse['messages']

function transcriptMessageCount(messages: Messages): number {
  return messages.filter((message) => message.type !== 'queued_user').length
}

export function transcriptEnd(response: ConversationResponse): number {
  const transcriptCount = transcriptMessageCount(response.messages)
  return (
    response.start +
    transcriptCount +
    (response.newerCount ?? response.total - response.start - transcriptCount)
  )
}

// A message without an id as a whole, for the kinds that equal content tells to
// be the same one. Rows that the server merges in from other records, such as
// cards, may stand at another position in each page.
function contentKey(message: Messages[number]): string | undefined {
  const identifiable =
    (message.type === 'assistant' ||
      message.type === 'narration' ||
      message.type === 'tool_summary' ||
      message.type === 'peer') &&
    message.timestamp !== undefined
  return identifiable ? JSON.stringify(message) : undefined
}

// Leaves out the content that several messages have.
function contentIndexes(messages: Messages): Map<string, number> {
  const indexes = new Map<string, number>()
  const repeated = new Set<string>()
  for (const [index, message] of messages.entries()) {
    const key = contentKey(message)
    if (key === undefined) continue
    if (indexes.has(key)) repeated.add(key)
    indexes.set(key, index)
  }
  for (const key of repeated) indexes.delete(key)
  return indexes
}

function sharedContentHeadPosition(
  page: ConversationResponse,
  latest: ConversationResponse,
): number | undefined {
  const latestIndexes = contentIndexes(latest.messages)
  for (const [key, index] of contentIndexes(page.messages)) {
    const latestIndex = latestIndexes.get(key)
    if (latestIndex !== undefined) return page.start + index - latestIndex
  }
  return undefined
}

// The position, as `page` counts it, of the first message of the latest side,
// as far as a message that both hold tells.
export function sharedHeadPosition(
  page: ConversationResponse,
  latest: ConversationResponse,
): number | undefined {
  const latestIndexes = new Map(
    latest.messages.flatMap((message, index) =>
      'id' in message ? [[message.id, index] as const] : [],
    ),
  )
  for (const [index, message] of page.messages.entries()) {
    if (!('id' in message)) continue
    const latestIndex = latestIndexes.get(message.id)
    if (latestIndex !== undefined) return page.start + index - latestIndex
  }
  return sharedContentHeadPosition(page, latest)
}

// Where the longest run of rows that ends `page` and equals the rows heading
// `latest` starts.
function equalRowsPosition(
  page: ConversationResponse,
  latest: ConversationResponse,
): number | undefined {
  const rows = page.messages.map((message) => JSON.stringify(message))
  const latestRows = latest.messages.map((message) => JSON.stringify(message))
  const index = rows.findIndex((_, start) =>
    rows.slice(start).every((row, offset) => row === latestRows[offset]),
  )
  return index === -1 ? undefined : page.start + index
}

// The position of the first message of the latest side if both pages end at the
// same message.
function countedHeadPosition(
  page: ConversationResponse,
  latest: ConversationResponse,
): number {
  return transcriptEnd(page) - (transcriptEnd(latest) - latest.start)
}

// Where to end `page`, and where the latest side starts after it, also without a
// shared message. `sameEpochPosition` is the start to keep when both count alike.
export function placeLatestSide(
  page: ConversationResponse,
  latest: ConversationResponse,
  sameEpochPosition: number = latest.start,
): { windowEnd: number; head: number } {
  const at = (head: number) => ({ windowEnd: head, head })
  const sharedPosition = sharedHeadPosition(page, latest)
  if (sharedPosition !== undefined) return at(sharedPosition)
  if (page.epoch === latest.epoch) return at(sameEpochPosition)
  const counted = countedHeadPosition(page, latest)
  const equalPosition = equalRowsPosition(page, latest)
  // Equal rows can still be different ones, such as a repeated hook event, so
  // they are left unread: the page read for them shows where `latest` is. A page
  // that holds nothing else stays whole, or the same one would be read again.
  if (equalPosition !== undefined && equalPosition > page.start) {
    return {
      windowEnd: equalPosition,
      head: Math.max(counted, equalPosition + 1),
    }
  }
  // Matching their ends is inexact if the conversation grew in between, so leave
  // at least one message unread: the page read for it shows where `latest` is.
  return at(Math.max(counted, page.start + page.messages.length + 1))
}

// Drops the messages from `end` on, which leaves the conversation it counts to
// as long as before.
export function cutWindow(
  window: ConversationResponse,
  end: number,
): ConversationResponse {
  const messages = window.messages.slice(0, Math.max(0, end - window.start))
  if (messages.length === window.messages.length) return window
  return {
    ...window,
    messages,
    newerCount:
      transcriptEnd(window) - window.start - transcriptMessageCount(messages),
  }
}
