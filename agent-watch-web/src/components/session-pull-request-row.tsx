import '#components/session-pull-requests.css'
import '#components/session-info.css'

import type { ReactNode } from 'react'

import {
  pullRequestRepo,
  pullRequestUrl,
} from '#components/session-pull-request-list'
import type { PullRequest } from '#types'

export function SessionPullRequestRow({
  pullRequest,
  repo,
  markLabel,
  markClass,
  children,
}: {
  pullRequest: PullRequest
  repo: string
  markLabel: string
  markClass: string
  children: ReactNode
}) {
  const title = pullRequest.title ?? 'Untitled pull request'
  return (
    <li className="session-info-row">
      <span
        className={`session-pr-ci-dot ${markClass}`}
        role="img"
        aria-label={markLabel}
        title={markLabel}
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
      {children}
    </li>
  )
}
