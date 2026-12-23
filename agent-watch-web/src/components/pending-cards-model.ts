import type { CardType } from '#card-references'
import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import type { SessionElapsedStore } from '#components/session-elapsed-context'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import type { PendingCard, Session } from '#types'

export type PendingReview = {
  id: string
  title: string
  waitingSince: number
  url: string
  exposedUrl: string | null
  session: Session
}

export type PendingItem =
  | {
      kind: 'card'
      key: string
      card: PendingCard
      waitingSince: number
    }
  | {
      kind: 'review'
      key: string
      review: PendingReview
      waitingSince: number
    }

function reviewWaitingSince(
  session: Session,
  elapsedStore: SessionElapsedStore | null,
  now: number,
) {
  return (
    (elapsedStore?.getStartedAt(session.id) ?? now) -
    session.elapsedSeconds * 1_000
  )
}

function reviewKey(sessionId: string) {
  return `review:${sessionId}`
}

// The keys that reviews of these sessions would have, while none is pending.
export function finishedReviewKeys(sessions: readonly Session[]) {
  return sessions
    .filter((session) => getPendingCritReviewUrl(session) === null)
    .map((session) => reviewKey(session.id))
}

export function pendingReviews(
  sessions: readonly Session[],
  ancestorId: string,
  elapsedStore: SessionElapsedStore | null,
): PendingReview[] {
  const now = Date.now()
  return sessions.flatMap((session) => {
    if (!session.ancestorSessionIds.includes(ancestorId)) return []
    const url = getPendingCritReviewUrl(session)
    if (url === null) return []
    const exposedUrl = session.webUis?.find(
      (webUi) => webUi.name === 'crit' && webUi.url === url,
    )?.exposedUrl
    return [
      {
        id: session.id,
        title: session.title || UNTITLED_SESSION_TITLE,
        waitingSince: reviewWaitingSince(session, elapsedStore, now),
        url,
        exposedUrl: exposedUrl ?? null,
        session,
      },
    ]
  })
}

export function pendingCardKey(sessionId: string, type: CardType, seq: number) {
  return `${sessionId}:${type}:${String(seq)}`
}

export function itemKey(card: PendingCard) {
  return pendingCardKey(card.sessionId, card.item.type, card.item.seq)
}

// The card as a conversation item, naming the session it came from.
export function cardMessage(card: PendingCard) {
  const item = card.item
  return card.own === true
    ? item
    : {
        ...item,
        sourceSession: { id: card.sessionId, title: card.sessionTitle },
      }
}

// The cards that no answer is being sent for.
export function listedCards(
  cards: readonly PendingCard[],
  operationKeys: readonly string[],
) {
  const answering = new Set(operationKeys)
  return cards.filter((card) => !answering.has(itemKey(card)))
}

export function isLater(item: PendingItem) {
  return (
    item.kind === 'card' &&
    item.card.item.type === 'todo' &&
    item.card.item.folded === true
  )
}

// The rows of the list: what waits for an answer now, oldest first, then what
// was put off.
export function pendingItems(
  cards: readonly PendingCard[],
  reviews: readonly PendingReview[],
): PendingItem[] {
  return [
    ...cards.map((card) => ({
      kind: 'card' as const,
      key: itemKey(card),
      card,
      waitingSince: Date.parse(card.item.createdAt) || 0,
    })),
    ...reviews.map((review) => ({
      kind: 'review' as const,
      key: reviewKey(review.id),
      review,
      waitingSince: review.waitingSince,
    })),
  ].sort(
    (left, right) =>
      Number(isLater(left)) - Number(isLater(right)) ||
      left.waitingSince - right.waitingSince ||
      left.key.localeCompare(right.key, 'en'),
  )
}

export type PendingGroup = {
  id: string
  title: string
  own: boolean
  items: PendingItem[]
}

export function senderOf(item: PendingItem) {
  return item.kind === 'review'
    ? { id: item.review.id, title: item.review.title, own: false }
    : {
        id: item.card.sessionId,
        title: item.card.sessionTitle,
        own: item.card.own === true,
      }
}

// One group per sending session. Groups with something waiting come before
// later-only ones, and the own group leads each of the two. `items` must be in
// `pendingItems` order, which the groups otherwise keep.
export function pendingGroups(items: readonly PendingItem[]): PendingGroup[] {
  const groups = new Map<string, PendingGroup>()
  for (const item of items) {
    const sender = senderOf(item)
    const group = groups.get(sender.id)
    if (group === undefined) {
      groups.set(sender.id, { ...sender, items: [item] })
    } else {
      group.items.push(item)
    }
  }
  return [...groups.values()].sort(
    (left, right) =>
      Number(left.items.every(isLater)) - Number(right.items.every(isLater)) ||
      Number(right.own) - Number(left.own),
  )
}

export function titleOf(item: PendingItem | undefined) {
  if (item === undefined) return ''
  return item.kind === 'review' ? 'crit のレビュー' : item.card.item.title
}

export function kindOf(item: PendingItem | undefined) {
  if (item === undefined) return ''
  if (item.kind === 'review') return 'Review'
  return item.card.item.type === 'proposal' ? 'Proposal' : 'To-do'
}

export function countFor(
  items: readonly PendingItem[],
  type: 'proposal' | 'todo',
  one: string,
  many: string,
) {
  const count = items.filter(
    (item) =>
      !isLater(item) && item.kind === 'card' && item.card.item.type === type,
  ).length
  return count === 0 ? '' : `${String(count)} ${count === 1 ? one : many}`
}
