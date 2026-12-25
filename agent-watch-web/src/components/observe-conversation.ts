// Calls `onChange` when the conversation scrolls, changes size or changes what
// it holds. Returns the unsubscribe, or null where it cannot be observed.
export function observeConversation(
  scroll: HTMLElement,
  onChange: (mutated?: boolean) => void,
) {
  if (
    typeof ResizeObserver === 'undefined' ||
    typeof MutationObserver === 'undefined'
  ) {
    return null
  }
  const changed = () => {
    onChange()
  }
  const resizeObserver = new ResizeObserver(changed)
  resizeObserver.observe(scroll)
  for (const child of scroll.children) resizeObserver.observe(child)
  const mutationObserver = new MutationObserver((records) => {
    for (const record of records) {
      if (record.target !== scroll) continue
      for (const node of record.removedNodes) {
        if (node instanceof Element) resizeObserver.unobserve(node)
      }
      for (const node of record.addedNodes) {
        if (node instanceof Element) resizeObserver.observe(node)
      }
    }
    onChange(true)
  })
  mutationObserver.observe(scroll, {
    childList: true,
    subtree: true,
    characterData: true,
  })
  scroll.addEventListener('scroll', changed, { passive: true })

  return () => {
    scroll.removeEventListener('scroll', changed)
    mutationObserver.disconnect()
    resizeObserver.disconnect()
  }
}
