import '#components/merge-band.css'
import '#components/reference-link.css'

import { pullRequestStates } from '#components/item-reference-state'
import { PullRequestMergeButton } from '#components/pull-request-merge-button'
import { ReferenceIcon } from '#components/reference-icon'
import {
  pullRequestRepo,
  pullRequestUrl,
} from '#components/session-pull-request-list'
import type { PullRequest } from '#types'

type MergeBandRow = {
  pullRequest: PullRequest
  status: 'ready' | 'merging' | 'queued' | 'mergeFailed'
  error?: string
  canRetry?: boolean
}

type MergeBandProps = {
  rows: readonly MergeBandRow[]
  repo: string
  isMobile: boolean
  onMerge: (pullRequest: PullRequest) => void
  onRetry: (pullRequest: PullRequest) => void
}

const statusLabels: Record<MergeBandRow['status'], string> = {
  ready: 'Ready to merge',
  merging: 'Merging…',
  queued: 'In the merge queue',
  mergeFailed: 'Merge failed',
}

export function MergeBand({
  rows,
  repo,
  isMobile,
  onMerge,
  onRetry,
}: MergeBandProps) {
  if (rows.length === 0) return null

  return (
    <section
      className={`merge-band${isMobile ? ' is-mobile' : ''}${rows.some(({ status }) => status === 'mergeFailed') ? ' is-failed' : ''}`}
      aria-label="Pull requests ready to merge"
    >
      {rows.map(({ pullRequest, status, error, canRetry }) => {
        const reason =
          status === 'mergeFailed'
            ? (error ?? 'Merge could not be completed. Retry to try again.')
            : undefined
        return (
          <div
            className={`merge-band-row is-${status}`}
            key={`${pullRequest.owner ?? ''}/${pullRequest.repo ?? ''}/${String(pullRequest.number)}`}
            role="status"
          >
            <div className="merge-band-copy">
              <div className="merge-band-heading">
                <span className="merge-band-dot" aria-hidden="true" />
                <strong>{statusLabels[status]}</strong>
                {reason === undefined ? null : (
                  <span className="merge-band-reason" title={reason}>
                    {reason}
                  </span>
                )}
              </div>
              <p className="merge-band-detail">
                <a
                  className="reference-link"
                  href={pullRequestUrl(pullRequest, repo)}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  <ReferenceIcon
                    className="reference-link-icon"
                    path={pullRequestStates.open.icon}
                    color={pullRequestStates.open.color}
                    label={pullRequestStates.open.label}
                  />
                  <span className="reference-link-identifier">
                    {`${pullRequestRepo(pullRequest, repo)}#${String(pullRequest.number)}`}
                  </span>
                  {` ${pullRequest.title ?? 'Untitled pull request'}`}
                </a>
              </p>
            </div>
            {status === 'mergeFailed' && canRetry === false ? null : (
              <PullRequestMergeButton
                status={status}
                pullRequestNumber={pullRequest.number}
                isMobile={isMobile}
                placement="band"
                {...(pullRequest.owner === undefined ||
                pullRequest.repo === undefined
                  ? {}
                  : {
                      pullRequestRepo: `${pullRequest.owner}/${pullRequest.repo}`,
                    })}
                onMerge={() => {
                  onMerge(pullRequest)
                }}
                onRetry={() => {
                  onRetry(pullRequest)
                }}
              />
            )}
          </div>
        )
      })}
    </section>
  )
}
