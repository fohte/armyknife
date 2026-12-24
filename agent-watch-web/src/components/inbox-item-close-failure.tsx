import '#components/inbox-item-row.css'

import { CircleAlert } from 'lucide-react'

export function InboxItemCloseFailure({
  reason,
  isMobile = false,
  onRetry,
}: {
  reason: string
  isMobile?: boolean
  onRetry?: (() => void) | undefined
}) {
  return (
    <div
      className={`inbox-item-close-failure${isMobile ? ' is-mobile' : ''}`}
      role="alert"
    >
      <CircleAlert aria-hidden="true" size={12} />
      <span title={reason}>Close failed · {reason}</span>
      {onRetry === undefined ? null : (
        <button type="button" onClick={onRetry}>
          Retry
        </button>
      )}
    </div>
  )
}
