import '#components/new-session.css'

import { useLayoutEffect, useRef } from 'react'
import { flushSync } from 'react-dom'

import { FileDropIndicator } from '#components/file-drop-indicator'
import { NewSessionPanel } from '#components/new-session-panel'
import { useFileDrop } from '#components/use-file-drop'
import { useFocusTrap } from '#components/use-focus-trap'
import type { LaunchSessionRequest } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'

type NewSessionPickerProps = {
  state: NewSessionState
  isMobile?: boolean
  launchPending?: boolean
  fileDropActive?: boolean
  now?: Date
  onOpenForm: () => void
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
}

export function NewSessionPicker({
  state,
  isMobile = false,
  launchPending = false,
  fileDropActive = false,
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

  const { isFileDragActive, ...fileDropHandlers } = useFileDrop(
    state.addAttachments,
    !isMobile && !launchPending && !state.isPreparingLaunch,
  )

  // iOS shows the keyboard only for focus moved while the tap is handled.
  const openForm = () => {
    flushSync(onOpenForm)
    document
      .querySelector<HTMLTextAreaElement>('.new-session-view textarea')
      ?.focus()
  }

  return (
    // The handlers are on the overlay so that a drop anywhere on screen counts.
    <div
      className="new-session-picker-overlay"
      onMouseDown={onClose}
      {...fileDropHandlers}
    >
      <div
        aria-label="New session"
        aria-modal="true"
        className={`new-session-picker${isMobile ? ' is-mobile' : ''}${state.selectedDirectory === null ? ' is-choosing' : ' is-writing'}`}
        ref={dialogRef}
        role="dialog"
      >
        {fileDropActive || isFileDragActive ? (
          <FileDropIndicator
            className="new-session-drop-target"
            label="Drop images to attach to the first message"
            variant="conversation"
          />
        ) : null}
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
