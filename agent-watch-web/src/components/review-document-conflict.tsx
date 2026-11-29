import '#components/review-document-conflict.css'

import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import {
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
  onKeepMyVersion: () => void
  onUseLatestAndReedit: () => void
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
  onKeepMyVersion,
  onUseLatestAndReedit,
}: ConflictDiffProps) {
  if (baseDocument === null || latestDocument === null) {
    return (
      <section
        className="review-document-conflict"
        aria-label="Draft comparison"
      >
        <p role="status">
          {refreshError === null
            ? 'Loading the comparison…'
            : `Could not load the agent's latest draft: ${refreshError}`}
        </p>
        {refreshError === null ? null : (
          <button type="button" onClick={onRetryLatest}>
            Retry latest draft
          </button>
        )}
        <button type="button" onClick={onBackToEditing}>
          Back to editing
        </button>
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
            {latestUpdatedAt === null
              ? 'The draft changed since it was opened.'
              : `Updated by the agent at ${formatConflictTime(latestUpdatedAt)}`}
          </p>
        </div>
        <button type="button" onClick={onBackToEditing}>
          Back to editing
        </button>
      </header>
      <div
        className="review-document-conflict-legend"
        role="group"
        aria-label="Change sources"
      >
        <span>
          <i
            className="review-document-conflict-dot review-document-conflict-dot--yours"
            aria-hidden="true"
          />
          Yours
        </span>
        <span>
          <i
            className="review-document-conflict-dot review-document-conflict-dot--latest"
            aria-hidden="true"
          />
          Latest
        </span>
      </div>
      <div className="review-document-conflict-table">
        <div className="review-document-conflict-columns" aria-hidden="true">
          <span>Field</span>
          <span>Yours</span>
          <span>Latest</span>
        </div>
        {rows.length === 0 ? (
          <p>No field differences were found.</p>
        ) : (
          rows.map((row) => (
            <article className="review-document-conflict-row" key={row.field}>
              <strong>{row.field}</strong>
              <div className="review-document-conflict-value">
                {row.yoursChanged ? (
                  <span
                    className="review-document-conflict-dot review-document-conflict-dot--yours"
                    aria-label="Changed by you"
                    role="img"
                    title="Changed by you"
                  />
                ) : null}
                <pre>{row.yours}</pre>
              </div>
              <div className="review-document-conflict-value">
                {row.latestChanged ? (
                  <span
                    className="review-document-conflict-dot review-document-conflict-dot--latest"
                    aria-label="Changed by the agent"
                    role="img"
                    title="Changed by the agent"
                  />
                ) : null}
                <pre>{row.latest}</pre>
              </div>
            </article>
          ))
        )}
      </div>
      <div className="review-document-conflict-actions">
        <button type="button" onClick={onUseLatestAndReedit}>
          Use latest and re-edit
        </button>
        <button type="button" onClick={onKeepMyVersion}>
          Keep my version
        </button>
      </div>
    </section>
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
    <>
      {dismissed ? null : (
        <div className="review-document-reedit-band" role="status">
          <span>
            <i className="review-document-reedit-dot" aria-hidden="true" />
            {loadedAt === null
              ? 'Loaded the latest'
              : `Loaded the latest at ${formatConflictTime(loadedAt)}`}
          </span>
          <button type="button" onClick={onDismiss}>
            Dismiss
          </button>
        </div>
      )}
      <section
        className="review-document-previous-edits"
        aria-label="Your previous edits"
      >
        <h2>Your previous edits</h2>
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
    </>
  )
}

function PreviousEdit({
  edit,
  editNumber,
}: {
  edit: ReviewDocumentPreviousEdit
  editNumber: number
}) {
  const { status, copy } = useCopyToClipboard(edit.value)
  return (
    <li>
      <div>
        <strong>{edit.field}</strong>
        <pre>{edit.value}</pre>
      </div>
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

function formatConflictTime(value: string) {
  const date = new Date(value)
  return Number.isNaN(date.getTime())
    ? value
    : date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
}
