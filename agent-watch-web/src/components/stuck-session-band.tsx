import '#components/stuck-session-band.css'

import { Button } from '@fohte/ui/button'
import { ExternalLink } from 'lucide-react'
import type { ReactNode } from 'react'

type StuckSessionBandProps = {
  startedAt: string | undefined
  startKind: 'resumed' | 'sent'
  isMobile: boolean
  canOpenInTerminal: boolean
  paneVisible: boolean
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
  pane,
  onTogglePane,
  onOpenInTerminal,
  onRetry,
  onClose,
}: StuckSessionBandProps) {
  const startedTime = formatStartedTime(startedAt)

  return (
    <section className="stuck-session-band" role="status">
      <div className="stuck-session-band-copy">
        <strong>Session hasn&apos;t started</strong>
        <span>
          {startKind === 'sent' ? 'Sent' : 'Resumed'} at {startedTime ?? '—'} ·
          no reply after 20 s
        </span>
      </div>
      <div className="stuck-session-band-actions">
        <Button type="button" onClick={onTogglePane}>
          {paneVisible ? 'Hide pane' : 'Show pane'}
        </Button>
        {isMobile || !canOpenInTerminal ? null : (
          <Button type="button" onClick={onOpenInTerminal}>
            <ExternalLink aria-hidden="true" />
            Open in terminal
          </Button>
        )}
        <Button type="button" onClick={onRetry}>
          Retry
        </Button>
        <Button type="button" onClick={onClose}>
          Close session
        </Button>
      </div>
      {paneVisible ? pane : null}
    </section>
  )
}

function formatStartedTime(value: string | undefined) {
  if (value === undefined) return null
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return null
  return new Intl.DateTimeFormat(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(date)
}
