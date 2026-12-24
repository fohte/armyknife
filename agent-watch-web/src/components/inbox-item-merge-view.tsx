import '#components/inbox-item-pane.css'

import type { AsyncActionStatus } from '#async-action-feedback'
import {
  isPullRequestMergeable,
  mergeEntryStatus,
  RowMergeButton,
} from '#components/session-pull-requests'
import type { PullRequest } from '#types'

export function InboxItemMergeView({
  pullRequest,
  mergeStatus = null,
  canRetry = true,
  error,
  isMobile,
  onMerge,
  onRetry,
}: {
  pullRequest: PullRequest
  mergeStatus?: AsyncActionStatus | null
  canRetry?: boolean
  error?: string | undefined
  isMobile: boolean
  onMerge: () => void
  onRetry: () => void
}) {
  return (
    <div className="inbox-item-merge">
      {isPullRequestMergeable(pullRequest) ? (
        <div className="inbox-item-merge-checks">
          <span aria-hidden="true" />
          CI passed · No conflicts
        </div>
      ) : null}
      <RowMergeButton
        placement="item"
        pullRequest={pullRequest}
        status={mergeEntryStatus(pullRequest, mergeStatus, canRetry)}
        canRetry={canRetry}
        isMobile={isMobile}
        mergeError={() => error}
        onMerge={onMerge}
        onRetryMerge={onRetry}
      />
    </div>
  )
}
