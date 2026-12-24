import { type RefObject, useEffect } from 'react'

const FOCUSABLE_SELECTOR =
  'a[href], button, input, select, textarea, iframe, [tabindex]'

// Containers of the active traps, the one activated last at the end. Only that
// one acts, so that a dialog opened over another does not fight it for focus.
const activeContainers: HTMLElement[] = []

type UseFocusTrapOptions<T extends HTMLElement> = {
  containerRef: RefObject<T | null>
  initialFocusRef?: RefObject<HTMLElement | null>
  isActive: boolean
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
    // Before the initial focus, so that the trap underneath lets it happen.
    activeContainers.push(container)
    // A modal dialog, such as the full view of a file, makes what is outside it
    // inert without being a trap. The Activity dialog is marked, as it covers
    // every trap without being one either.
    const isOnTop = () =>
      activeContainers.at(-1) === container &&
      [
        ...document.querySelectorAll('dialog:modal, [data-covers-focus-traps]'),
      ].every((dialog) => dialog.contains(container))
    const getFocusableElements = () =>
      Array.from(
        container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
      ).filter(
        (element) =>
          // Tab skips these, so they must not count as an end of the loop. A
          // disabled button can still carry a tabindex.
          !element.matches(':disabled') &&
          element.getAttribute('tabindex') !== '-1' &&
          element.getClientRects().length > 0,
      )
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Tab' || !isOnTop()) return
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
        !isOnTop() ||
        !(event.target instanceof Node) ||
        container.contains(event.target)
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
      activeContainers.splice(activeContainers.indexOf(container), 1)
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
