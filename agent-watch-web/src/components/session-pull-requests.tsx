import '#components/session-pull-requests.css'
import '#components/session-info.css'

import { AlertCircle, GitPullRequest, LoaderCircle } from 'lucide-react'
import { useRef } from 'react'

import type { AsyncActionStatus } from '#async-action-feedback'
import { PullRequestMergeButton } from '#components/pull-request-merge-button'
import { useDismissableLayer } from '#components/use-dismissable-layer'
import type { PullRequest } from '#types'

type PullRequestMergeProps = {
  mergeStatus?: (pullRequest: PullRequest) => AsyncActionStatus | null
  canRetryMerge?: (pullRequest: PullRequest) => boolean
  mergeError?: (pullRequest: PullRequest) => string | undefined
  onMerge?: (pullRequest: PullRequest) => void
  onRetryMerge?: (pullRequest: PullRequest) => void
}

type SessionPullRequestsProps = PullRequestMergeProps & {
  pullRequests: readonly PullRequest[]
  repo: string
  open: boolean
  onOpenChange: (open: boolean) => void
}

type SessionPullRequestRowsProps = PullRequestMergeProps & {
  pullRequests: readonly PullRequest[]
  repo: string
  isMobile: boolean
}

type PullRequestGroup = {
  name: string
  pullRequests: PullRequest[]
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

function pullRequestGroups(pullRequests: readonly PullRequest[]) {
  const groups: PullRequestGroup[] = [
    {
      name: 'This branch',
      pullRequests: pullRequests.filter(
        (pullRequest) =>
          pullRequest.isCurrentBranch === true &&
          pullRequest.state !== 'Merged',
      ),
    },
    {
      name: 'Opened elsewhere',
      pullRequests: pullRequests.filter(
        (pullRequest) =>
          pullRequest.isCurrentBranch !== true &&
          pullRequest.state !== 'Merged',
      ),
    },
    {
      name: 'Merged',
      pullRequests: pullRequests.filter(
        (pullRequest) => pullRequest.state === 'Merged',
      ),
    },
  ]

  return groups.filter((group) => group.pullRequests.length > 0)
}

function pullRequestUrl(pullRequest: PullRequest, fallbackRepo: string) {
  if (pullRequest.url !== undefined) return pullRequest.url
  const repo = pullRequestRepo(pullRequest, fallbackRepo)
  return `https://github.com/${repo}/pull/${String(pullRequest.number)}`
}

function pullRequestRepo(pullRequest: PullRequest, fallbackRepo: string) {
  if (pullRequest.owner !== undefined && pullRequest.repo !== undefined) {
    return `${pullRequest.owner}/${pullRequest.repo}`
  }
  return fallbackRepo
}

function pullRequestKey(pullRequest: PullRequest, fallbackRepo: string) {
  return `${pullRequest.owner ?? fallbackRepo}/${pullRequest.repo ?? ''}/${String(pullRequest.number)}`
}

function getRepresentativePullRequest(pullRequests: readonly PullRequest[]) {
  return (
    pullRequests.find((pullRequest) => pullRequest.isCurrentBranch === true) ??
    pullRequests.find((pullRequest) => pullRequest.state === 'Open') ??
    pullRequests[0]
  )
}

function pullRequestStatusSummary(
  pullRequests: readonly PullRequest[],
  mergeStatus: (pullRequest: PullRequest) => AsyncActionStatus | null,
) {
  const currentPullRequest = getRepresentativePullRequest(pullRequests)
  const currentMergeStatus =
    currentPullRequest === undefined ? null : mergeStatus(currentPullRequest)
  const hasMergeFailure = pullRequests.some(
    (pullRequest) =>
      pullRequest.state === 'Open' &&
      mergeStatus(pullRequest) === 'mergeFailed',
  )
  const hasMergeInProgress = pullRequests.some(
    (pullRequest) =>
      pullRequest.state === 'Open' &&
      ['merging', 'queued'].includes(mergeStatus(pullRequest) ?? ''),
  )

  return {
    currentPullRequest,
    currentPullRequestMerged:
      currentPullRequest?.state === 'Merged' ||
      ['merged', 'alreadyMerged'].includes(currentMergeStatus ?? ''),
    hasMergeFailure,
    hasMergeInProgress,
    allMerged: pullRequests.every(
      (pullRequest) =>
        pullRequest.state === 'Merged' ||
        ['merged', 'alreadyMerged'].includes(mergeStatus(pullRequest) ?? ''),
    ),
    pullRequestCount: pullRequests.length,
    additionalCount: Math.max(pullRequests.length - 1, 0),
  }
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
  return (
    <ul className="session-pr-rows">
      {pullRequestGroups(pullRequests)
        .flatMap((group) => group.pullRequests)
        .map((pullRequest) => {
          const canRetry = canRetryMerge?.(pullRequest) ?? true
          const status = mergeEntryStatus(
            pullRequest,
            currentMergeStatus(pullRequest, mergeStatus),
            canRetry,
          )
          const title = pullRequest.title ?? 'Untitled pull request'
          const merged =
            pullRequest.state === 'Merged' ||
            status === 'merged' ||
            status === 'alreadyMerged'
          const ciLabel =
            pullRequest.state === 'Merged'
              ? 'Merged'
              : ciStateLabel(pullRequest.ciState)
          return (
            <li
              className="session-info-row"
              key={pullRequestKey(pullRequest, repo)}
            >
              <span
                className={`session-pr-ci-dot ${ciStateClass(pullRequest.ciState)}${merged ? ' is-merged' : ''}`}
                role="img"
                aria-label={ciLabel}
                title={ciLabel}
              />
              <a
                className="session-info-row-title"
                href={pullRequestUrl(pullRequest, repo)}
                target="_blank"
                rel="noreferrer"
                title={`${pullRequestRepo(pullRequest, repo)} #${String(pullRequest.number)} ${title}`}
              >
                #{String(pullRequest.number)} {title}
              </a>
              {pullRequest.state === 'Merged' ? (
                <span className="session-info-row-meta">Merged</span>
              ) : (
                <RowMergeButton
                  pullRequest={pullRequest}
                  status={status}
                  canRetry={canRetry}
                  isMobile={isMobile}
                  {...mergeActions}
                />
              )}
            </li>
          )
        })}
    </ul>
  )
}

export function SessionPullRequests({
  pullRequests,
  repo,
  open,
  mergeStatus,
  canRetryMerge,
  onOpenChange,
  ...mergeActions
}: SessionPullRequestsProps) {
  const triggerRef = useRef<HTMLButtonElement>(null)
  const contentRef = useRef<HTMLElement>(null)
  const mergeStatusFor = (pullRequest: PullRequest) =>
    currentMergeStatus(pullRequest, mergeStatus)
  const statusSummary = pullRequestStatusSummary(pullRequests, mergeStatusFor)
  const currentPullRequest = statusSummary.currentPullRequest

  useDismissableLayer(open, onOpenChange, [triggerRef, contentRef])

  if (currentPullRequest === undefined) return null

  const triggerLabel = `${statusSummary.allMerged ? `All ${String(statusSummary.pullRequestCount)} pull requests are merged. ` : ''}PR #${String(currentPullRequest.number)}: ${currentPullRequest.title ?? 'Untitled pull request'}, ${statusSummary.currentPullRequestMerged ? 'merged' : currentPullRequest.state.toLowerCase()}, ${ciStateLabel(currentPullRequest.ciState)}${statusSummary.hasMergeInProgress ? ', a pull request is merging' : ''}${statusSummary.hasMergeFailure ? ', a merge failed' : ''}${statusSummary.additionalCount > 0 ? `. ${String(statusSummary.additionalCount)} more PR${statusSummary.additionalCount === 1 ? '' : 's'} from this session` : ''}`
  const listTitle = 'Pull requests from this session'

  return (
    <div className="session-pr-menu">
      <button
        ref={triggerRef}
        className={`session-pr-trigger${open ? ' is-open' : ''}${statusSummary.allMerged ? ' is-all-merged' : ''}${statusSummary.hasMergeFailure ? ' is-merge-failed' : ''}${statusSummary.hasMergeInProgress ? ' is-merge-in-progress' : ''}${statusSummary.hasMergeFailure || statusSummary.hasMergeInProgress ? ' is-merge-mark-inline' : ''}`}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={triggerLabel}
        title={triggerLabel}
        onClick={() => {
          onOpenChange(!open)
        }}
      >
        <GitPullRequest
          className="session-pr-icon"
          aria-hidden="true"
          size={14}
          strokeWidth={1.7}
        />
        {statusSummary.hasMergeFailure ? (
          <span
            className="session-pr-merge-mark is-inline is-failed"
            aria-hidden="true"
          >
            <AlertCircle size={15} />
          </span>
        ) : statusSummary.hasMergeInProgress ? (
          <span
            className="session-pr-merge-mark is-inline is-merging"
            aria-hidden="true"
          >
            <LoaderCircle size={13} />
          </span>
        ) : statusSummary.currentPullRequestMerged ? null : (
          <span
            className={`session-pr-trigger-ci-dot ${ciStateClass(currentPullRequest.ciState)}`}
            aria-hidden="true"
          />
        )}
        <span className="session-pr-count" aria-hidden="true">
          {pullRequests.length}
        </span>
      </button>
      {open ? (
        <div className="session-pr-popover">
          <section
            ref={contentRef}
            className="session-pr-list"
            role="dialog"
            aria-label={listTitle}
            tabIndex={-1}
          >
            {pullRequestGroups(pullRequests).map((group) => (
              <div className="session-pr-group" key={group.name}>
                <h3>{group.name}</h3>
                {group.pullRequests.map((pullRequest) => {
                  const canRetry = canRetryMerge?.(pullRequest) ?? true
                  const status = mergeEntryStatus(
                    pullRequest,
                    mergeStatusFor(pullRequest),
                    canRetry,
                  )
                  return (
                    <div
                      className="session-pr-row"
                      key={pullRequestKey(pullRequest, repo)}
                    >
                      <span
                        className={`session-pr-ci-dot ${ciStateClass(pullRequest.ciState)}${pullRequest.state === 'Merged' || ['merged', 'alreadyMerged'].includes(status) ? ' is-merged' : ''}`}
                        role="img"
                        aria-label={ciStateLabel(pullRequest.ciState)}
                        title={ciStateLabel(pullRequest.ciState)}
                      />
                      <a
                        className="session-pr-row-copy"
                        href={pullRequestUrl(pullRequest, repo)}
                        target="_blank"
                        rel="noreferrer"
                      >
                        <span className="session-pr-row-title">
                          <span className="session-pr-number">
                            #{String(pullRequest.number)}
                          </span>{' '}
                          {pullRequest.title ?? 'Untitled pull request'}
                        </span>
                        <span className="session-pr-row-meta">
                          <span className="session-pr-row-repo">
                            {pullRequestRepo(pullRequest, repo)}
                          </span>
                        </span>
                      </a>
                      <RowMergeButton
                        pullRequest={pullRequest}
                        status={status}
                        canRetry={canRetry}
                        isMobile={false}
                        {...mergeActions}
                      />
                    </div>
                  )
                })}
              </div>
            ))}
          </section>
        </div>
      ) : null}
    </div>
  )
}
