import { useEffect, useRef, useState } from 'react'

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
