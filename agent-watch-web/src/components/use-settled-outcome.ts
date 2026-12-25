import { useContext, useEffect, useRef } from 'react'

import { cardKey } from '#card-references'
import { cardTypeOf } from '#components/inbox-item-content'
import {
  findEndedQuestion,
  type SettledOutcome,
  settledOutcome,
} from '#components/settled-outcome'
import type { InboxItem } from '#inbox-items'
import { findItemPullRequest } from '#pull-request-merge-action'
import { useReference } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'
import type { ChatItem, Session, SettledPermission } from '#types'

// How the item was settled, or null while it has not been.
export function useSettledOutcome({
  item,
  settled,
  sessions,
  card,
  messages,
  settledPermissions,
}: {
  item: InboxItem
  settled: boolean
  sessions: readonly Session[]
  // The card shown for the item.
  card: ChatItem | undefined
  messages: readonly ChatItem[]
  settledPermissions: readonly SettledPermission[] | undefined
}): SettledOutcome | null {
  const cards = useContext(ReferencedItemsContext)?.cards
  const { session, waiting } = item
  const type = cardTypeOf(waiting.kind)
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

  const knownRef = useRef<{
    key: string
    at: string
    question: ReturnType<typeof findEndedQuestion>
    permission: SettledPermission | undefined
  } | null>(null)
  if (!settled) {
    knownRef.current = null
    return null
  }
  if (knownRef.current?.key !== item.key) {
    knownRef.current = {
      key: item.key,
      at: new Date().toISOString(),
      question: undefined,
      permission: undefined,
    }
  }
  // The first result stays: the same question may be asked, and answered, again,
  // and the server drops an old permission result.
  knownRef.current.question ??= findEndedQuestion(messages, card)
  knownRef.current.permission ??= settledPermissions?.find(
    ({ requestId }) => requestId === waiting.requestId,
  )

  return settledOutcome({
    kind: waiting.kind,
    card: lookup?.status === 'found' ? lookup.value : undefined,
    question: knownRef.current.question,
    closedAt:
      waiting.kind === 'Merge'
        ? findItemPullRequest(sessions, item)?.pullRequest.closedAt
        : undefined,
    permission: knownRef.current.permission,
    knownAt: knownRef.current.at,
  })
}
