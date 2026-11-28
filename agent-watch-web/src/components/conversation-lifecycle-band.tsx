import type { ReactNode } from 'react'

import { EndedSessionBanner } from '#components/ended-session-banner'
import { StuckSessionBand } from '#components/stuck-session-band'

type ConversationLifecycleBandProps = {
  endedAt: string | undefined
  startup: 'pending' | 'stuck' | undefined
  startupAt: string | undefined
  startKind: 'resumed' | 'sent'
  isEnded: boolean
  isResuming: boolean
  canResume: boolean
  resumeDisabledReason?: 'noTmux' | 'workingDirectoryMissing' | undefined
  isMobile: boolean
  canOpenInTerminal: boolean
  paneVisible: boolean
  retryPending?: boolean
  pane: ReactNode
  onResume: () => void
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
  isResuming,
  canResume,
  resumeDisabledReason,
  isMobile,
  canOpenInTerminal,
  paneVisible,
  retryPending = false,
  pane,
  onResume,
  onTogglePane,
  onOpenInTerminal,
  onRetry,
  onClose,
}: ConversationLifecycleBandProps) {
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
