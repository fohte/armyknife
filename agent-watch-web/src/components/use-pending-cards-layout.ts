import {
  type MouseEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
} from 'react'

// A press that took the focus off the text field would close the phone keyboard
// and move what is being pressed.
export function keepFieldFocused(event: MouseEvent) {
  if (
    event.target instanceof Element &&
    event.target.closest(
      'textarea, input:not([type="radio"], [type="checkbox"])',
    ) === null
  ) {
    event.preventDefault()
  }
}

// The same for a card in the conversation, outside of which a press still takes
// the focus away.
export function keepCardFieldFocused(event: MouseEvent) {
  if (
    event.target instanceof Node &&
    document.activeElement?.closest('article')?.contains(event.target) === true
  ) {
    keepFieldFocused(event)
  }
}

// Puts the comment field and its buttons right above the phone keyboard.
export function useRevealedField(
  rootRef: RefObject<HTMLElement | null>,
  active: boolean,
) {
  useEffect(() => {
    const root = rootRef.current
    if (!active || root === null) return
    // Only on a change of size, so that other renders leave the card where the
    // user scrolled it.
    const observer = new ResizeObserver(() => {
      const field = document.activeElement
      if (!(field instanceof HTMLElement) || !root.contains(field)) return
      const card =
        field.closest('.pending-card-body, .inbox-item-pane-card') ??
        field.closest('article')
      card?.scrollIntoView({ block: 'end' })
      // A card too tall for both keeps the field in view, below its title.
      const title = field
        .closest('.pending-card-item')
        ?.querySelector<HTMLElement>('.pending-card-item-top')
      field.style.scrollMarginTop = `${String(title?.offsetHeight ?? 0)}px`
      field.scrollIntoView({ block: 'nearest' })
    })
    observer.observe(root)
    return () => {
      observer.disconnect()
    }
  }, [active, rootRef])
}

// Opening, going back and closing remove the element that had the focus.
export function useKeptFocus(
  rootRef: RefObject<HTMLElement | null>,
  shown: boolean,
  itemKey: string | null,
) {
  // Stays true when the focused element is removed, which fires no event.
  const heldRef = useRef(false)
  const lastItemKeyRef = useRef<string | null>(null)

  useEffect(() => {
    const track = (event: Event) => {
      heldRef.current =
        event.target instanceof Node &&
        rootRef.current?.contains(event.target) === true
    }
    document.addEventListener('focusin', track, true)
    document.addEventListener('pointerdown', track, true)
    return () => {
      document.removeEventListener('focusin', track, true)
      document.removeEventListener('pointerdown', track, true)
    }
  }, [rootRef])

  useLayoutEffect(() => {
    const previousKey = lastItemKeyRef.current
    if (itemKey !== null) lastItemKeyRef.current = itemKey
    const root = rootRef.current
    const focused = document.activeElement
    if (
      !heldRef.current ||
      root === null ||
      (focused !== null && focused !== document.body)
    ) {
      return
    }
    const rows = Array.from(
      root.querySelectorAll<HTMLElement>('.pending-card-row-trigger'),
    )
    const target = !shown
      ? null
      : itemKey !== null
        ? root.querySelector<HTMLElement>('.pending-cards-back')
        : (rows.find((row) => row.dataset['pendingKey'] === previousKey) ??
          rows[0])
    ;(target ?? root.querySelector<HTMLElement>('.pending-cards-line'))?.focus()
  }, [itemKey, rootRef, shown])
}
