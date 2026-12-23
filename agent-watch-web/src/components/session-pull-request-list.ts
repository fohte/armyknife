import { useState } from 'react'

import type { PullRequest } from '#types'

export function pullRequestRepo(
  pullRequest: PullRequest,
  fallbackRepo: string,
) {
  if (pullRequest.owner !== undefined && pullRequest.repo !== undefined) {
    return `${pullRequest.owner}/${pullRequest.repo}`
  }
  return fallbackRepo
}

export function pullRequestUrl(pullRequest: PullRequest, fallbackRepo: string) {
  if (pullRequest.url !== undefined) return pullRequest.url
  const repo = pullRequestRepo(pullRequest, fallbackRepo)
  return `https://github.com/${repo}/pull/${String(pullRequest.number)}`
}

export function pullRequestKey(pullRequest: PullRequest, fallbackRepo: string) {
  return `${pullRequest.owner ?? fallbackRepo}/${pullRequest.repo ?? ''}/${String(pullRequest.number)}`
}

// Splits off the merged and closed pull requests, newest first. One that was
// seen open stays listed until the caller is mounted again.
export function useFoldedPullRequests(
  pullRequests: readonly PullRequest[],
  fallbackRepo: string,
) {
  const [seenOpen, setSeenOpen] = useState<ReadonlySet<string>>(new Set())
  const isFinished = ({ state }: PullRequest) =>
    state === 'Merged' || state === 'Closed'
  const newlyOpen = pullRequests
    .filter((pullRequest) => !isFinished(pullRequest))
    .map((pullRequest) => pullRequestKey(pullRequest, fallbackRepo))
    .filter((key) => !seenOpen.has(key))
  if (newlyOpen.length > 0) setSeenOpen(new Set([...seenOpen, ...newlyOpen]))

  const isFolded = (pullRequest: PullRequest) =>
    isFinished(pullRequest) &&
    !seenOpen.has(pullRequestKey(pullRequest, fallbackRepo))
  return {
    listed: pullRequests.filter((pullRequest) => !isFolded(pullRequest)),
    folded: pullRequests
      .filter(isFolded)
      .sort((a, b) => (b.closedAt ?? '').localeCompare(a.closedAt ?? '')),
  }
}
