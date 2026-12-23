import '#components/review-document-conflict.css'

import { useMemo } from 'react'

import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import { formatSessionLocalTime } from '#components/format-session-time'
import { diffReviewDocumentLines } from '#components/review-document-conflict-line-diff'
import {
  type ReviewDocumentConflictField,
  reviewDocumentConflictFields,
  type ReviewDocumentPreviousEdit,
} from '#components/review-document-conflict-model'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'
import type { JsonValue } from '#types'

type ConflictDiffProps = {
  baseDocument: ReviewDocumentResponse | null
  frontmatter: JsonValue
  body: string
  latestDocument: ReviewDocumentResponse | null
  latestUpdatedAt?: string | null
  refreshError?: string | null
  onBackToEditing: () => void
  onRetryLatest: () => void
}

export function ConflictDiff({
  baseDocument,
  frontmatter,
  body,
  latestDocument,
  latestUpdatedAt = null,
  refreshError = null,
  onBackToEditing,
  onRetryLatest,
}: ConflictDiffProps) {
  if (baseDocument === null || latestDocument === null) {
    const failed = latestDocument === null && refreshError !== null
    return (
      <section
        className="review-document-conflict"
        aria-label="Draft comparison"
      >
        <header className="review-document-conflict-heading">
          <div>
            <h2>Compare with the latest</h2>
            <p>
              {failed
                ? 'The latest draft is unavailable.'
                : 'The comparison will appear when the latest draft finishes loading.'}
            </p>
          </div>
          <button type="button" onClick={onBackToEditing}>
            Back to editing
          </button>
        </header>
        <div className="review-document-conflict-scroll">
          <p role="status">
            {failed
              ? `Could not load the agent's latest draft: ${refreshError}`
              : "Loading the agent's latest draft…"}
          </p>
          {failed ? (
            <button type="button" onClick={onRetryLatest}>
              Retry latest draft
            </button>
          ) : null}
        </div>
      </section>
    )
  }
  const rows = reviewDocumentConflictFields(
    baseDocument,
    { ...baseDocument, frontmatter, body },
    latestDocument,
  )

  return (
    <section className="review-document-conflict" aria-label="Draft comparison">
      <header className="review-document-conflict-heading">
        <div>
          <h2>Compare with the latest</h2>
          <p>
            <span className="review-document-conflict-version-label--yours">
              Yours
            </span>{' '}
            is what you have here.{' '}
            <span className="review-document-conflict-version-label--latest">
              Latest
            </span>{' '}
            is the file the agent saved at{' '}
            {latestUpdatedAt === null
              ? 'an unknown time'
              : (formatSessionLocalTime(latestUpdatedAt) ?? latestUpdatedAt)}
            .
          </p>
        </div>
        <button type="button" onClick={onBackToEditing}>
          Back to editing
        </button>
      </header>
      <div className="review-document-conflict-scroll">
        {refreshError === null ? null : (
          <p className="review-document-refresh-error" role="status">
            Could not refresh the latest draft. Showing the last successfully
            loaded version: {refreshError}
          </p>
        )}
        <div className="review-document-conflict-table">
          {rows.length === 0 ? (
            <p>No field differences were found.</p>
          ) : (
            rows.map((row) => <ConflictFieldCard key={row.id} row={row} />)
          )}
        </div>
      </div>
    </section>
  )
}
function ConflictFieldCard({ row }: { row: ReviewDocumentConflictField }) {
  const difference = useMemo(
    () => diffReviewDocumentLines(row.yours ?? '', row.latest ?? ''),
    [row.latest, row.yours],
  )
  const yoursLines =
    row.yours === null
      ? []
      : difference
          .filter((line) => line.kind === 'removed')
          .map((line) => line.text)
  const latestLines =
    row.latest === null
      ? []
      : difference
          .filter((line) => line.kind === 'added')
          .map((line) => line.text)
  const who = row.latestChanged
    ? row.latest === null
      ? 'The agent removed this'
      : row.yoursChanged
        ? 'You changed this'
        : 'The agent changed this'
    : 'You changed this'
  const source = who === 'You changed this' ? 'yours' : 'latest'
  const kept = row.keepSource === 'yours' ? 'Yours' : 'Latest'

  return (
    <article className="review-document-conflict-row">
      <header>
        <strong>{row.field}</strong>
        <span
          className={`review-document-conflict-actor review-document-conflict-actor--${source}`}
        >
          <i aria-hidden="true" />
          <span>
            {who} · Keep will use {kept}
          </span>
        </span>
      </header>
      <div className="review-document-conflict-values">
        <ConflictValue
          source="yours"
          lines={yoursLines}
          missing="(not in your version)"
        />
        <ConflictValue
          source="latest"
          lines={latestLines}
          missing={
            row.latestChanged && row.latest === null
              ? '(removed in the latest)'
              : '(not in the latest)'
          }
        />
      </div>
    </article>
  )
}

function ConflictValue({
  source,
  lines,
  missing,
}: {
  source: 'yours' | 'latest'
  lines: readonly string[]
  missing: string
}) {
  return (
    <div
      className={`review-document-conflict-value review-document-conflict-value--${source}`}
    >
      <strong>{source === 'yours' ? 'Yours' : 'Latest'}</strong>
      <div className="review-document-conflict-value-content">
        {lines.length === 0 ? (
          <span className="review-document-conflict-missing">{missing}</span>
        ) : (
          lines.map((line, index) => (
            <span className="review-document-conflict-line" key={String(index)}>
              {line.length === 0 ? '\u00a0' : line}
            </span>
          ))
        )}
      </div>
    </div>
  )
}

export function ConflictDiffActions({
  isMobile,
  onKeepMyVersion,
  onUseLatestAndReedit,
}: {
  isMobile: boolean
  onKeepMyVersion: () => void
  onUseLatestAndReedit: () => void
}) {
  return (
    <footer className="review-document-conflict-actions" data-mobile={isMobile}>
      <div>
        <button type="button" onClick={onUseLatestAndReedit}>
          Use latest and re-edit
        </button>
        <button type="button" onClick={onKeepMyVersion}>
          Keep my version
        </button>
      </div>
      <p>
        Keep my version saves yours over the agent&apos;s changes. Use latest
        and re-edit loads the agent&apos;s file and keeps your edits to copy
        from.
      </p>
    </footer>
  )
}

export function PreviousReviewDocumentEdits({
  edits,
  loadedAt = null,
  dismissed = false,
  onDismiss = () => undefined,
}: {
  edits: readonly ReviewDocumentPreviousEdit[]
  loadedAt?: string | null
  dismissed?: boolean
  onDismiss?: () => void
}) {
  if (edits.length === 0) return null
  return (
    <section
      className="review-document-previous-edits"
      aria-label="Your previous edits"
    >
      {dismissed ? null : (
        <header className="review-document-reedit-heading" role="status">
          <span>
            {loadedAt === null
              ? 'Loaded the latest. Your edits from before:'
              : `Loaded the latest at ${formatSessionLocalTime(loadedAt) ?? loadedAt}. Your edits from before:`}
          </span>
          <button type="button" onClick={onDismiss}>
            Dismiss
          </button>
        </header>
      )}
      <ul>
        {edits.map((edit, index) => (
          <PreviousEdit
            key={`${edit.field}:${String(index)}`}
            edit={edit}
            editNumber={index + 1}
          />
        ))}
      </ul>
    </section>
  )
}

function PreviousEdit({
  edit,
  editNumber,
}: {
  edit: ReviewDocumentPreviousEdit
  editNumber: number
}) {
  const changedLines = useMemo(
    () =>
      edit.isBodySection === true
        ? diffReviewDocumentLines(edit.before ?? '', edit.value).filter(
            (line) => line.kind !== 'context',
          )
        : [],
    [edit.before, edit.isBodySection, edit.value],
  )
  const addedBodyLines = changedLines
    .filter((line) => line.kind === 'added')
    .map((line) => line.text)
  const bodyCopyValue =
    addedBodyLines.length === 0
      ? ''
      : addedBodyLines.every((line) => line.length === 0)
        ? '\n'.repeat(addedBodyLines.length)
        : addedBodyLines.join('\n')
  const copyValue =
    edit.isBodySection === true
      ? edit.field === 'Body order'
        ? edit.value
        : bodyCopyValue
      : edit.value
  const { status, copy } = useCopyToClipboard(copyValue)
  return (
    <li>
      <div>
        <strong>{edit.field}</strong>
        {edit.sectionOrder === undefined ? null : (
          <span className="review-document-previous-edit-order">
            Your section order: {edit.sectionOrder.join(' → ')}
          </span>
        )}
        {edit.isBodySection === true ? (
          <pre>
            {changedLines.map((line, index) => {
              const text = line.text.length === 0 ? '\u00a0' : line.text
              const className =
                line.kind === 'removed'
                  ? 'review-document-previous-edit-line review-document-previous-edit-line--removed'
                  : 'review-document-previous-edit-line'
              return line.kind === 'removed' ? (
                <del className={className} key={String(index)}>
                  {text}
                </del>
              ) : (
                <span className={className} key={String(index)}>
                  {text}
                </span>
              )
            })}
          </pre>
        ) : (
          <pre>{edit.value}</pre>
        )}
      </div>
      {copyValue.length === 0 ? null : (
        <button
          className="review-document-previous-edit-copy"
          type="button"
          aria-label={
            status === 'copied'
              ? `Copied ${edit.field} edit ${String(editNumber)}`
              : status === 'failed'
                ? `Could not copy ${edit.field} edit ${String(editNumber)}`
                : `Copy ${edit.field} edit ${String(editNumber)}`
          }
          title={`Copy ${edit.field}`}
          onClick={copy}
        >
          Copy
        </button>
      )}
      {status === 'idle' ? null : (
        <span className="sr-only" role="status">
          {status === 'copied'
            ? `${edit.field} copied`
            : `Could not copy ${edit.field}`}
        </span>
      )}
    </li>
  )
}
