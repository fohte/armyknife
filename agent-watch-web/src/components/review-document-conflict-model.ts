import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import type { ReviewDocumentState } from '#components/review-document-operation'
import type { JsonValue } from '#types'

export type ReviewDocumentPreviousEdit = {
  field: string
  value: string
}

export type ReviewDocumentFieldChange = {
  field: string
  before: string
  after: string
}

export type ReviewDocumentConflictField = {
  field: string
  yours: string
  latest: string
  yoursChanged: boolean
  latestChanged: boolean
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
  const edits = reviewDocumentFieldChanges(
    base.frontmatter,
    edited.frontmatter,
    'frontmatter',
  ).map(({ field, after }) => ({ field, value: after }))
  if (base.body !== edited.body) {
    edits.push({ field: 'body', value: edited.body })
  }
  return edits
}

export function reviewDocumentFieldChanges(
  before: JsonValue,
  after: JsonValue,
  path: string,
): ReviewDocumentFieldChange[] {
  if (JSON.stringify(before) === JSON.stringify(after)) return []
  if (isRecord(before) && isRecord(after)) {
    const keys = new Set([...Object.keys(before), ...Object.keys(after)])
    return [...keys].flatMap((key) => {
      const hasBefore = Object.hasOwn(before, key)
      const hasAfter = Object.hasOwn(after, key)
      const beforeValue = before[key]
      const afterValue = after[key]
      if (!hasBefore || !hasAfter) {
        return [
          {
            field: `${path}.${key}`,
            before:
              hasBefore && beforeValue !== undefined
                ? formatJson(beforeValue)
                : '(removed)',
            after:
              hasAfter && afterValue !== undefined
                ? formatJson(afterValue)
                : '(removed)',
          },
        ]
      }
      if (beforeValue === undefined || afterValue === undefined) return []
      return reviewDocumentFieldChanges(
        beforeValue,
        afterValue,
        `${path}.${key}`,
      )
    })
  }
  return [{ field: path, before: formatJson(before), after: formatJson(after) }]
}

export function reviewDocumentConflictFields(
  base: ReviewDocumentResponse,
  yours: ReviewDocumentResponse,
  latest: ReviewDocumentResponse,
): ReviewDocumentConflictField[] {
  const rows: ReviewDocumentConflictField[] = []
  appendConflictFields(
    base.frontmatter,
    yours.frontmatter,
    latest.frontmatter,
    'frontmatter',
    rows,
  )
  if (base.body !== yours.body || base.body !== latest.body) {
    rows.push({
      field: 'body',
      yours: yours.body,
      latest: latest.body,
      yoursChanged: base.body !== yours.body,
      latestChanged: base.body !== latest.body,
    })
  }
  return rows
}

function appendConflictFields(
  base: JsonValue | undefined,
  yours: JsonValue | undefined,
  latest: JsonValue | undefined,
  path: string,
  rows: ReviewDocumentConflictField[],
) {
  const values = [base, yours, latest]
  const canRecurse = values.every(
    (value) => value === undefined || isRecord(value),
  )
  const keys = new Set(
    values.flatMap((value) => (isRecord(value) ? Object.keys(value) : [])),
  )
  if (canRecurse && keys.size > 0) {
    for (const key of keys) {
      appendConflictFields(
        isRecord(base) ? base[key] : undefined,
        isRecord(yours) ? yours[key] : undefined,
        isRecord(latest) ? latest[key] : undefined,
        `${path}.${key}`,
        rows,
      )
    }
    return
  }

  const yoursChanged = jsonValuesEqual(base, yours) === false
  const latestChanged = jsonValuesEqual(base, latest) === false
  if (!yoursChanged && !latestChanged) return
  rows.push({
    field: path,
    yours: formatConflictValue(yours),
    latest: formatConflictValue(latest),
    yoursChanged,
    latestChanged,
  })
}

function jsonValuesEqual(
  left: JsonValue | undefined,
  right: JsonValue | undefined,
) {
  if (left === undefined || right === undefined) return left === right
  if (JSON.stringify(left) === JSON.stringify(right)) return true
  if (!isRecord(left) || !isRecord(right)) return false

  const keys = Object.keys(left)
  return (
    keys.length === Object.keys(right).length &&
    keys.every((key) => {
      const leftValue = left[key]
      const rightValue = right[key]
      return (
        leftValue !== undefined &&
        rightValue !== undefined &&
        jsonValuesEqual(leftValue, rightValue) === true
      )
    })
  )
}

function formatConflictValue(value: JsonValue | undefined) {
  return value === undefined ? '(removed)' : formatJson(value)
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
    if (hasBase && hasEdited && !hasLatest) {
      if (
        baseValue !== undefined &&
        editedValue !== undefined &&
        JSON.stringify(baseValue) !== JSON.stringify(editedValue)
      ) {
        const projectedValue = projectEditedJson(baseValue, editedValue)
        if (projectedValue !== undefined) merged[key] = projectedValue
      }
      continue
    }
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

function projectEditedJson(
  base: JsonValue,
  edited: JsonValue,
): JsonValue | undefined {
  if (JSON.stringify(base) === JSON.stringify(edited)) return undefined
  if (!isRecord(base) || !isRecord(edited)) return edited

  const projected: Record<string, JsonValue> = {}
  for (const key of Object.keys(edited)) {
    const baseValue = base[key]
    const editedValue = edited[key]
    if (editedValue === undefined) continue
    if (baseValue === undefined) {
      projected[key] = editedValue
      continue
    }
    const changedValue = projectEditedJson(baseValue, editedValue)
    if (changedValue !== undefined) projected[key] = changedValue
  }
  return Object.keys(projected).length === 0 ? undefined : projected
}

function formatJson(value: JsonValue) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2)
}

function isRecord(value: JsonValue): value is { [key: string]: JsonValue } {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}
