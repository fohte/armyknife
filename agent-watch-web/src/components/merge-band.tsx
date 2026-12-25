import '#components/merge-band.css'
import '#components/reference-link.css'

import { Button } from '@fohte/ui/button'
import { useState } from 'react'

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
  // Starts with the list of several pull requests shown.
  defaultOpen?: boolean
  onMerge: (pullRequest: PullRequest) => void
  onRetry: (pullRequest: PullRequest) => void
}

const statusLabels: Record<MergeBandRow['status'], string> = {
  ready: 'Ready to merge',
  merging: 'Merging…',
  queued: 'In the merge queue',
  mergeFailed: 'Merge failed',
}

const countLabels: Record<MergeBandRow['status'], string> = {
  mergeFailed: 'failed',
  ready: 'ready to merge',
  merging: 'merging',
  queued: 'queued',
}

const countOrder = ['mergeFailed', 'ready', 'merging', 'queued'] as const

const rowKey = ({ pullRequest }: MergeBandRow) =>
  `${pullRequest.owner ?? ''}/${pullRequest.repo ?? ''}/${String(pullRequest.number)}`

const failureReason = ({ status, error }: MergeBandRow) =>
  status === 'mergeFailed'
    ? (error ?? 'Merge could not be completed. Retry to try again.')
    : undefined

type PullRequestLabelProps = { pullRequest: PullRequest; repo: string }

function PullRequestLabel({ pullRequest, repo }: PullRequestLabelProps) {
  return (
    <>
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
    </>
  )
}

function PullRequestLink({ pullRequest, repo }: PullRequestLabelProps) {
  return (
    <a
      className="reference-link"
      href={pullRequestUrl(pullRequest, repo)}
      target="_blank"
      rel="noopener noreferrer"
    >
      <PullRequestLabel pullRequest={pullRequest} repo={repo} />
    </a>
  )
}

function MergeAction({
  row: { pullRequest, status, canRetry },
  isMobile,
  onMerge,
  onRetry,
}: Pick<MergeBandProps, 'isMobile' | 'onMerge' | 'onRetry'> & {
  row: MergeBandRow
}) {
  if (status === 'mergeFailed' && canRetry === false) return null

  return (
    <PullRequestMergeButton
      status={status}
      pullRequestNumber={pullRequest.number}
      isMobile={isMobile}
      placement="band"
      {...(pullRequest.owner === undefined || pullRequest.repo === undefined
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
  )
}

// One line for several pull requests, however many there are, which opens the
// list above it.
function MergeFold({
  rows,
  repo,
  isMobile,
  defaultOpen = false,
  onMerge,
  onRetry,
}: MergeBandProps) {
  const [open, setOpen] = useState(defaultOpen)
  const listed = [
    ...rows.filter(({ status }) => status === 'mergeFailed'),
    ...rows.filter(({ status }) => status !== 'mergeFailed'),
  ]
  const counts = countOrder.flatMap((status) => {
    const count = rows.filter((row) => row.status === status).length
    return count === 0 ? [] : [{ status, count }]
  })
  const first = listed[0]
  const leading = counts[0]?.status ?? 'ready'

  return (
    <section
      className={`merge-band is-fold${isMobile ? ' is-mobile' : ''}${leading === 'mergeFailed' ? ' is-failed' : ''}`}
      aria-label="Pull requests ready to merge"
    >
      {open ? (
        <div className="merge-band-list">
          {listed.map((row) => {
            const reason = failureReason(row)
            return (
              <div
                className={`merge-band-row is-${row.status}`}
                key={rowKey(row)}
              >
                <div className="merge-band-copy">
                  <span>
                    <PullRequestLink
                      pullRequest={row.pullRequest}
                      repo={repo}
                    />
                  </span>
                  {reason === undefined ? null : (
                    <span className="merge-band-failure" role="status">
                      <strong>{statusLabels.mergeFailed}</strong> {reason}
                    </span>
                  )}
                </div>
                <MergeAction
                  row={row}
                  isMobile={isMobile}
                  onMerge={onMerge}
                  onRetry={onRetry}
                />
              </div>
            )
          })}
        </div>
      ) : null}
      <Button
        type="button"
        variant="plain"
        className={`merge-band-line is-${leading}`}
        aria-expanded={open}
        onClick={() => {
          setOpen(!open)
        }}
      >
        <span className="merge-band-dot" aria-hidden="true" />
        {/* Announces a failure that arrives while the list is closed. */}
        <span className="merge-band-counts" role="status">
          {counts.map(({ status, count }, index) => (
            <span className={`merge-band-count is-${status}`} key={status}>
              {index > 0 ? (
                <span className="merge-band-separator" aria-hidden="true">
                  ·
                </span>
              ) : null}
              <strong>
                {`${String(count)} ${
                  // The full words of several states do not fit on a phone.
                  isMobile && counts.length > 1 && status === 'ready'
                    ? 'ready'
                    : countLabels[status]
                }`}
              </strong>
            </span>
          ))}
        </span>
        {open || counts.length > 1 || first === undefined ? null : (
          <span className="merge-band-first">
            <PullRequestLabel pullRequest={first.pullRequest} repo={repo} />
          </span>
        )}
        <span className="merge-band-toggle">
          {open ? 'Hide' : 'Show'}{' '}
          <span aria-hidden="true">{open ? '▾' : '▴'}</span>
        </span>
      </Button>
    </section>
  )
}

export function MergeBand(props: MergeBandProps) {
  const { rows, repo, isMobile, onMerge, onRetry } = props
  const [row] = rows
  if (row === undefined) return null
  if (rows.length > 1) return <MergeFold {...props} />

  const reason = failureReason(row)
  return (
    <section
      className={`merge-band${isMobile ? ' is-mobile' : ''}${row.status === 'mergeFailed' ? ' is-failed' : ''}`}
      aria-label="Pull requests ready to merge"
    >
      <div
        className={`merge-band-row is-${row.status}`}
        key={rowKey(row)}
        role="status"
      >
        <div className="merge-band-copy">
          <div className="merge-band-heading">
            <span className="merge-band-dot" aria-hidden="true" />
            <strong>{statusLabels[row.status]}</strong>
            {reason === undefined ? null : (
              <span className="merge-band-reason" title={reason}>
                {reason}
              </span>
            )}
          </div>
          <p className="merge-band-detail">
            <PullRequestLink pullRequest={row.pullRequest} repo={repo} />
          </p>
        </div>
        <MergeAction
          row={row}
          isMobile={isMobile}
          onMerge={onMerge}
          onRetry={onRetry}
        />
      </div>
    </section>
  )
}
