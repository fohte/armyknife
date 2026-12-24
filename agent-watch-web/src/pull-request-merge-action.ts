import type { AsyncAction } from '#async-action-model'
import { getSessionPullRequests } from '#components/session-pull-request-utils'
import type { InboxItem } from '#inbox-items'
import type { Session } from '#types'

// A pull request without an owner or a repository is one of its session's
// repository.
export function pullRequestIdentity(
  target: { number: number; owner?: string; repo?: string },
  sessionRepo: string,
) {
  const parts = sessionRepo.split('/')
  return {
    number: target.number,
    owner: target.owner ?? parts[0],
    repo: target.repo ?? parts.at(-1),
  }
}

type PullRequestIdentity = ReturnType<typeof pullRequestIdentity>

export function isMergeActionOf(
  action: AsyncAction,
  { number, owner, repo }: PullRequestIdentity,
) {
  return (
    action.kind === 'merge' &&
    action.pullRequestNumber === number &&
    action.pullRequestOwner === owner &&
    action.pullRequestRepo === repo
  )
}

export function findSessionPullRequest(
  session: Session,
  { number, owner, repo }: PullRequestIdentity,
) {
  return getSessionPullRequests(session).find((pullRequest) => {
    const identity = pullRequestIdentity(pullRequest, session.repo)
    return (
      identity.number === number &&
      identity.owner === owner &&
      identity.repo === repo
    )
  })
}

// The latest merge of the pull request, whichever session started it. A finished
// one for another head commit says nothing about the current one.
export function findMergeAction(
  actions: readonly AsyncAction[],
  identity: PullRequestIdentity,
  headSha: string | null | undefined,
) {
  const startedAt = (action: AsyncAction) =>
    action.restartedAt ?? action.createdAt
  return actions
    .filter(
      (action) =>
        isMergeActionOf(action, identity) &&
        (action.status === 'merging' ||
          headSha == null ||
          action.pullRequestHeadSha === undefined ||
          action.pullRequestHeadSha === headSha),
    )
    .sort((left, right) => startedAt(right) - startedAt(left))[0]
}

// An item that left the list keeps an old session, so its pull request is looked
// up in the current one.
export function findItemPullRequest(
  sessions: readonly Session[],
  { session, pullRequest }: InboxItem,
) {
  const current = sessions.find(({ id }) => id === session.id)
  if (current === undefined || pullRequest === undefined) return undefined
  const latest = findSessionPullRequest(
    current,
    pullRequestIdentity(pullRequest, session.repo),
  )
  return latest === undefined
    ? undefined
    : { session: current, pullRequest: latest }
}
