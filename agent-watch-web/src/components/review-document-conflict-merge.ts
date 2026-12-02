import type { ReviewDocumentState } from '#components/review-document-operation'
import type { JsonValue } from '#types'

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
      body: mergeEditedBody(base.body, edited.body, latest.body),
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

export function mergeEditedBody(base: string, edited: string, latest: string) {
  return edited === base ? latest : edited
}

export function mergeEditedJson(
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

export function formatJson(value: JsonValue) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2)
}

export function isRecord(
  value: JsonValue | undefined,
): value is { [key: string]: JsonValue } {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}
