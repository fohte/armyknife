// Names of the proposal and to-do cards that conversations refer to.
import type { ChatItem } from '#types'

export type CardType = 'proposal' | 'todo'

const cardMessageIdPattern = /^(proposal|todo)-([1-9]\d{0,8})$/

// How a conversation writes a card, and the `message` of a URL that links to it.
export function cardMessageId(type: CardType, seq: number): string {
  return `${type}-${String(seq)}`
}

export function parseCardMessageId(
  id: string,
): { type: CardType; seq: number } | null {
  const [, type, digits] = cardMessageIdPattern.exec(id) ?? []
  return type === 'proposal' || type === 'todo'
    ? { type, seq: Number(digits) }
    : null
}

// What the reference store and the server call a card.
export function cardKey(sessionId: string, type: CardType, seq: number) {
  return `${sessionId}/${cardMessageId(type, seq)}`
}

// A card has no message ID, so it is named by its kind and number.
export function messageHasId(message: ChatItem, id: string): boolean {
  return message.type === 'proposal' || message.type === 'todo'
    ? cardMessageId(message.type, message.seq) === id
    : 'id' in message && message.id === id
}

function isPendingCardMessage(message: ChatItem): boolean {
  if (message.type === 'todo') return message.resolution === null
  return (
    message.type === 'proposal' &&
    message.answer === null &&
    !message.resolved &&
    message.resolution === null
  )
}

// Whether a link to `id` can scroll to this message. A pending card has no place
// of its own in the conversation, as it is listed above the reply box.
export function isLinkTarget(message: ChatItem, id: string): boolean {
  return messageHasId(message, id) && !isPendingCardMessage(message)
}
