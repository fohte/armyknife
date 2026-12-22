import '#components/review-document-conflict.css'

import { RotateCw } from 'lucide-react'

import { formatSessionLocalTime } from '#components/format-session-time'

type ReviewDocumentPanelConflictStatusProps = {
  status:
    | { type: 'synced'; syncedAt: string }
    | {
        type: 'band'
        conflictUpdatedAt: string | null
        onCompare: () => void
      }
    | { type: 'refresh-error'; message: string }
}

export function ReviewDocumentPanelConflictStatus({
  status,
}: ReviewDocumentPanelConflictStatusProps) {
  switch (status.type) {
    case 'synced':
      return (
        <p className="review-document-synced" role="status">
          <RotateCw aria-hidden="true" size={12} strokeWidth={2.25} />
          Updated to the agent&apos;s latest ·{' '}
          {formatSessionLocalTime(status.syncedAt) ?? status.syncedAt}
        </p>
      )
    case 'band':
      return (
        <div className="review-document-conflict-band" role="status">
          <span>
            <i
              className="review-document-conflict-dot review-document-conflict-dot--latest"
              aria-hidden="true"
            />
            Updated by the agent
            {status.conflictUpdatedAt === null
              ? ''
              : ` at ${formatSessionLocalTime(status.conflictUpdatedAt) ?? status.conflictUpdatedAt}`}{' '}
            · your edits are kept
          </span>
          <button type="button" onClick={status.onCompare}>
            Compare
          </button>
        </div>
      )
    case 'refresh-error':
      return (
        <p className="review-document-refresh-error" role="status">
          Could not check for a newer draft: {status.message}
        </p>
      )
  }
}
