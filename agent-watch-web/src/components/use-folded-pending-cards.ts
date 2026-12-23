import { Result } from 'neverthrow'
import { useEffect, useState } from 'react'

import type { PendingItem } from '#components/pending-cards-model'

// What was listed when the rows were folded away, and when that was.
type Fold = { keys: readonly string[]; foldedAt: number }

// `waitingSince` of a review comes from whole seconds that reach the browser
// late, so the same request can seem a little newer than the fold.
const REVIEW_SKEW_MS = 5_000

function storageKey(sessionId: string) {
  return `agent-watch-web:pending-cards-folded:${sessionId}`
}

function isFold(value: unknown): value is Fold {
  return (
    typeof value === 'object' &&
    value !== null &&
    'foldedAt' in value &&
    typeof value.foldedAt === 'number' &&
    'keys' in value &&
    Array.isArray(value.keys) &&
    value.keys.every((key) => typeof key === 'string')
  )
}

function readFold(sessionId: string): Fold | null {
  return Result.fromThrowable(
    () =>
      JSON.parse(
        window.localStorage.getItem(storageKey(sessionId)) ?? 'null',
      ) as unknown,
  )().match(
    (value) => (isFold(value) ? value : null),
    () => null,
  )
}

// Without storage, the fold lasts while the conversation stays mounted.
function writeFold(sessionId: string, fold: Fold | null) {
  Result.fromThrowable(() => {
    if (fold === null) {
      window.localStorage.removeItem(storageKey(sessionId))
    } else {
      window.localStorage.setItem(storageKey(sessionId), JSON.stringify(fold))
    }
  })().unwrapOr(undefined)
}

// A review keeps its key each time it is asked for again, so only its age tells
// a new request apart. Cards are not compared by age: their time is the
// server's, not this browser's.
function isFoldedAway(item: PendingItem, fold: Fold) {
  return (
    fold.keys.includes(item.key) &&
    (item.kind !== 'review' ||
      item.waitingSince <= fold.foldedAt + REVIEW_SKEW_MS)
  )
}

// Whether the rows of a session are folded away. Anything waiting that was not
// there when they were folded brings them back.
export function useFoldedPendingCards({
  sessionId,
  items,
  waiting,
  defaultFolded,
}: {
  sessionId: string
  items: readonly PendingItem[]
  waiting: readonly PendingItem[]
  defaultFolded: boolean
}) {
  const [fold, setFold] = useState<Fold | null>(() =>
    defaultFolded
      ? { keys: items.map(({ key }) => key), foldedAt: Infinity }
      : readFold(sessionId),
  )
  const folded =
    fold !== null && waiting.every((item) => isFoldedAway(item, fold))
  const change = (next: Fold | null) => {
    setFold(next)
    writeFold(sessionId, next)
  }

  // Forgotten once something new has arrived, so that it going away again does
  // not fold the rows.
  useEffect(() => {
    if (fold !== null && !folded) change(null)
  })

  return {
    folded,
    fold: () => {
      change({ keys: items.map(({ key }) => key), foldedAt: Date.now() })
    },
    unfold: () => {
      change(null)
    },
  }
}
