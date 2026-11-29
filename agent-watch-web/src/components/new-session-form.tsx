import '#components/new-session.css'

import { ChevronLeft } from 'lucide-react'
import { type ReactNode, useLayoutEffect, useRef } from 'react'

import { NewSessionPanel } from '#components/new-session-panel'
import { NewSessionStarting } from '#components/new-session-starting'
import type { LaunchSessionRequest } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'
import type { PendingLaunchView } from '#use-session-launch'

type NewSessionFormProps = {
  state: NewSessionState
  isMobile?: boolean
  pendingLaunch?: PendingLaunchView | null
  now?: Date
  onClose: () => void
  onStart: (request: LaunchSessionRequest) => void
  mobileUpdateNotice?: ReactNode
}

export function NewSessionForm({
  state,
  isMobile = false,
  pendingLaunch = null,
  now,
  onClose,
  onStart,
  mobileUpdateNotice,
}: NewSessionFormProps) {
  const hadPendingLaunch = useRef(false)
  const viewRef = useRef<HTMLElement>(null)
  const launchPending = pendingLaunch !== null

  useLayoutEffect(() => {
    if (launchPending) {
      hadPendingLaunch.current = true
      return
    }
    if (hadPendingLaunch.current && state.error !== null) {
      viewRef.current?.querySelector<HTMLTextAreaElement>('textarea')?.focus()
    }
    hadPendingLaunch.current = false
  }, [launchPending, state.error])

  return (
    <section
      aria-label="New session"
      className="new-session-view"
      data-mobile={isMobile ? 'true' : undefined}
      onKeyDown={(event) => {
        if (launchPending && event.key === 'Escape') {
          event.preventDefault()
          onClose()
        }
      }}
      ref={viewRef}
    >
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
