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
  return undefined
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
  // Matching their ends is inexact if the conversation grew in between, so leave
  // at least one message unread: the page read for it shows where `latest` is.
  return Math.max(
    transcriptEnd(page) - (transcriptEnd(latest) - latest.start),
    page.start + page.messages.length + 1,
  )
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
