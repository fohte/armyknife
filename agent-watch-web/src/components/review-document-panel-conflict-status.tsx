import '#components/review-document-conflict.css'

type ReviewDocumentPanelConflictStatusProps = {
  conflict: 'none' | 'synced' | 'band' | 'compare' | 'reedit'
  syncedAt: string | null
  conflictUpdatedAt: string | null
  newerVersionAvailable: boolean
  refreshError: string | null
  onCompare: () => void
}

export function ReviewDocumentPanelConflictStatus({
  conflict,
  syncedAt,
  conflictUpdatedAt,
  newerVersionAvailable,
  refreshError,
  onCompare,
}: ReviewDocumentPanelConflictStatusProps) {
  return (
    <>
      {conflict === 'synced' && syncedAt !== null ? (
        <p className="review-document-synced" role="status">
          Updated to the agent&apos;s latest · {formatConflictTime(syncedAt)}
        </p>
      ) : null}
      {conflict === 'band' ||
      (conflict === 'reedit' && newerVersionAvailable) ? (
        <div className="review-document-conflict-band" role="status">
          <span>
            <i
              className="review-document-conflict-dot review-document-conflict-dot--latest"
              aria-hidden="true"
            />
            Updated by the agent
            {conflictUpdatedAt === null
              ? ''
              : ` at ${formatConflictTime(conflictUpdatedAt)}`}{' '}
            · your edits are kept
          </span>
          <button type="button" onClick={onCompare}>
            Compare
          </button>
        </div>
      ) : null}
      {refreshError === null || conflict === 'compare' ? null : (
        <p className="review-document-refresh-error" role="status">
          Could not check for a newer draft: {refreshError}
        </p>
      )}
    </>
  )
}

function formatConflictTime(value: string) {
  const date = new Date(value)
  return Number.isNaN(date.getTime())
    ? value
    : date.toLocaleTimeString([], {
        hour: '2-digit',
        minute: '2-digit',
        hourCycle: 'h23',
      })
}
