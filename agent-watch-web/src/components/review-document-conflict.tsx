import '#components/review-document-conflict.css'

import { CodeBlockCopyButton } from '#components/code-block-copy-button'
import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import type { ReviewDocumentPreviousEdit } from '#components/review-document-conflict-model'
import { useCopyToClipboard } from '#components/use-copy-to-clipboard'
import type { JsonValue } from '#types'

type ConflictDiffProps = {
  frontmatter: JsonValue
  body: string
  latestDocument: ReviewDocumentResponse | null
  onBackToEditing: () => void
  onKeepMyVersion: () => void
  onUseLatestAndReedit: () => void
}

type DiffRow = { field: string; mine: string; latest: string }

export function ConflictDiff({
  frontmatter,
  body,
  latestDocument,
  onBackToEditing,
  onKeepMyVersion,
  onUseLatestAndReedit,
}: ConflictDiffProps) {
  if (latestDocument === null) {
    return (
      <section
        className="review-document-conflict"
        aria-label="Draft comparison"
      >
        <p role="status">Loading the agent's latest draft…</p>
        <button type="button" onClick={onBackToEditing}>
          Back to editing
        </button>
      </section>
    )
  }
  const rows = diffJsonValues(
    frontmatter,
    latestDocument.frontmatter,
    'frontmatter',
  )
  if (body !== latestDocument.body) {
    rows.push({ field: 'body', mine: body, latest: latestDocument.body })
  }

  return (
    <section className="review-document-conflict" aria-label="Draft comparison">
      <header className="review-document-conflict-heading">
        <div>
          <h2>Draft was rewritten</h2>
          <p>Compare your edits with the agent's latest draft.</p>
        </div>
        <button type="button" onClick={onBackToEditing}>
          Back to editing
        </button>
      </header>
      <div className="review-document-conflict-table">
        <div className="review-document-conflict-columns" aria-hidden="true">
          <span>Field</span>
          <span>Your version</span>
          <span>Agent's latest</span>
        </div>
        {rows.length === 0 ? (
          <p>No field differences were found.</p>
        ) : (
          rows.map((row) => (
            <article className="review-document-conflict-row" key={row.field}>
              <strong>{row.field}</strong>
              <pre>{row.mine}</pre>
              <pre>{row.latest}</pre>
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
}: {
  edits: readonly ReviewDocumentPreviousEdit[]
}) {
  if (edits.length === 0) return null
  return (
    <section
      className="review-document-previous-edits"
      aria-label="Your previous edits"
    >
      <h2>Your previous edits</h2>
      <ul>
        {edits.map((edit) => (
          <PreviousEdit key={edit.field} edit={edit} />
        ))}
      </ul>
    </section>
  )
}

function PreviousEdit({ edit }: { edit: ReviewDocumentPreviousEdit }) {
  const { status, copy } = useCopyToClipboard(edit.value)
  return (
    <li>
      <div>
        <strong>{edit.field}</strong>
        <pre>{edit.value}</pre>
      </div>
      <CodeBlockCopyButton status={status} onCopy={copy} />
    </li>
  )
}

function diffJsonValues(
  mine: JsonValue,
  latest: JsonValue,
  path: string,
): DiffRow[] {
  if (JSON.stringify(mine) === JSON.stringify(latest)) return []
  if (isRecord(mine) && isRecord(latest)) {
    const keys = new Set([...Object.keys(mine), ...Object.keys(latest)])
    return [...keys].flatMap((key) => {
      const mineHasKey = Object.hasOwn(mine, key)
      const latestHasKey = Object.hasOwn(latest, key)
      const mineValue = mine[key]
      const latestValue = latest[key]
      if (!mineHasKey || !latestHasKey) {
        return [
          {
            field: `${path}.${key}`,
            mine:
              mineHasKey && mineValue !== undefined
                ? formatJson(mineValue)
                : '(removed)',
            latest:
              latestHasKey && latestValue !== undefined
                ? formatJson(latestValue)
                : '(removed)',
          },
        ]
      }
      if (mineValue === undefined || latestValue === undefined) return []
      return diffJsonValues(mineValue, latestValue, `${path}.${key}`)
    })
  }
  return [{ field: path, mine: formatJson(mine), latest: formatJson(latest) }]
}

function isRecord(value: JsonValue): value is { [key: string]: JsonValue } {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function formatJson(value: JsonValue) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2)
}
