import { useContext, useEffect, useRef } from 'react'

import { cardKey } from '#card-references'
import {
  findEndedQuestion,
  type SettledOutcome,
  settledOutcome,
} from '#components/settled-outcome'
import type { InboxItem } from '#inbox-items'
import { findItemPullRequest } from '#pull-request-merge-action'
import { useReference } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'
import type { ChatItem, Session } from '#types'

// How the item was settled, or null while it has not been.
export function useSettledOutcome({
  item,
  settled,
  sessions,
  card,
  messages,
}: {
  item: InboxItem
  settled: boolean
  sessions: readonly Session[]
  // The card shown for the item.
  card: ChatItem | undefined
  messages: readonly ChatItem[]
}): SettledOutcome | null {
  const cards = useContext(ReferencedItemsContext)?.cards
  const { session, waiting } = item
  const type =
    waiting.kind === 'Proposal'
      ? 'proposal'
      : waiting.kind === 'Todo'
        ? 'todo'
        : null
  const key =
    settled && type !== null && waiting.seq !== undefined
      ? cardKey(session.id, type, waiting.seq)
      : null
  useEffect(() => {
    if (key === null) return
    cards?.request([key])
    cards?.retry(key)
  }, [cards, key])
  const lookup = useReference(cards, key)

  const knownRef = useRef<{ key: string; at: string } | null>(null)
  if (!settled) {
    knownRef.current = null
    return null
  }
  if (knownRef.current?.key !== item.key) {
    knownRef.current = { key: item.key, at: new Date().toISOString() }
  }

  return settledOutcome({
    kind: waiting.kind,
    card: lookup?.status === 'found' ? lookup.value : undefined,
    question: findEndedQuestion(messages, card),
    closedAt:
      waiting.kind === 'Merge'
        ? findItemPullRequest(sessions, item)?.pullRequest.closedAt
        : undefined,
    knownAt: knownRef.current.at,
  })
}
