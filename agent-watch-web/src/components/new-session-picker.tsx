import '#components/new-session.css'

import { useLayoutEffect, useRef } from 'react'
import { flushSync } from 'react-dom'

import { NewSessionPanel } from '#components/new-session-panel'
import { useFocusTrap } from '#components/use-focus-trap'
import type { LaunchSessionRequest } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'

type NewSessionPickerProps = {
  state: NewSessionState
  isMobile?: boolean
  launchPending?: boolean
  now?: Date
  onOpenForm: () => void
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
}

export function NewSessionPicker({
  state,
  isMobile = false,
  launchPending = false,
  now,
  onOpenForm,
  onClose,
  onStart,
}: NewSessionPickerProps) {
  const dialogRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLElement | null>(null)
  // Without this the trap moves focus from the input to the first control.
  useLayoutEffect(() => {
    inputRef.current =
      dialogRef.current?.querySelector<HTMLElement>(
        'input[role="combobox"], textarea',
      ) ?? null
  }, [])
  useFocusTrap({
    containerRef: dialogRef,
    initialFocusRef: inputRef,
    // Mobile focuses nothing on open.
    isActive: !isMobile,
  })

  // iOS shows the keyboard only for focus moved while the tap is handled.
  const openForm = () => {
    flushSync(onOpenForm)
    document
      .querySelector<HTMLTextAreaElement>('.new-session-view textarea')
      ?.focus()
  }

  return (
    <div className="new-session-picker-overlay" onMouseDown={onClose}>
      <div
        aria-label="New session"
        aria-modal="true"
        className={`new-session-picker${isMobile ? ' is-mobile' : ''}${state.selectedDirectory === null ? ' is-choosing' : ' is-writing'}`}
        ref={dialogRef}
        role="dialog"
      >
        <NewSessionPanel
          isMobile={isMobile}
          launchPending={launchPending}
          {...(now === undefined ? {} : { now })}
          onClose={onClose}
          onOpenForm={openForm}
          onStart={onStart}
          place="palette"
          state={state}
        />
      </div>
    </div>
  )
}
