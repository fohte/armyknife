import '#components/new-session.css'

import { ChevronLeft } from 'lucide-react'
import type { ReactNode } from 'react'

import { NewSessionPanel } from '#components/new-session-panel'
import { NewSessionStarting } from '#components/new-session-starting'
import { useNewSessionFileDrop } from '#components/use-new-session-file-drop'
import type { LaunchSessionRequest } from '#new-session-api'
import type { Session } from '#types'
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
  sessions?: readonly Session[]
  onOpenSession?: (id: string) => void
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
  sessions = [],
  onOpenSession = () => undefined,
}: NewSessionFormProps) {
  const launchPending = pendingLaunch !== null
  const { dropIndicator, fileDropHandlers } = useNewSessionFileDrop(state, {
    isMobile,
    launchPending,
    fileDropActive,
  })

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
    >
      {dropIndicator}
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
          sessions={sessions}
          onOpenSession={onOpenSession}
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
