/**
 * Ref of a button that leaves while it may have the focus. The focus then goes
 * to another button of the same item, or else to the item's nearest ancestor
 * with `tabindex="-1"`. An item is an element matching the selector below.
 */
export function keepFocusOnRemoval(button: HTMLButtonElement | null) {
  if (button === null) return undefined
  // Both are looked up now, while the button is still on the page.
  const item = button.closest(
    '.syntax-code-block-toolbar, .command-frame, .async-action-item',
  )
  const holder = item?.parentElement?.closest<HTMLElement>('[tabindex="-1"]')
  return () => {
    if (document.activeElement !== button) return
    // The button is still on the page while React detaches its ref.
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
