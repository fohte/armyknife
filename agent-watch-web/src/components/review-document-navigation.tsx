import '#components/review-document-navigation.css'

import type { ReactNode } from 'react'

import { formatLastUsed } from '#components/format-last-used'
import {
  kindLabel,
  type ReviewDocumentSummary,
  targetLabel,
} from '#components/review-document-summary'
import { usePageClockTime } from '#use-page-clock-time'

type ReviewDocumentNavigationProps = {
  summary?: ReviewDocumentSummary
  title?: string
  hideTitle?: boolean
  headingStatus?: ReactNode
  notices?: ReactNode
}

function documentTitle(
  summary: ReviewDocumentSummary,
  title: string,
): string | null {
  if (summary.kind === 'pr_draft') return null
  if (summary.kind === 'issue_comment') {
    return [
      summary.target.issueNumber === undefined
        ? null
        : `#${String(summary.target.issueNumber)}`,
      summary.target.title,
    ]
      .filter(Boolean)
      .join(' ')
  }
  if (summary.kind === 'review_replies') {
    return summary.target.title ?? `${targetLabel(summary)} replies`
  }
  const draftTitle = title.length > 0 ? title : summary.target.path
  return draftTitle == null || draftTitle.length === 0 ? 'Draft' : draftTitle
}

function documentDescription(summary: ReviewDocumentSummary) {
  switch (summary.kind) {
    case 'issue_comment':
      return 'New comment on this issue'
    case 'issue_body':
      return 'Edit this issue'
    case 'pr_draft':
      return null
    case 'review_replies':
      return `Replies to ${String(summary.target.threadCount ?? 0)} review threads`
    case 'draft':
      return null
  }
}

function targetLink({ kind, target }: ReviewDocumentSummary) {
  const { repository, issueNumber, pullRequestNumber } = target
  if (repository === undefined || kind === 'draft') return null
  if (kind === 'issue_comment' || kind === 'issue_body') {
    return issueNumber === undefined
      ? null
      : {
          text: `#${String(issueNumber)}`,
          href: `https://github.com/${repository}/issues/${String(issueNumber)}`,
          label: 'Open issue on GitHub',
        }
  }
  return pullRequestNumber === undefined
    ? null
    : {
        text: `PR #${String(pullRequestNumber)}`,
        href: `https://github.com/${repository}/pull/${String(pullRequestNumber)}`,
        label: 'Open PR on GitHub',
      }
}

function Target({ summary }: { summary: ReviewDocumentSummary }) {
  const link = targetLink(summary)
  if (link === null) {
    return (
      <span className="review-document-target">
        <span>{targetLabel(summary)}</span>
      </span>
    )
  }
  const { repository, branch } = summary.target
  // The literal spaces keep the words apart in the text content, where the flex gap does not exist.
  return (
    <span className="review-document-target">
      <span>{repository}</span>{' '}
      <a
        className="review-document-target-link"
        href={link.href}
        target="_blank"
        rel="noopener noreferrer"
        aria-label={link.label}
      >
        {link.text}
      </a>
      {summary.kind === 'pr_draft' && branch !== undefined ? (
        <>
          {' '}
          <span className="review-document-target-branch">· {branch}</span>
        </>
      ) : null}
    </span>
  )
}

function OpenedAt({ startedAt }: { startedAt: number }) {
  const now = usePageClockTime(60_000, startedAt)
  return (
    <span className="review-document-opened">
      Opened {formatLastUsed(startedAt, new Date(now))}
    </span>
  )
}

export function ReviewDocumentNavigation({
  summary,
  title = '',
  hideTitle = false,
  headingStatus,
  notices,
}: ReviewDocumentNavigationProps) {
  const description =
    summary === undefined ? null : documentDescription(summary)
  const headingTitle =
    summary === undefined || hideTitle ? null : documentTitle(summary, title)

  return (
    <>
      {summary === undefined ? null : (
        <header className="review-document-header">
          <div className="review-document-heading-context">
            <span className="review-document-kind">{kindLabel(summary)}</span>
            <Target summary={summary} />
            {summary.startedAt === undefined ? null : (
              <OpenedAt startedAt={summary.startedAt} />
            )}
          </div>
          {headingTitle === null && description === null ? null : (
            <div className="review-document-heading">
              {headingTitle === null ? null : (
                <h2 className="review-document-title">{headingTitle}</h2>
              )}
              {description === null ? null : (
                <p className="review-document-description">{description}</p>
              )}
            </div>
          )}
          {headingStatus}
        </header>
      )}
      {summary === undefined || notices == null ? null : (
        <div className="review-document-navigation-notices">{notices}</div>
      )}
    </>
  )
}
