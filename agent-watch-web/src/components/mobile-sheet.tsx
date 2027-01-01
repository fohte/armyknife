import '#components/mobile-sheet.css'

import { type ReactNode, type RefObject, useEffect, useRef } from 'react'
import { createPortal } from 'react-dom'

import { isImeKey } from '#components/compose-keys'
import { useFocusTrap } from '#components/use-focus-trap'

type MobileSheetProps = {
  label: string
  children: ReactNode
  onClose: () => void
  className?: string | undefined
  initialFocusRef?: RefObject<HTMLElement | null> | undefined
  focusContainer?: boolean | undefined
  presentation?: 'bottom' | 'fullscreen' | undefined
  canDismiss?: boolean | undefined
  // The element to portal into, or true for the body.
  portal?: boolean | Element | undefined
  stopPropagation?: boolean | undefined
}

export function MobileSheet({
  label,
  children,
  onClose,
  className,
  initialFocusRef,
  focusContainer = false,
  presentation = 'bottom',
  canDismiss = true,
  portal = false,
  stopPropagation = false,
}: MobileSheetProps) {
  const overlayRef = useRef<HTMLDivElement>(null)
  const sheetRef = useRef<HTMLElement>(null)
  useFocusTrap({
    containerRef: sheetRef,
    isActive: true,
    ...(focusContainer
      ? { initialFocusRef: sheetRef }
      : initialFocusRef === undefined
        ? {}
        : { initialFocusRef }),
  })
  useEffect(() => {
    if (!canDismiss) return

    // A sheet opened from this one, a dialog such as the full view of a file,
    // the toasts, and the worktree path popup are outside this one's DOM.
    const isInAnotherLayer = (target: EventTarget | null) => {
      const layer =
        target instanceof Element
          ? target.closest(
              'dialog, .mobile-sheet-overlay, .async-action-toast-stack, .async-action-activity-backdrop, .conversation-worktree-path-positioner',
            )
          : null
      return layer !== null && !layer.contains(overlayRef.current)
    }

    const handlePointerDown = (event: PointerEvent) => {
      const overlay = overlayRef.current
      if (
        event.target instanceof Node &&
        overlay !== null &&
        !overlay.contains(event.target) &&
        !isInAnotherLayer(event.target)
      ) {
        onClose()
      }
    }

    const handleKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        event.defaultPrevented ||
        isImeKey(event) ||
        isInAnotherLayer(event.target)
      ) {
        return
      }
      event.preventDefault()
      onClose()
    }

    document.addEventListener('pointerdown', handlePointerDown, true)
    window.addEventListener('keydown', handleKeyDown)
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown, true)
      window.removeEventListener('keydown', handleKeyDown)
    }
  }, [canDismiss, onClose])

  const sheet = (
    <div
      className="mobile-sheet-overlay"
      data-presentation={presentation}
      ref={overlayRef}
      onClick={(event) => {
        if (stopPropagation) event.stopPropagation()
        if (canDismiss && event.target === event.currentTarget) onClose()
      }}
      onContextMenu={(event) => {
        if (stopPropagation) event.stopPropagation()
      }}
      onPointerCancel={(event) => {
        if (stopPropagation) event.stopPropagation()
      }}
      onPointerDown={(event) => {
        if (stopPropagation) event.stopPropagation()
      }}
      onPointerMove={(event) => {
        if (stopPropagation) event.stopPropagation()
      }}
      onPointerUp={(event) => {
        if (stopPropagation) event.stopPropagation()
      }}
    >
      <section
        aria-label={label}
        aria-modal="true"
        className={`mobile-sheet mobile-sheet--${presentation}${className === undefined ? '' : ` ${className}`}`}
        ref={sheetRef}
        role="dialog"
        tabIndex={-1}
      >
        {children}
      </section>
    </div>
  )

  return portal !== false && typeof document !== 'undefined'
    ? createPortal(sheet, portal === true ? document.body : portal)
    : sheet
}
