import '#components/session-info-column.css'
import '#components/session-info.css'
import '#components/session-pull-requests.css'
import '#components/session-row.css'

import {
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'

import type { SessionInfoDotGroup } from '#components/session-info-dot-groups'

// The desktop session info: a column of dots that lays the full column over the
// conversation while the pointer or the focus is in it.
export function SessionInfoColumn({
  groups,
  open,
  confirming = false,
  onToggle,
  children,
}: {
  groups: readonly SessionInfoDotGroup[]
  // Held open by the focus, from a press or ⌘.
  open: boolean
  // A confirmation is open, which keeps a shown column in place.
  confirming?: boolean
  onToggle: () => void
  children: ReactNode
}) {
  const rootRef = useRef<HTMLDivElement>(null)
  const overlayRef = useRef<HTMLDivElement>(null)
  const returnFocusRef = useRef<HTMLElement | null>(null)
  const pointerInsideRef = useRef(false)
  // Set by ⌘. and Escape, so a pointer left resting here does not reopen it.
  const dismissedRef = useRef(false)
  const [hovered, setHovered] = useState(false)
  // Keeps the column mounted for one commit after `open` turns off, so the
  // focus inside it can still be read.
  const [pinned, setPinned] = useState(open)
  const [held, setHeld] = useState(false)
  const nextHeld = confirming && (held || open || pinned || hovered)
  if (nextHeld !== held) setHeld(nextHeld)
  const visible = open || pinned || hovered || held

  const latestRef = useRef({ open, confirming })
  latestRef.current = { open, confirming }
  const setOpen = (next: boolean) => {
    if (latestRef.current.open === next) return
    latestRef.current.open = next
    onToggle()
  }
  const focusColumn = () => {
    overlayRef.current
      ?.querySelector<HTMLElement>('.session-info')
      ?.focus({ preventScroll: true })
  }
  // Call in a later task than the blur or press: the new focus is unknown until
  // then.
  const closeIfFocusLeft = (blurred: Element | null) => {
    const overlay = overlayRef.current
    if (
      overlay === null ||
      latestRef.current.confirming ||
      overlay.contains(document.activeElement)
    ) {
      return
    }
    // A pressed button that went away or got disabled did not leave the column.
    if (
      blurred !== null &&
      document.activeElement === document.body &&
      (!blurred.isConnected || blurred.matches(':disabled'))
    ) {
      focusColumn()
      return
    }
    setOpen(false)
  }
  const closeRef = useRef(closeIfFocusLeft)
  closeRef.current = closeIfFocusLeft
  const setOpenRef = useRef(setOpen)
  setOpenRef.current = setOpen

  // Native listeners: the pull request rows are a portal from the header, so
  // React would send their focus events there. Declared before the effect that
  // focuses the column, which these have to see.
  useLayoutEffect(() => {
    const overlay = overlayRef.current
    if (overlay === null) return
    let lastFocused: Element | null = null
    const onFocusIn = (event: FocusEvent) => {
      if (event.target instanceof Element) lastFocused = event.target
      const from = event.relatedTarget
      if (from instanceof HTMLElement && !overlay.contains(from)) {
        returnFocusRef.current = from
      }
      setOpenRef.current(true)
    }
    const onFocusOut = (event: FocusEvent) => {
      const blurred = event.target instanceof Element ? event.target : null
      window.setTimeout(() => {
        closeRef.current(blurred)
      })
    }
    // WebKit fires no focusout for a removed element.
    const observer = new MutationObserver(() => {
      if (latestRef.current.open && lastFocused?.isConnected === false) {
        closeRef.current(lastFocused)
      }
    })
    observer.observe(overlay, { childList: true, subtree: true })
    overlay.addEventListener('focusin', onFocusIn)
    overlay.addEventListener('focusout', onFocusOut)
    return () => {
      observer.disconnect()
      overlay.removeEventListener('focusin', onFocusIn)
      overlay.removeEventListener('focusout', onFocusOut)
    }
  }, [visible])

  useLayoutEffect(() => {
    const overlay = overlayRef.current
    if (open) {
      dismissedRef.current = false
      setPinned(true)
      if (overlay?.contains(document.activeElement) !== true) focusColumn()
      // A hidden column, as behind a full screen web UI, takes no focus. Left
      // open, it would show up later with neither the pointer nor the focus.
      if (overlay?.contains(document.activeElement) !== true) {
        setOpenRef.current(false)
      }
      return
    }
    const focused = document.activeElement
    // Still focused inside means ⌘. or Escape closed it.
    if (focused instanceof HTMLElement && overlay?.contains(focused) === true) {
      dismissedRef.current = pointerInsideRef.current
      setHovered(false)
      const previous = returnFocusRef.current
      if (previous?.isConnected === true) {
        previous.focus({ preventScroll: true })
      } else {
        focused.blur()
      }
    }
    returnFocusRef.current = null
    setPinned(false)
  }, [open])

  // A closing confirmation drops the focus to the body.
  useEffect(() => {
    if (
      !confirming &&
      latestRef.current.open &&
      document.activeElement === document.body
    ) {
      focusColumn()
    }
  }, [confirming])

  useEffect(() => {
    const isOutside = (target: EventTarget | null) =>
      target instanceof Node && rootRef.current?.contains(target) === false
    // The column can vanish under the pointer, which then fires no leave.
    const onPointerOver = (event: PointerEvent) => {
      if (!isOutside(event.target)) return
      pointerInsideRef.current = false
      dismissedRef.current = false
      setHovered(false)
    }
    // Closes even when no focusout told that the focus left.
    const onPointerDown = (event: PointerEvent) => {
      if (!isOutside(event.target)) return
      window.setTimeout(() => {
        closeRef.current(null)
      })
    }
    // On the document, so handlers inside the column can claim Escape first.
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        event.defaultPrevented ||
        !(event.target instanceof Node) ||
        overlayRef.current?.contains(event.target) !== true
      ) {
        return
      }
      event.preventDefault()
      event.stopPropagation()
      setOpenRef.current(false)
    }
    // Native for the portal again: React counts entering a pull request row as
    // leaving the column.
    const onPointerEnter = (event: PointerEvent) => {
      if (event.pointerType === 'touch') return
      pointerInsideRef.current = true
      if (!dismissedRef.current) setHovered(true)
    }
    const onPointerLeave = (event: PointerEvent) => {
      if (event.pointerType === 'touch') return
      pointerInsideRef.current = false
      dismissedRef.current = false
      setHovered(false)
    }
    const root = rootRef.current
    root?.addEventListener('pointerenter', onPointerEnter)
    root?.addEventListener('pointerleave', onPointerLeave)
    document.addEventListener('pointerover', onPointerOver)
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      root?.removeEventListener('pointerenter', onPointerEnter)
      root?.removeEventListener('pointerleave', onPointerLeave)
      document.removeEventListener('pointerover', onPointerOver)
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [])

  return (
    <div ref={rootRef} className="session-info-column">
      <button
        type="button"
        className="session-info-dots"
        aria-label="Session info"
        aria-haspopup="dialog"
        aria-expanded={visible}
        aria-keyshortcuts="Meta+."
        onClick={() => {
          setOpen(true)
        }}
      >
        {groups.map((group) => (
          <span
            key={group.name}
            className="session-info-dot-group"
            role="img"
            aria-label={`${group.name} ${String(group.dots.length)}`}
          >
            {group.dots.map((dot) => (
              <span
                key={dot.key}
                className={`session-info-dot ${dot.className}`}
                aria-hidden="true"
              />
            ))}
          </span>
        ))}
      </button>
      {visible ? (
        <div ref={overlayRef} className="session-info-overlay">
          {children}
        </div>
      ) : null}
    </div>
  )
}
