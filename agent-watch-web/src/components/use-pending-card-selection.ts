import { useEffect, useRef, useState } from 'react'

import {
  isLater,
  type PendingItem,
  senderOf,
} from '#components/pending-cards-model'

// null: closed. A null key: the titles.
export type PendingView = { key: string | null } | null

type Listed = { key: string; senderId: string; later: boolean }

// What opens in place of an item that left the list, preferring one that is
// waiting, or put off, as it was.
function successorOf(
  key: string,
  before: readonly Listed[],
  now: readonly Listed[],
) {
  const index = before.findIndex((item) => item.key === key)
  const removed = before[index]
  if (removed === undefined) return null
  const sameKind = now.filter((item) => item.later === removed.later)
  const after = before.slice(index + 1)
  const ofSender = (item: Listed) => item.senderId === removed.senderId
  // The rest of the same session comes first, even what is listed above.
  const next = [
    ...after.filter(ofSender),
    ...before.slice(0, index).filter(ofSender),
    ...after,
  ].find((item) => sameKind.some((other) => other.key === item.key))
  // After the last put-off item comes what waits. Not the other way round, as
  // answering the last waiting item closes.
  const fallback = sameKind[0] ?? (removed.later ? now[0] : undefined)
  return (next ?? fallback)?.key ?? null
}

export function usePendingCardSelection({
  items,
  allItems,
  defaultView,
}: {
  // The items that no answer is being sent for, in list order.
  items: readonly PendingItem[]
  allItems: readonly PendingItem[]
  defaultView: PendingView
}) {
  const [view, setView] = useState<PendingView>(defaultView)
  const listed = items.map((item) => ({
    key: item.key,
    senderId: senderOf(item).id,
    later: isLater(item),
  }))
  const previousListed = useRef<Listed[]>([])
  const previousWaiting = useRef<string[]>([])

  let expandedKey: string | null = null
  if (view !== null) {
    if (view.key === null) {
      expandedKey = listed.length === 1 ? (listed[0]?.key ?? null) : null
    } else {
      expandedKey = listed.some((item) => item.key === view.key)
        ? view.key
        : successorOf(view.key, previousListed.current, listed)
    }
  }

  useEffect(() => {
    const before = previousWaiting.current
    const waiting = allItems
      .filter((item) => !isLater(item))
      .map((item) => item.key)
    previousListed.current = listed
    previousWaiting.current = waiting
    if (view === null) return
    // Answering or putting off the last waiting item closes, but an item that
    // had already been put off stays open.
    const lastWaitingLeft =
      before.length > 0 &&
      waiting.length === 0 &&
      (view.key === null || before.includes(view.key))
    // An item missing only from `items` has its answer in flight, and comes
    // back if that fails.
    const gone =
      expandedKey === null &&
      view.key !== null &&
      !allItems.some((item) => item.key === view.key)
    if (allItems.length === 0 || lastWaitingLeft || gone) setView(null)
    else if (expandedKey !== null && expandedKey !== view.key) {
      setView({ key: expandedKey })
    }
  })

  return { view, expandedKey, setView }
}
