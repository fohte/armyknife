import { type RefObject, useEffect } from 'react'

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), iframe:not([tabindex="-1"]), [tabindex]:not([tabindex="-1"])'

type UseFocusTrapOptions<T extends HTMLElement> = {
  containerRef: RefObject<T | null>
  initialFocusRef?: RefObject<HTMLElement | null>
  isActive: boolean
}

// A sheet or dialog opened from inside `container` is portaled out of it and
// follows it in the document, on top.
export function isInLayerAbove(target: EventTarget | null, container: Node) {
  const layer =
    target instanceof Element
      ? target.closest('dialog, .mobile-sheet-overlay')
      : null
  return (
    layer !== null &&
    !container.contains(layer) &&
    (container.compareDocumentPosition(layer) &
      Node.DOCUMENT_POSITION_FOLLOWING) !==
      0
  )
}

export function useFocusTrap<T extends HTMLElement>({
  containerRef,
  initialFocusRef,
  isActive,
}: UseFocusTrapOptions<T>) {
  useEffect(() => {
    if (!isActive) return
    const container = containerRef.current
    if (container === null) return

    const previouslyFocused = document.activeElement
    const getFocusableElements = () =>
      Array.from(
        container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
      ).filter((element) => element.getClientRects().length > 0)
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Tab' || isInLayerAbove(event.target, container)) return
      const focusableElements = getFocusableElements()
      const first = focusableElements[0]
      const last = focusableElements.at(-1)
      if (first === undefined || last === undefined) {
        event.preventDefault()
        container.focus()
        return
      }

      const focusIsOutsideContainer = !container.contains(
        document.activeElement,
      )
      const focusIsOnContainer = document.activeElement === container
      if (
        (event.shiftKey &&
          (document.activeElement === first ||
            focusIsOutsideContainer ||
            focusIsOnContainer)) ||
        (!event.shiftKey &&
          (document.activeElement === last ||
            focusIsOutsideContainer ||
            focusIsOnContainer))
      ) {
        event.preventDefault()
        const focusTarget = event.shiftKey ? last : first
        focusTarget.focus()
      }
    }
    const onFocusIn = (event: FocusEvent) => {
      if (
        !(event.target instanceof Node) ||
        container.contains(event.target) ||
        isInLayerAbove(event.target, container)
      ) {
        return
      }
      const firstFocusableElement = getFocusableElements()[0]
      const focusTarget = firstFocusableElement ?? container
      focusTarget.focus()
    }

    const firstFocusableElement = getFocusableElements()[0]
    const initialFocusTarget =
      initialFocusRef?.current ?? firstFocusableElement ?? container
    initialFocusTarget.focus()
    document.addEventListener('keydown', onKeyDown)
    document.addEventListener('focusin', onFocusIn)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      document.removeEventListener('focusin', onFocusIn)
      if (
        previouslyFocused instanceof HTMLElement &&
        previouslyFocused.isConnected
      ) {
        previouslyFocused.focus()
      }
    }
  }, [containerRef, initialFocusRef, isActive])
}
