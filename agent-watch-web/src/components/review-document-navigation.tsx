import '#components/review-document-navigation.css'

import type { ReactNode } from 'react'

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
  notices?: ReactNode
  canSave?: boolean
  busy?: boolean
  onTitleChange?: (title: string) => void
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

function formatElapsed(startedAt: number, now: number) {
  const elapsedMinutes = Math.max(0, Math.floor((now - startedAt) / 60_000))
  if (elapsedMinutes === 0) return 'now'
  if (elapsedMinutes < 60) return `${String(elapsedMinutes)}m`
  const hours = Math.floor(elapsedMinutes / 60)
  const minutes = elapsedMinutes % 60
  return minutes === 0
    ? `${String(hours)}h`
    : `${String(hours)}h ${String(minutes)}m`
}

function EditorStatus({ summary }: { summary: ReviewDocumentSummary }) {
  const status = summary.isEditor ? 'In the editor' : 'Queued for the editor'
  return summary.startedAt === undefined ? (
    status
  ) : (
    <>
      {status} · <EditorElapsed startedAt={summary.startedAt} />
    </>
  )
}

function EditorElapsed({ startedAt }: { startedAt: number }) {
  const now = usePageClockTime(60_000, startedAt)
  return formatElapsed(startedAt, now)
}

export function ReviewDocumentNavigation({
  summary,
  title = '',
  hideTitle = false,
  notices,
  canSave = true,
  busy = false,
  onTitleChange,
}: ReviewDocumentNavigationProps) {
  const description =
    summary === undefined ? null : documentDescription(summary)

  return (
    <>
      {summary === undefined ? null : (
        <header className="review-document-header">
          <div className="review-document-heading-context">
            <span className="review-document-kind">{kindLabel(summary)}</span>
            <span className="review-document-target">
              {targetLabel(summary)}
            </span>
            <span className="review-document-editor-status">
              <span
                aria-hidden="true"
                className={`review-document-dot${summary.isEditor ? ' review-document-dot--editor' : ''}`}
              />
              <EditorStatus summary={summary} />
            </span>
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
