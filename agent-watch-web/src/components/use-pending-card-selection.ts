import { useCallback, useEffect, useRef, useState } from 'react'

export function usePendingCardSelection(
  itemKeys: readonly string[],
  open: boolean,
) {
  const [selectionKey, setSelectionKey] = useState<string | null>(null)
  const previousItemKeys = useRef<string[]>([])
  const itemKeysSignature = itemKeys.join('\u0000')
  const currentItemKeys = new Set(itemKeys)
  const selectedIndex = itemKeys.findIndex((key) => key === selectionKey)
  const previousSelectionIndex =
    selectionKey === null ? -1 : previousItemKeys.current.indexOf(selectionKey)
  const nextAfterSelection =
    previousSelectionIndex < 0
      ? undefined
      : previousItemKeys.current
          .slice(previousSelectionIndex + 1)
          .find((key) => currentItemKeys.has(key))
  const expandedKey = open
    ? selectedIndex >= 0
      ? selectionKey
      : (nextAfterSelection ?? itemKeys[0])
    : null
  const openIndex = itemKeys.findIndex((key) => key === expandedKey)

  useEffect(() => {
    if (selectionKey !== expandedKey) setSelectionKey(expandedKey ?? null)
    previousItemKeys.current =
      itemKeysSignature === '' ? [] : itemKeysSignature.split('\u0000')
  }, [expandedKey, itemKeysSignature, selectionKey])

  return { expandedKey, openIndex, setSelectionKey }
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
