import '#components/wait-condition-select.css'

import { Check, ChevronDown } from 'lucide-react'
import { useLayoutEffect, useRef, useState } from 'react'

import { useDismissableLayer } from '#components/use-dismissable-layer'
import type { PullRequestCondition } from '#types'

const CONDITIONS: readonly PullRequestCondition[] = ['merged', 'approved']

export function WaitConditionSelect({
  subject,
  condition,
  defaultOpen = false,
  onChange,
  onEscape,
}: {
  subject: string
  condition: PullRequestCondition
  defaultOpen?: boolean
  onChange?: ((condition: PullRequestCondition) => void) | undefined
  onEscape?: (() => void) | undefined
}) {
  const [open, setOpen] = useState(defaultOpen)
  const containerRef = useRef<HTMLSpanElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const menuRef = useRef<HTMLSpanElement>(null)
  useDismissableLayer(open, setOpen, [containerRef])
  useLayoutEffect(() => {
    if (!open) return
    const menu = menuRef.current
    if (menu === null) return
    // The dialog clips what overflows it, and focusing an option out there
    // would scroll the whole dialog sideways.
    const dialog = menu.closest('[role="dialog"]')
    if (dialog !== null) {
      const overflow =
        menu.getBoundingClientRect().right -
        (dialog.getBoundingClientRect().left +
          dialog.clientLeft +
          dialog.clientWidth)
      if (overflow > 0) menu.style.left = `${String(-overflow)}px`
    }
    menu.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus()
  }, [open])

  return (
    <span
      className="wait-condition"
      ref={containerRef}
      // Safari does not focus a clicked button, so without this a click would
      // blur the menu and close it before the click lands.
      onMouseDown={(event) => {
        event.preventDefault()
      }}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false)
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return
        if (event.key === 'Escape') {
          event.preventDefault()
          // The dialog around this closes on Escape.
          event.stopPropagation()
          setOpen(false)
          onEscape?.()
          return
        }
        if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
        const items = Array.from(
          menuRef.current?.querySelectorAll('button') ?? [],
        )
        const current = items.findIndex((item) => item === event.target)
        if (current < 0) return
        event.preventDefault()
        const step = event.key === 'ArrowDown' ? 1 : -1
        items[(current + step + items.length) % items.length]?.focus()
      }}
    >
      <button
        aria-expanded={open}
        aria-haspopup="menu"
        aria-label={`Wait until ${subject} is ${condition}`}
        className="wait-condition-trigger"
        ref={triggerRef}
        type="button"
        onClick={() => {
          // Closing unmounts the focused option, which would drop the focus out
          // of the dialog and its key handling.
          triggerRef.current?.focus()
          setOpen(!open)
        }}
      >
        {condition}
        <ChevronDown aria-hidden="true" />
      </button>
      {open ? (
        <span
          aria-label={`Wait until ${subject} is`}
          className="wait-condition-menu"
          ref={menuRef}
          role="menu"
        >
          {CONDITIONS.map((value) => (
            <button
              aria-checked={value === condition}
              className="wait-condition-option"
              key={value}
              role="menuitemradio"
              type="button"
              onClick={() => {
                onChange?.(value)
                triggerRef.current?.focus()
                setOpen(false)
              }}
            >
              <span aria-hidden="true">
                {value === condition ? <Check /> : null}
              </span>
              {value}
            </button>
          ))}
        </span>
      ) : null}
    </span>
  )
}
