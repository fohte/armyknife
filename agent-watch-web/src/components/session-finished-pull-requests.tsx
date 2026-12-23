import '#components/session-pull-requests.css'

import { useRef, useState } from 'react'
import { flushSync } from 'react-dom'

import {
  pullRequestKey,
  useFoldedPullRequests,
} from '#components/session-pull-request-list'
import { SessionPullRequestRow } from '#components/session-pull-request-row'
import type { PullRequest } from '#types'

const INITIAL_FINISHED_PULL_REQUESTS = 10

// Takes every pull request of the session. Its fold state has to mount and
// unmount together with the rows listing the rest, or one can show in neither.
export function SessionFinishedPullRequests({
  pullRequests,
  repo,
  open,
  onOpen,
}: {
  pullRequests: readonly PullRequest[]
  repo: string
  open: boolean
  onOpen: () => void
}) {
  const listRef = useRef<HTMLUListElement>(null)
  const [showAll, setShowAll] = useState(false)
  const { folded } = useFoldedPullRequests(pullRequests, repo)
  if (folded.length === 0) return null

  const visible = !open
    ? []
    : showAll
      ? folded
      : folded.slice(0, INITIAL_FINISHED_PULL_REQUESTS)
  const hiddenCount = folded.length - visible.length
  const summary = (['Merged', 'Closed'] as const)
    .flatMap((state) => {
      const count = folded.filter(
        (pullRequest) => pullRequest.state === state,
      ).length
      return count === 0 ? [] : [`${String(count)} ${state.toLowerCase()}`]
    })
    .join(' · ')

  const show = () => {
    const firstNewIndex = visible.length
    const showsAll = open || folded.length <= INITIAL_FINISHED_PULL_REQUESTS
    flushSync(() => {
      setShowAll(open)
      onOpen()
    })
    // The pressed row is gone once everything shows, so focus moves on.
    if (showsAll) {
      listRef.current?.querySelectorAll('a')[firstNewIndex]?.focus()
    }
  }

  return (
    <>
      <ul className="session-pr-rows" ref={listRef}>
        {visible.map((pullRequest) => (
          <SessionPullRequestRow
            key={pullRequestKey(pullRequest, repo)}
            pullRequest={pullRequest}
            repo={repo}
            markLabel={pullRequest.state}
            markClass="is-merged"
          >
            <span className="session-info-row-meta">{pullRequest.state}</span>
          </SessionPullRequestRow>
        ))}
      </ul>
      {hiddenCount === 0 ? null : (
        <button
          aria-expanded={open}
          className="session-info-row session-pr-finished-toggle"
          type="button"
          onClick={show}
        >
          {open ? `Show ${String(hiddenCount)} more` : `${summary} ›`}
        </button>
      )}
    </>
  )
}
