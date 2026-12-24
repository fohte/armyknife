import '#components/pull-request-merge-button.css'

import { Button } from '@fohte/ui/button'
import { AlertCircle, LoaderCircle } from 'lucide-react'

type PullRequestMergeButtonProps = {
  status:
    | 'ready'
    | 'merging'
    | 'queued'
    | 'mergeFailed'
    | 'merged'
    | 'alreadyMerged'
    | 'unavailable'
  pullRequestNumber: number
  pullRequestRepo?: string
  isMobile: boolean
  // `item` is the row's button where an Inbox item leads with it.
  placement: 'band' | 'row' | 'item'
  unavailableReason?: string
  title?: string
  canRetry?: boolean
  onMerge?: () => void
  onRetry?: () => void
}

const statusLabels = {
  merged: 'Merged',
  alreadyMerged: 'Already merged',
  merging: 'Merging…',
  queued: 'Queued',
  mergeFailed: 'Merge failed',
} as const

export function PullRequestMergeButton({
  status,
  pullRequestNumber,
  pullRequestRepo,
  isMobile,
  placement,
  unavailableReason,
  title,
  canRetry = true,
  onMerge,
  onRetry,
}: PullRequestMergeButtonProps) {
  const inRow = placement !== 'band'
  const itemClass = placement === 'item' ? ' is-item' : ''
  const className = `pr-merge-entry is-${inRow ? 'row' : 'band'}${itemClass}${inRow ? ' session-pr-row-state' : ''}${isMobile ? ' is-mobile' : ''}`
  if (status === 'unavailable') {
    return (
      <span className={`${className} is-unavailable`}>{unavailableReason}</span>
    )
  }
  if (status === 'merged' || status === 'alreadyMerged') {
    return (
      <span className={`${className} is-${status}`} role="status">
        {inRow ? '✓ ' : ''}
        {statusLabels[status]}
      </span>
    )
  }
  if (status === 'mergeFailed' && !canRetry) {
    return (
      <span className={`${className} is-mergeFailed`} role="status">
        {statusLabels.mergeFailed}
      </span>
    )
  }

  const ariaRepo = pullRequestRepo === undefined ? '' : ` in ${pullRequestRepo}`
  const disabled = status === 'merging' || status === 'queued'
  const bandActionClass = inRow
    ? ''
    : ` merge-band-action ${
        status === 'ready'
          ? 'is-ready'
          : status === 'mergeFailed'
            ? 'is-failed'
            : 'is-pending'
      }`

  const button = (
    <Button
      className={`${className} is-${status}${bandActionClass}`}
      title={title}
      type="button"
      variant={status === 'mergeFailed' || inRow ? 'outline' : 'secondary'}
      disabled={disabled}
      aria-haspopup={
        placement === 'item' && status === 'ready' ? 'dialog' : undefined
      }
      aria-label={
        status === 'ready'
          ? `Merge PR #${String(pullRequestNumber)}${ariaRepo}`
          : status === 'mergeFailed'
            ? `Retry merging PR #${String(pullRequestNumber)}`
            : `${statusLabels[status]} PR #${String(pullRequestNumber)}`
      }
      onClick={
        status === 'ready'
          ? onMerge
          : status === 'mergeFailed'
            ? onRetry
            : undefined
      }
    >
      {disabled ? <LoaderCircle aria-hidden="true" size={13} /> : null}
      {status === 'ready'
        ? 'Merge'
        : status === 'mergeFailed'
          ? 'Retry'
          : statusLabels[status]}
    </Button>
  )

  if (status === 'mergeFailed' && inRow) {
    return (
      <span
        className={`pr-merge-entry-row-group${itemClass}${isMobile ? ' is-mobile' : ''}`}
      >
        <span
          className="pr-merge-entry-failure-label session-pr-row-state"
          role="status"
        >
          <AlertCircle aria-hidden="true" size={12} strokeWidth={2.5} />
          {statusLabels.mergeFailed}
        </span>
        {button}
      </span>
    )
  }

  return button
}
