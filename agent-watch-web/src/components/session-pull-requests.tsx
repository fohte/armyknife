import '#components/session-pull-requests.css'
import '#components/session-info.css'

import type { AsyncActionStatus } from '#async-action-feedback'
import { PullRequestMergeButton } from '#components/pull-request-merge-button'
import {
  pullRequestKey,
  useFoldedPullRequests,
} from '#components/session-pull-request-list'
import { SessionPullRequestRow } from '#components/session-pull-request-row'
import type { PullRequest } from '#types'

type PullRequestMergeProps = {
  mergeStatus?: (pullRequest: PullRequest) => AsyncActionStatus | null
  canRetryMerge?: (pullRequest: PullRequest) => boolean
  mergeError?: (pullRequest: PullRequest) => string | undefined
  onMerge?: (pullRequest: PullRequest) => void
  onRetryMerge?: (pullRequest: PullRequest) => void
}

type SessionPullRequestRowsProps = PullRequestMergeProps & {
  pullRequests: readonly PullRequest[]
  repo: string
  isMobile: boolean
}

function ciStateLabel(ciState: PullRequest['ciState']) {
  switch (ciState) {
    case 'Waiting':
      return 'CI waiting'
    case 'InProgress':
      return 'CI running'
    case 'Successful':
      return 'CI passed'
    case 'Failed':
      return 'CI failed'
    default:
      return 'CI status unknown'
  }
}

function ciStateClass(ciState: PullRequest['ciState']) {
  switch (ciState) {
    case 'Waiting':
    case 'InProgress':
      return 'is-running'
    case 'Successful':
      return 'is-passed'
    case 'Failed':
      return 'is-failed'
    default:
      return 'is-unknown'
  }
}

export function isPullRequestMergeable(
  pullRequest: PullRequest,
): pullRequest is PullRequest & {
  state: 'Open'
  ciState: 'Successful'
  headSha: string
} {
  return (
    pullRequest.state === 'Open' &&
    pullRequest.mergeable !== 'CONFLICTING' &&
    pullRequest.ciState === 'Successful' &&
    pullRequest.headSha !== null &&
    pullRequest.headSha !== undefined
  )
}

export function pullRequestMergeReason(pullRequest: PullRequest) {
  if (pullRequest.state !== 'Open') return pullRequest.state
  if (pullRequest.mergeable === 'CONFLICTING') {
    return 'Conflicting with base branch'
  }
  if (pullRequest.ciState !== 'Successful') {
    return ciStateLabel(pullRequest.ciState)
  }
  return 'Head SHA unavailable'
}

function pullRequestRowMergeReason(pullRequest: PullRequest) {
  if (pullRequest.state === 'Open' && pullRequest.ciState === 'Failed') {
    return 'CI failing'
  }
  return pullRequestMergeReason(pullRequest)
}

function currentMergeStatus(
  pullRequest: PullRequest,
  mergeStatus: PullRequestMergeProps['mergeStatus'],
) {
  if (pullRequest.state === 'Merged') return 'merged'
  return pullRequest.state === 'Open'
    ? (mergeStatus?.(pullRequest) ?? null)
    : null
}

function mergeEntryStatus(
  pullRequest: PullRequest,
  status: AsyncActionStatus | null | undefined,
  canRetry: boolean,
) {
  if (pullRequest.state === 'Merged' || status === 'merged') return 'merged'
  if (status === 'alreadyMerged') return 'alreadyMerged'
  if (status === 'mergeFailed') return canRetry ? 'mergeFailed' : 'unavailable'
  if (status === 'merging') return 'merging'
  if (status === 'queued') return 'queued'
  return isPullRequestMergeable(pullRequest) ? 'ready' : 'unavailable'
}

function RowMergeButton({
  pullRequest,
  status,
  canRetry,
  isMobile,
  mergeError,
  onMerge,
  onRetryMerge,
}: Omit<PullRequestMergeProps, 'mergeStatus' | 'canRetryMerge'> & {
  pullRequest: PullRequest
  status: ReturnType<typeof mergeEntryStatus>
  canRetry: boolean
  isMobile: boolean
}) {
  const error = mergeError?.(pullRequest)
  return (
    <PullRequestMergeButton
      status={status}
      pullRequestNumber={pullRequest.number}
      isMobile={isMobile}
      placement="row"
      {...(pullRequest.owner === undefined || pullRequest.repo === undefined
        ? {}
        : { pullRequestRepo: `${pullRequest.owner}/${pullRequest.repo}` })}
      unavailableReason={pullRequestRowMergeReason(pullRequest)}
      canRetry={canRetry}
      onMerge={() => {
        onMerge?.(pullRequest)
      }}
      onRetry={() => {
        onRetryMerge?.(pullRequest)
      }}
      {...(error === undefined ? {} : { title: error })}
    />
  )
}

export function SessionPullRequestRows({
  pullRequests,
  repo,
  isMobile,
  mergeStatus,
  canRetryMerge,
  ...mergeActions
}: SessionPullRequestRowsProps) {
  const { listed } = useFoldedPullRequests(pullRequests, repo)
  return (
    <ul className="session-pr-rows">
      {[
        ...listed.filter(({ isCurrentBranch }) => isCurrentBranch === true),
        ...listed.filter(({ isCurrentBranch }) => isCurrentBranch !== true),
      ].map((pullRequest) => {
        const canRetry = canRetryMerge?.(pullRequest) ?? true
        const status = mergeEntryStatus(
          pullRequest,
          currentMergeStatus(pullRequest, mergeStatus),
          canRetry,
        )
        const merged = status === 'merged' || status === 'alreadyMerged'
        const finishedState =
          pullRequest.state === 'Merged' || pullRequest.state === 'Closed'
            ? pullRequest.state
            : null
        const markLabel =
          finishedState ??
          (merged ? 'Merged' : ciStateLabel(pullRequest.ciState))
        return (
          <SessionPullRequestRow
            key={pullRequestKey(pullRequest, repo)}
            pullRequest={pullRequest}
            repo={repo}
            markLabel={markLabel}
            markClass={
              finishedState !== null || merged
                ? 'is-merged'
                : ciStateClass(pullRequest.ciState)
            }
          >
            {finishedState === null ? (
              <RowMergeButton
                pullRequest={pullRequest}
                status={status}
                canRetry={canRetry}
                isMobile={isMobile}
                {...mergeActions}
              />
            ) : (
              <span className="session-info-row-meta">{finishedState}</span>
            )}
          </SessionPullRequestRow>
        )
      })}
    </ul>
  )
}
