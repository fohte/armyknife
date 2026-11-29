import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import type { ReviewDocumentState } from '#components/review-document-operation'
import type { JsonValue } from '#types'

export type ReviewDocumentPreviousEdit = {
  field: string
  value: string
}

export function keepReviewDocumentEditsOnLatest(
  state: ReviewDocumentState,
): ReviewDocumentState {
  const base = state.loadedDocument
  const latest = state.latestDocument
  const edited = state.document
  if (base === null || latest == null || edited === null) return state
  return {
    ...state,
    document: {
      ...latest,
      frontmatter: mergeEditedJson(
        base.frontmatter,
        edited.frontmatter,
        latest.frontmatter,
      ),
      body: edited.body === base.body ? latest.body : edited.body,
    },
    loadedDocument: latest,
    latestDocument: null,
    latestUpdatedAt: null,
    prConflictPending: false,
    newerVersionAvailable: false,
    conflictView: 'none',
    previousEdits: [],
    syncedAt: null,
    saveStatus: 'idle',
    saveError: null,
  }
}

export function reviewDocumentPreviousEdits(
  base: ReviewDocumentResponse,
  edited: ReviewDocumentResponse,
): ReviewDocumentPreviousEdit[] {
  const edits = flattenReviewDocumentEdits(
    base.frontmatter,
    edited.frontmatter,
    'frontmatter',
  )
  if (base.body !== edited.body) {
    edits.push({ field: 'body', value: edited.body })
  }
  return edits
}

function mergeEditedJson(
  base: JsonValue,
  edited: JsonValue,
  latest: JsonValue,
): JsonValue {
  if (JSON.stringify(base) === JSON.stringify(edited)) return latest
  if (!isRecord(base) || !isRecord(edited) || !isRecord(latest)) return edited
  const merged: Record<string, JsonValue> = {}
  const keys = new Set([
    ...Object.keys(base),
    ...Object.keys(edited),
    ...Object.keys(latest),
  ])
  for (const key of keys) {
    const hasBase = Object.hasOwn(base, key)
    const hasEdited = Object.hasOwn(edited, key)
    const hasLatest = Object.hasOwn(latest, key)
    const baseValue = base[key]
    const editedValue = edited[key]
    const latestValue = latest[key]
    if (!hasEdited && hasBase) continue
    if (!hasEdited && hasLatest && latestValue !== undefined) {
      merged[key] = latestValue
      continue
    }
    if (!hasBase && hasEdited && editedValue !== undefined) {
      merged[key] = editedValue
      continue
    }
    if (
      hasBase &&
      hasEdited &&
      hasLatest &&
      baseValue !== undefined &&
      editedValue !== undefined &&
      latestValue !== undefined
    ) {
      merged[key] = mergeEditedJson(baseValue, editedValue, latestValue)
    } else if (hasEdited && editedValue !== undefined) {
      merged[key] = editedValue
    }
  }
  return merged
}

function flattenReviewDocumentEdits(
  base: JsonValue,
  edited: JsonValue,
  path: string,
): ReviewDocumentPreviousEdit[] {
  if (JSON.stringify(base) === JSON.stringify(edited)) return []
  if (isRecord(base) && isRecord(edited)) {
    const keys = new Set([...Object.keys(base), ...Object.keys(edited)])
    return [...keys].flatMap((key) => {
      const hasBase = Object.hasOwn(base, key)
      const hasEdited = Object.hasOwn(edited, key)
      const baseValue = base[key]
      const editedValue = edited[key]
      if (!hasEdited) return [{ field: `${path}.${key}`, value: '(removed)' }]
      if (!hasBase && editedValue !== undefined) {
        return [
          {
            field: `${path}.${key}`,
            value: formatPreviousEdit(editedValue),
          },
        ]
      }
      if (baseValue === undefined || editedValue === undefined) return []
      return flattenReviewDocumentEdits(
        baseValue,
        editedValue,
        `${path}.${key}`,
      )
    })
  }
  return [{ field: path, value: formatPreviousEdit(edited) }]
}

function formatPreviousEdit(value: JsonValue) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2)
}

function isRecord(value: JsonValue): value is { [key: string]: JsonValue } {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}
