import { Button } from '@fohte/ui/button'
import type { ReactNode } from 'react'

import { EndedSessionBanner } from '#components/ended-session-banner'
import { StuckSessionBand } from '#components/stuck-session-band'

type ConversationLifecycleBandProps = {
  endedAt: string | undefined
  startup: 'pending' | 'stuck' | undefined
  startupAt: string | undefined
  startKind: 'resumed' | 'sent'
  isEnded: boolean
  restartWhenIdle?: boolean
  isResuming: boolean
  canResume: boolean
  resumeDisabledReason?: 'noTmux' | 'workingDirectoryMissing' | undefined
  isMobile: boolean
  canOpenInTerminal: boolean
  paneVisible: boolean
  retryPending?: boolean
  pane: ReactNode
  onResume: () => void
  onCancelRestart: () => void
  onTogglePane: () => void
  onOpenInTerminal: () => void
  onRetry: () => void
  onClose: () => void
}

export function ConversationLifecycleBand({
  endedAt,
  startup,
  startupAt,
  startKind,
  isEnded,
  restartWhenIdle = false,
  isResuming,
  canResume,
  resumeDisabledReason,
  isMobile,
  canOpenInTerminal,
  paneVisible,
  retryPending = false,
  pane,
  onResume,
  onCancelRestart,
  onTogglePane,
  onOpenInTerminal,
  onRetry,
  onClose,
}: ConversationLifecycleBandProps) {
  if (restartWhenIdle) {
    return (
      <div
        className="conversation-ended conversation-restart-pending"
        role="status"
      >
        <span className="conversation-ended-dot" aria-hidden="true" />
        <span className="conversation-ended-copy">
          <span className="conversation-ended-title">Restarts when idle</span>
          <span className="conversation-ended-hint">
            After this turn, background tasks, and subagents finish. Pending
            permission requests must also be resolved.
          </span>
        </span>
        <Button
          className="conversation-restart-cancel"
          type="button"
          variant="outline"
          onClick={onCancelRestart}
        >
          Cancel restart
        </Button>
      </div>
    )
  }

  if (startup === 'stuck') {
    return (
      <StuckSessionBand
        startedAt={startupAt}
        startKind={startKind}
        isMobile={isMobile}
        canOpenInTerminal={canOpenInTerminal}
        paneVisible={paneVisible}
        retryPending={retryPending}
        pane={pane}
        onTogglePane={onTogglePane}
        onOpenInTerminal={onOpenInTerminal}
        onRetry={onRetry}
        onClose={onClose}
      />
    )
  }

  if (startup === 'pending' && !isEnded) {
    return (
      <div className="conversation-startup-pending" role="status">
        Resuming…
      </div>
    )
  }

  if (startup === 'pending' || isEnded) {
    return (
      <EndedSessionBanner
        endedAt={endedAt}
        isMobile={isMobile}
        isResuming={isResuming || startup === 'pending'}
        canResume={canResume}
        resumeDisabledReason={resumeDisabledReason}
        onResume={onResume}
      />
    )
  }

  return null
}
