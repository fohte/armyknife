/**
 * Ref of a focusable element that leaves while it may have the focus. The focus
 * then goes to a button of the same item, or else to the item's nearest
 * ancestor with `tabindex="-1"`. An item is an element matching the selector
 * below.
 */
export function keepFocusOnRemoval(element: HTMLElement | null) {
  if (element === null) return undefined
  // Both are looked up now, while the element is still on the page.
  const item = element.closest(
    '.syntax-code-block-toolbar, .syntax-code-block-container, .command-frame, .async-action-item, .reply-notice-toast',
  )
  const holder = item?.parentElement?.closest<HTMLElement>('[tabindex="-1"]')
  return () => {
    if (document.activeElement !== element) return
    // The element is still on the page while React detaches its ref.
    queueMicrotask(() => {
      // Something else may have taken the focus.
      const focused = document.activeElement
      if (focused !== null && focused !== document.body) return
      const next =
        item?.isConnected === true
          ? item.querySelector<HTMLElement>('button:not(:disabled)')
          : null
      const target = next ?? holder
      target?.focus({ preventScroll: true })
    })
  }
}
