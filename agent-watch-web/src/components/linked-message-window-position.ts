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
    message.type === 'subagent_report' ||
    ((message.type === 'assistant' ||
      message.type === 'narration' ||
      message.type === 'tool_summary' ||
      message.type === 'peer') &&
      message.timestamp !== undefined)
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

// Whether `page` ends, from `position` on, with the messages that head `latest`.
function overlapsFrom(
  page: ConversationResponse,
  latest: ConversationResponse,
  position: number,
): boolean {
  if (position < page.start) return false
  const overlap = page.messages.slice(position - page.start)
  return (
    overlap.length > 0 &&
    overlap.every(
      (message, index) =>
        JSON.stringify(message) === JSON.stringify(latest.messages[index]),
    )
  )
}

// Like `sharedHeadPosition`, but also without a shared message.
// `sameEpochPosition` is the one to keep when both count alike.
export function latestHeadPosition(
  page: ConversationResponse,
  latest: ConversationResponse,
  sameEpochPosition: number = latest.start,
): number {
  const sharedPosition = sharedHeadPosition(page, latest)
  if (sharedPosition !== undefined) return sharedPosition
  if (page.epoch === latest.epoch) return sameEpochPosition
  const countedPosition =
    transcriptEnd(page) - (transcriptEnd(latest) - latest.start)
  if (overlapsFrom(page, latest, countedPosition)) return countedPosition
  // Matching their ends is inexact if the conversation grew in between, so leave
  // at least one message unread: the page read for it shows where `latest` is.
  return Math.max(countedPosition, page.start + page.messages.length + 1)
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
