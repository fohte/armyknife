import type { PullRequest, Session } from '#types'

export function getSessionPullRequests(
  session: Pick<Session, 'pullRequest' | 'pullRequests'>,
): readonly PullRequest[] {
  return session.pullRequests !== undefined && session.pullRequests.length > 0
    ? session.pullRequests
    : session.pullRequest === null
      ? []
      : [session.pullRequest]
}

export function ciStateClass(ciState: PullRequest['ciState']) {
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

export function currentBranchFirst(
  pullRequests: readonly PullRequest[],
): readonly PullRequest[] {
  return [
    ...pullRequests.filter(({ isCurrentBranch }) => isCurrentBranch === true),
    ...pullRequests.filter(({ isCurrentBranch }) => isCurrentBranch !== true),
  ]
}
