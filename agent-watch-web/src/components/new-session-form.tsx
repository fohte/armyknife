import '#components/new-session.css'

import { ChevronLeft } from 'lucide-react'
import { type ReactNode, useLayoutEffect, useRef } from 'react'

import { FileDropIndicator } from '#components/file-drop-indicator'
import { NewSessionPanel } from '#components/new-session-panel'
import { NewSessionStarting } from '#components/new-session-starting'
import { useFileDrop } from '#components/use-file-drop'
import type { LaunchSessionRequest } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'
import type { PendingLaunchView } from '#use-session-launch'

type NewSessionFormProps = {
  state: NewSessionState
  isMobile?: boolean
  pendingLaunch?: PendingLaunchView | null
  fileDropActive?: boolean
  now?: Date
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
  mobileUpdateNotice?: ReactNode
}

export function NewSessionForm({
  state,
  isMobile = false,
  pendingLaunch = null,
  fileDropActive = false,
  now,
  onClose,
  onStart,
  mobileUpdateNotice,
}: NewSessionFormProps) {
  const hadPendingLaunch = useRef(false)
  const viewRef = useRef<HTMLElement>(null)
  const launchPending = pendingLaunch !== null
  const { isFileDragActive, ...fileDropHandlers } = useFileDrop(
    state.addAttachments,
    !isMobile && pendingLaunch === null && !state.isPreparingLaunch,
  )

  useLayoutEffect(() => {
    if (launchPending) {
      hadPendingLaunch.current = true
      return
    }
    if (hadPendingLaunch.current && state.launchError !== null) {
      viewRef.current?.querySelector<HTMLTextAreaElement>('textarea')?.focus()
    }
    hadPendingLaunch.current = false
  }, [launchPending, state.launchError])

  return (
    <section
      aria-label="New session"
      className="new-session-view"
      data-mobile={isMobile ? 'true' : undefined}
      {...fileDropHandlers}
      onKeyDown={(event) => {
        if (launchPending && event.key === 'Escape') {
          event.preventDefault()
          onClose()
        }
      }}
      ref={viewRef}
    >
      {fileDropActive || isFileDragActive ? (
        <FileDropIndicator
          className="new-session-drop-target"
          label="Drop images to attach to the first message"
          variant="conversation"
        />
      ) : null}
      <header className="new-session-header">
        {isMobile ? (
          <button
            aria-label="Back to Inbox"
            className="new-session-back"
            onClick={onClose}
            type="button"
          >
            <ChevronLeft aria-hidden="true" size={22} />
          </button>
        ) : null}
        <h1>New session</h1>
      </header>
      {isMobile ? mobileUpdateNotice : null}
      {pendingLaunch === null ? (
        <NewSessionPanel
          place="pane"
          state={state}
          isMobile={isMobile}
          autoFocus={!isMobile}
          {...(now === undefined ? {} : { now })}
          onClose={onClose}
          onStart={onStart}
        />
      ) : (
        <NewSessionStarting
          isMobile={isMobile}
          pendingLaunch={pendingLaunch}
          {...(now === undefined ? {} : { now })}
        />
      )}
    </section>
  )
}
