import {
  listedCards,
  pendingItems,
  pendingReviews,
} from '#components/pending-cards-model'
import { useSessionElapsedStore } from '#components/session-elapsed-context'
import type { PendingCard, Session } from '#types'

// What the waiting line is drawn for; with nothing listed there is no line.
export function useListedPendingItems({
  session,
  sessions,
  cards,
  pendingCardOperationKeys = [],
  hiddenReviews = false,
}: {
  session: Session
  sessions: readonly Session[]
  cards: readonly PendingCard[]
  pendingCardOperationKeys?: readonly string[] | undefined
  hiddenReviews?: boolean | undefined
}) {
  const elapsedStore = useSessionElapsedStore()
  const reviews = hiddenReviews
    ? []
    : pendingReviews(sessions, session.id, elapsedStore)
  const listed = pendingItems(
    listedCards(cards, pendingCardOperationKeys),
    reviews,
  )
  return { reviews, listed }
}
