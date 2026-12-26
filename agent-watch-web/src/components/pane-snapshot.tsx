import '#components/pane-snapshot.css'

import { Button } from '@fohte/ui/button'
import { RefreshCw, SquareTerminal } from 'lucide-react'

import { formatSessionLocalTime } from '#components/format-session-time'

export type PaneSnapshotData = {
  content: string
  capturedAt: string
  location?: string
}

type PaneSnapshotProps = {
  snapshot: PaneSnapshotData | null
  loading: boolean
  error: string | null
  isMobile: boolean
  onRefresh: () => void
}

export function PaneSnapshot({
  snapshot,
  loading,
  error,
  isMobile,
  onRefresh,
}: PaneSnapshotProps) {
  const updatedTime = formatSessionLocalTime(snapshot?.capturedAt, true)

  const location = snapshot?.location ?? ''
  // tmux replaces `:` in session names, so the last one starts `:<window>.<pane>`.
  const separator = location.lastIndexOf(':')

  return (
    <section className="stuck-pane-snapshot" aria-label="Session pane">
      <header className="stuck-pane-snapshot-header">
        <SquareTerminal aria-hidden="true" />
        <span>Pane</span>
        <span className="stuck-pane-snapshot-target">
          <span className="stuck-pane-snapshot-session">
            {location.slice(0, separator)}
          </span>
          <span className="stuck-pane-snapshot-window">
            {location.slice(separator)}
          </span>
        </span>
        {updatedTime === null ? null : (
          <time
            className="stuck-pane-snapshot-updated"
            dateTime={snapshot?.capturedAt}
          >
            {isMobile ? updatedTime : `Updated ${updatedTime}`}
          </time>
        )}
        <Button
          className="stuck-pane-snapshot-refresh"
          type="button"
          disabled={loading}
          onClick={onRefresh}
        >
          <RefreshCw aria-hidden="true" />
          {loading ? 'Refreshing…' : 'Refresh'}
        </Button>
      </header>
      {error === null ? null : (
        <p className="stuck-pane-snapshot-error" role="alert">
          {error}
        </p>
      )}
      {snapshot === null ? (
        loading && error === null ? (
          <p className="stuck-pane-snapshot-placeholder" role="status">
            Loading pane…
          </p>
        ) : null
      ) : (
        <pre className="stuck-pane-snapshot-content">{snapshot.content}</pre>
      )}
    </section>
  )
}
