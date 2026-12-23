import '#components/review-document-preview.css'
import '#components/review-document-review-thread-preview.css'

import { File } from 'lucide-react'
import { useLayoutEffect, useRef } from 'react'

import { MarkdownMessage } from '#components/markdown-message'
import { initials } from '#components/review-document-preview/initials'
import { IssueFrontmatter } from '#components/review-document-preview/issue-frontmatter'
import {
  parseIssueComment,
  parseReviewMessages,
  parseReviewThreads,
  updateReviewThread,
} from '#components/review-document-preview-data'
import {
  isNewIssueDraft,
  type ReviewDocumentSummary,
} from '#components/review-document-summary'
import type { JsonValue } from '#types'

type ReviewDocumentPreviewProps = {
  summary?: ReviewDocumentSummary
  relatedIssueTitles?: Readonly<Record<string, string>> | undefined
  labelSuggestions?: readonly string[] | undefined
  body: string
  frontmatter?: JsonValue
  mode?: 'body' | 'frontmatter'
  disabled?: boolean
  onFrontmatterChange?: (frontmatter: JsonValue) => void
  canSave?: boolean
  onBodyChange?: (body: string) => void
}

function readableTime(value: string | null) {
  if (value === null || value.length === 0) return ''
  const timestamp = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2})/.exec(value)
  const date = timestamp?.[1]
  const time = timestamp?.[2]
  return date === undefined || time === undefined ? value : `${date} ${time}`
}

function resizeTextarea(textarea: HTMLTextAreaElement) {
  const borderHeight = textarea.offsetHeight - textarea.clientHeight
  textarea.style.height = 'auto'
  textarea.style.height = `${String(textarea.scrollHeight + borderHeight)}px`
}

function ReviewThreadReplyTextarea({
  canSave,
  path,
  reply,
  onChange,
}: {
  canSave: boolean
  path: string
  reply: string
  onChange: (reply: string) => void
}) {
  const textareaRef = useRef<HTMLTextAreaElement>(null)

  useLayoutEffect(() => {
    const textarea = textareaRef.current
    if (textarea === null || typeof ResizeObserver === 'undefined') return

    const resizeObserver = new ResizeObserver(() => {
      resizeTextarea(textarea)
    })
    resizeObserver.observe(textarea)
    return () => {
      resizeObserver.disconnect()
    }
  }, [])

  useLayoutEffect(() => {
    const textarea = textareaRef.current
    if (textarea !== null) resizeTextarea(textarea)
  }, [reply])

  return (
    <textarea
      aria-label={`Your reply to ${path}`}
      disabled={!canSave}
      ref={textareaRef}
      rows={Math.max(1, reply.split('\n').length)}
      value={reply}
      onChange={(event) => {
        onChange(event.currentTarget.value)
      }}
    />
  )
}

export function ReviewDocumentPreview({
  summary,
  relatedIssueTitles = {},
  labelSuggestions = [],
  body,
  frontmatter = null,
  mode = 'body',
  disabled = false,
  onFrontmatterChange = () => undefined,
  canSave = true,
  onBodyChange = () => undefined,
}: ReviewDocumentPreviewProps) {
  if (mode === 'frontmatter') {
    return summary?.kind === 'issue_body' || isNewIssueDraft(summary) ? (
      <IssueFrontmatter
        frontmatter={frontmatter}
        relatedIssueTitles={relatedIssueTitles}
        labelSuggestions={labelSuggestions}
        showMilestone={summary?.kind === 'issue_body'}
        disabled={disabled}
        onChange={onFrontmatterChange}
      />
    ) : null
  }

  if (summary?.kind === 'issue_comment') {
    const comment = parseIssueComment(body)
    return (
      <MarkdownMessage
        className="review-document-issue-comment-body"
        unmappedImagePathsAreLocal={false}
      >
        {comment.body}
      </MarkdownMessage>
    )
  }

  if (summary?.kind === 'review_replies') {
    const threads = parseReviewThreads(body)
    if (threads.length === 0) {
      const messages = parseReviewMessages(body)
      return (
        <MarkdownMessage
          className="review-document-body"
          unmappedImagePathsAreLocal={false}
        >
          {messages.length > 0 ? messages.join('\n\n') : body}
        </MarkdownMessage>
      )
    }
    return (
      <div className="review-document-review-threads">
        {threads.map((thread) => (
          <article
            key={thread.id}
            aria-label={thread.path}
            className="review-document-thread"
          >
            <header className="review-document-thread-header">
              <File aria-hidden="true" size={14} />
              <span className="review-document-thread-path">
                {thread.path}
                {thread.line === null ? '' : `:${String(thread.line)}`}
              </span>
              <label className="review-document-thread-resolve">
                <input
                  checked={thread.resolved}
                  disabled={!canSave}
                  type="checkbox"
                  onChange={(event) => {
                    onBodyChange(
                      updateReviewThread(body, thread.id, {
                        resolved: event.currentTarget.checked,
                      }),
                    )
                  }}
                />
                Resolve
              </label>
            </header>
            {thread.diff.length === 0 ? null : (
              <div aria-label="Diff" className="review-document-thread-diff">
                {thread.diff.map((line, index) => (
                  <div
                    key={`${String(index)}-${line.text}`}
                    className={`review-document-diff-line review-document-diff-line--${line.kind}${line.focused ? ' review-document-diff-line--focused' : ''}`}
                  >
                    {line.text}
                  </div>
                ))}
              </div>
            )}
            <div className="review-document-thread-content">
              {thread.comments.map((comment, index) => (
                <div
                  key={`${comment.author}-${comment.createdAt}-${String(index)}`}
                  className="review-document-thread-comment"
                >
                  <span aria-hidden="true" className="review-document-avatar">
                    {initials(comment.author)}
                  </span>
                  <div className="review-document-thread-comment-card">
                    <p className="review-document-thread-comment-meta">
                      <strong>{comment.author}</strong>
                      <span aria-hidden="true"> · </span>
                      <time dateTime={comment.createdAt}>
                        {readableTime(comment.createdAt)}
                      </time>
                    </p>
                    <MarkdownMessage
                      className="review-document-thread-comment-body"
                      unmappedImagePathsAreLocal={false}
                    >
                      {comment.body}
                    </MarkdownMessage>
                  </div>
                </div>
              ))}
              <label className="review-document-thread-reply">
                <span>Your reply</span>
                <ReviewThreadReplyTextarea
                  canSave={canSave}
                  path={thread.path}
                  reply={thread.reply}
                  onChange={(reply) => {
                    onBodyChange(
                      updateReviewThread(body, thread.id, {
                        reply,
                      }),
                    )
                  }}
                />
              </label>
            </div>
          </article>
        ))}
      </div>
    )
  }

  return (
    <MarkdownMessage
      className="review-document-body"
      unmappedImagePathsAreLocal={false}
    >
      {body}
    </MarkdownMessage>
  )
}
