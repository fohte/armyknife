import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import type { SessionElapsedStore } from '#components/session-elapsed-context'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import type { PendingDescendantCard, Session } from '#types'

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
      card: PendingDescendantCard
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

export function itemKey(card: PendingDescendantCard) {
  return `${card.sessionId}:${card.item.type}:${String(card.item.seq)}`
}

export function isLater(item: PendingItem) {
  return (
    item.kind === 'card' &&
    item.card.item.type === 'todo' &&
    item.card.item.folded === true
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
