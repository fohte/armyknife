import '#components/review-document-navigation.css'

import type { ReactNode } from 'react'

import { formatLastUsed } from '#components/format-last-used'
import {
  kindLabel,
  type ReviewDocumentSummary,
  shortTargetLabel,
} from '#components/review-document-summary'
import { usePageClockTime } from '#use-page-clock-time'

type ReviewDocumentNavigationProps = {
  summary?: ReviewDocumentSummary
  summaries?: readonly ReviewDocumentSummary[]
  title?: string
  hideTitle?: boolean
  notices?: ReactNode
  canSave?: boolean
  busy?: boolean
  onTitleChange?: (title: string) => void
  onSelectDocument?: (id: string) => void
}

function targetLabel(summary: ReviewDocumentSummary) {
  const { target } = summary
  switch (summary.kind) {
    case 'pr_draft':
      return [target.repository, target.branch].filter(Boolean).join(' · ')
    case 'issue_comment':
    case 'issue_body':
      return [
        target.repository,
        target.issueNumber === undefined
          ? null
          : `#${String(target.issueNumber)}`,
      ]
        .filter(Boolean)
        .join(' ')
    case 'review_replies':
      return [
        target.repository,
        target.pullRequestNumber === undefined
          ? null
          : `PR #${String(target.pullRequestNumber)}`,
      ]
        .filter(Boolean)
        .join(' ')
    case 'draft':
      return target.path ?? target.repository ?? ''
  }
}

function documentTitle(summary: ReviewDocumentSummary, title: string) {
  if (summary.kind === 'pr_draft') return title
  if (summary.kind === 'issue_comment' || summary.kind === 'issue_body') {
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
  summaries = [],
  title = '',
  hideTitle = false,
  notices,
  canSave = true,
  busy = false,
  onTitleChange,
  onSelectDocument,
}: ReviewDocumentNavigationProps) {
  const description =
    summary === undefined ? null : documentDescription(summary)

  return (
    <>
      {summaries.length > 1 ? (
        <nav
          aria-label="Open drafts"
          className="review-document-tabs"
          role="tablist"
        >
          {summaries.map((item) => (
            <button
              key={item.id}
              aria-label={[
                `${kindLabel(item)} ${targetLabel(item)}`.trim(),
                item.target.title,
              ]
                .filter(Boolean)
                .join(' · ')}
              aria-selected={item.id === summary?.id}
              className={`review-document-tab${item.id === summary?.id ? ' review-document-tab--selected' : ''}`}
              role="tab"
              type="button"
              onClick={() => {
                onSelectDocument?.(item.id)
              }}
            >
              <span className="review-document-tab-kind">
                {kindLabel(item)}
              </span>
              <span className="review-document-tab-target">
                {shortTargetLabel(item)}
              </span>
            </button>
          ))}
        </nav>
      ) : null}
      {summary === undefined ? null : (
        <header className="review-document-header">
          <div className="review-document-heading-context">
            <span className="review-document-kind">{kindLabel(summary)}</span>
            <span className="review-document-target">
              {targetLabel(summary)}
            </span>
            {summary.startedAt === undefined ? null : (
              <OpenedAt startedAt={summary.startedAt} />
            )}
          </div>
          {notices == null ? null : (
            <div className="review-document-navigation-notices">{notices}</div>
          )}
          {hideTitle && description === null ? null : (
            <div className="review-document-heading">
              {summary.kind === 'pr_draft' ? (
                <label className="review-document-title-field">
                  <span className="review-document-title-label">
                    PR title <code>title</code>
                  </span>
                  <input
                    aria-label="Draft title"
                    className="review-document-title-input"
                    disabled={!canSave || busy}
                    value={title}
                    onChange={(event) => {
                      onTitleChange?.(event.currentTarget.value)
                    }}
                  />
                </label>
              ) : (
                <h2 className="review-document-title">
                  {documentTitle(summary, title)}
                </h2>
              )}
              {description === null ? null : (
                <p className="review-document-description">{description}</p>
              )}
            </div>
          )}
        </header>
      )}
    </>
  )
}
