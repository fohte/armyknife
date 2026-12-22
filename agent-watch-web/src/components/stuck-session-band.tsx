import '#components/stuck-session-band.css'

import { Button } from '@fohte/ui/button'
import { SquareTerminal } from 'lucide-react'
import type { ReactNode } from 'react'

import { formatSessionLocalTime } from '#components/format-session-time'

type StuckSessionBandProps = {
  startedAt: string | undefined
  startKind: 'resumed' | 'sent'
  isMobile: boolean
  canOpenInTerminal: boolean
  paneVisible: boolean
  retryPending?: boolean
  pane: ReactNode
  onTogglePane: () => void
  onOpenInTerminal: () => void
  onRetry: () => void
  onClose: () => void
}

export function StuckSessionBand({
  startedAt,
  startKind,
  isMobile,
  canOpenInTerminal,
  paneVisible,
  retryPending = false,
  pane,
  onTogglePane,
  onOpenInTerminal,
  onRetry,
  onClose,
}: StuckSessionBandProps) {
  const startedTime = formatSessionLocalTime(startedAt)

  return (
    <section className="stuck-session-band" role="status">
      <div className="stuck-session-band-summary">
        <span className="stuck-session-band-marker" aria-hidden="true" />
        <div className="stuck-session-band-copy">
          <strong>Session hasn&apos;t started</strong>
          <span className="stuck-session-band-detail">
            {startKind === 'sent' ? 'Sent' : 'Resumed'} at {startedTime ?? '—'}{' '}
            · no reply after 20 s
          </span>
        </div>
      </div>
      {paneVisible ? (
        <div className="stuck-session-band-pane">{pane}</div>
      ) : null}
      <div className="stuck-session-band-actions">
        <Button
          className="stuck-session-band-pane-toggle"
          type="button"
          variant={paneVisible ? 'outline' : 'solid'}
          aria-expanded={paneVisible}
          onClick={onTogglePane}
        >
          {paneVisible ? 'Hide pane' : 'Show pane'}
        </Button>
        {isMobile || !canOpenInTerminal ? null : (
          <Button
            className="stuck-session-band-terminal"
            type="button"
            variant="outline"
            size="icon"
            aria-label="Open in terminal"
            title="Open in terminal"
            onClick={onOpenInTerminal}
          >
            <SquareTerminal aria-hidden="true" />
          </Button>
        )}
        <Button
          className="stuck-session-band-retry"
          type="button"
          variant="outline"
          disabled={retryPending}
          onClick={onRetry}
        >
          Retry
        </Button>
        <Button
          className="stuck-session-band-close"
          type="button"
          variant="outline"
          onClick={onClose}
        >
          Close session
        </Button>
      </div>
    </section>
  )
}
