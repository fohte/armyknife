import { Result } from 'neverthrow'
import { useEffect, useState } from 'react'

function storageKey(sessionId: string) {
  return `agent-watch-web:pending-cards-folded:${sessionId}`
}

function readKeys(sessionId: string): readonly string[] | null {
  return Result.fromThrowable(
    () =>
      JSON.parse(
        window.localStorage.getItem(storageKey(sessionId)) ?? 'null',
      ) as unknown,
  )().match(
    (value) =>
      Array.isArray(value) && value.every((key) => typeof key === 'string')
        ? value
        : null,
    () => null,
  )
}

// Without storage, the fold lasts while the conversation stays mounted.
function writeKeys(sessionId: string, keys: readonly string[] | null) {
  Result.fromThrowable(() => {
    if (keys === null) {
      window.localStorage.removeItem(storageKey(sessionId))
    } else {
      window.localStorage.setItem(storageKey(sessionId), JSON.stringify(keys))
    }
  })().unwrapOr(undefined)
}

// Whether the rows of a session are folded away. What was listed when they were
// folded is remembered, and anything else waiting brings them back.
export function useFoldedPendingCards({
  sessionId,
  itemKeys,
  waitingKeys,
  finishedKeys,
  defaultFolded,
}: {
  sessionId: string
  itemKeys: readonly string[]
  waitingKeys: readonly string[]
  // Keys that will be used again, to be forgotten once their item is over.
  finishedKeys: readonly string[]
  defaultFolded: boolean
}) {
  const [foldedKeys, setFoldedKeys] = useState(() =>
    defaultFolded ? itemKeys : readKeys(sessionId),
  )
  const folded =
    foldedKeys !== null && waitingKeys.every((key) => foldedKeys.includes(key))
  const change = (keys: readonly string[] | null) => {
    setFoldedKeys(keys)
    writeKeys(sessionId, keys)
  }

  useEffect(() => {
    if (foldedKeys === null) return
    if (!folded) {
      change(null)
      return
    }
    const kept = foldedKeys.filter((key) => !finishedKeys.includes(key))
    if (kept.length !== foldedKeys.length) change(kept)
  })

  return {
    folded,
    fold: () => {
      change(itemKeys)
    },
    unfold: () => {
      change(null)
    },
  }
}
