import '#components/pane-snapshot.css'

import { Button } from '@fohte/ui/button'
import { RefreshCw } from 'lucide-react'

export type PaneSnapshotData = {
  content: string
  capturedAt: string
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
  const updatedTime = formatSnapshotTime(snapshot?.capturedAt)

  return (
    <section className="stuck-pane-snapshot" aria-label="Session pane">
      <header className="stuck-pane-snapshot-header">
        <span>Pane</span>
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

function formatSnapshotTime(value: string | undefined) {
  if (value === undefined) return null
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return null
  return new Intl.DateTimeFormat(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(date)
}
