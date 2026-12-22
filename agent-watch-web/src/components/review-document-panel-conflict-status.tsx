import '#components/review-document-conflict.css'

import { RotateCw } from 'lucide-react'

import { formatSessionLocalTime } from '#components/format-session-time'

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
          <RotateCw aria-hidden="true" size={12} strokeWidth={2.25} />
          Updated to the agent&apos;s latest ·{' '}
          {formatSessionLocalTime(syncedAt) ?? syncedAt}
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
              : ` at ${formatSessionLocalTime(conflictUpdatedAt) ?? conflictUpdatedAt}`}{' '}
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
