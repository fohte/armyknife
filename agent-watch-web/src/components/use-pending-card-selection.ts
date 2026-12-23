import { useCallback, useEffect, useRef, useState } from 'react'

export function usePendingCardSelection(
  itemKeys: readonly string[],
  // Those of itemKeys still waiting for an answer, in the same order.
  waitingKeys: readonly string[],
  open: boolean,
) {
  const [selectionKey, setSelectionKey] = useState<string | null>(null)
  const previousItemKeys = useRef<string[]>([])
  const itemKeysSignature = itemKeys.join('\u0000')
  // What may open in place of a row that left the list.
  const successorKeys = waitingKeys.length > 0 ? waitingKeys : itemKeys
  const successors = new Set(successorKeys)
  const selectedIndex = itemKeys.findIndex((key) => key === selectionKey)
  const previousSelectionIndex =
    selectionKey === null ? -1 : previousItemKeys.current.indexOf(selectionKey)
  const nextAfterSelection =
    previousSelectionIndex < 0
      ? undefined
      : previousItemKeys.current
          .slice(previousSelectionIndex + 1)
          .find((key) => successors.has(key))
  const expandedKey = open
    ? selectedIndex >= 0
      ? selectionKey
      : (nextAfterSelection ?? successorKeys[0])
    : null

  useEffect(() => {
    if (selectionKey !== expandedKey) setSelectionKey(expandedKey ?? null)
    previousItemKeys.current =
      itemKeysSignature === '' ? [] : itemKeysSignature.split('\u0000')
  }, [expandedKey, itemKeysSignature, selectionKey])

  return { expandedKey, setSelectionKey }
}

// Opens the list on the row that has been asked for, and returns the ref to
// attach to that row once it has opened.
export function useRequestedPendingCard({
  requestedKey,
  onRequestedKeyHandled,
  setOpen,
  setSelectionKey,
}: {
  requestedKey: string | null
  onRequestedKeyHandled: (() => void) | undefined
  setOpen: (open: boolean) => void
  setSelectionKey: (key: string) => void
}) {
  useEffect(() => {
    if (requestedKey === null) return
    setOpen(true)
    setSelectionKey(requestedKey)
  }, [requestedKey, setOpen, setSelectionKey])

  return useCallback(
    (row: HTMLDivElement | null) => {
      if (row === null) return
      row.scrollIntoView({ block: 'nearest' })
      onRequestedKeyHandled?.()
    },
    [onRequestedKeyHandled],
  )
}
