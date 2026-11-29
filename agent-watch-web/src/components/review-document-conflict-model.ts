import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import { areJsonValuesEqual } from '#components/json-value-equality'
import type { ReviewDocumentState } from '#components/review-document-operation'
import type { JsonValue } from '#types'

export type ReviewDocumentPreviousEdit = {
  field: string
  value: string
  before?: string
  isBodySection?: boolean
  sectionOrder?: readonly string[]
}

export type ReviewDocumentFieldChange = {
  field: string
  before: string
  after: string
}

export type ReviewDocumentConflictField = {
  id: string
  field: string
  base: string | null
  yours: string | null
  latest: string | null
  yoursChanged: boolean
  latestChanged: boolean
  keepSource: 'yours' | 'latest'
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

export function reviewDocumentPreviousEdits(
  base: ReviewDocumentResponse,
  edited: ReviewDocumentResponse,
): ReviewDocumentPreviousEdit[] {
  const edits: ReviewDocumentPreviousEdit[] = reviewDocumentFieldChanges(
    base.frontmatter,
    edited.frontmatter,
    'frontmatter',
  ).flatMap(({ field, after }) => {
    const displayField = displayPreviousEditField(field)
    return displayField === null ? [] : [{ field: displayField, value: after }]
  })
  if (base.body !== edited.body) {
    const beforeSections = splitBodySections(base.body)
    const afterSections = splitBodySections(edited.body)
    const beforeById = indexBodySections(beforeSections)
    const afterById = indexBodySections(afterSections)
    const beforeOrder = sectionOrderValue(beforeSections)
    const afterOrder = sectionOrderValue(afterSections)
    const sectionSequenceChanged = beforeOrder !== afterOrder
    const orderChanged =
      sectionSequenceChanged &&
      hasSameSectionMembership(beforeSections, afterSections)
    const sharedSectionOrderChanged = hasSharedSectionOrderChanged(
      beforeSections,
      afterSections,
    )
    const sectionIds = new Set([
      ...beforeSections.map(({ id }) => id),
      ...afterSections.map(({ id }) => id),
    ])
    for (const id of sectionIds) {
      const before = beforeById.get(id)
      const after = afterById.get(id)
      const beforeContent =
        before === undefined
          ? undefined
          : normalizeSectionContent(before.content, sectionSequenceChanged)
      const afterContent =
        after === undefined
          ? undefined
          : normalizeSectionContent(after.content, sectionSequenceChanged)
      if (beforeContent === afterContent) continue
      const section = after ?? before
      if (section === undefined) continue
      edits.push({
        field: section.field,
        value: afterContent ?? '',
        before: beforeContent ?? '',
        isBodySection: true,
      })
    }
    if (orderChanged) {
      edits.push({
        field: 'Body order',
        value: afterOrder,
        before: beforeOrder,
        isBodySection: true,
      })
    } else if (sharedSectionOrderChanged) {
      const bodyEditIndex = edits.findIndex(
        ({ isBodySection }) => isBodySection === true,
      )
      const bodyEdit = edits[bodyEditIndex]
      if (bodyEdit !== undefined) {
        edits[bodyEditIndex] = {
          ...bodyEdit,
          sectionOrder: afterSections.map(({ field }) => field),
        }
      }
    }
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
  const mergedFrontmatter = mergeEditedJson(
    base.frontmatter,
    yours.frontmatter,
    latest.frontmatter,
  )
  appendConflictFields(
    base.frontmatter,
    yours.frontmatter,
    latest.frontmatter,
    mergedFrontmatter,
    'frontmatter',
    rows,
  )
  const baseSections = splitBodySections(base.body)
  const yoursSections = splitBodySections(yours.body)
  const latestSections = splitBodySections(latest.body)
  const mergedBody = mergeEditedBody(base.body, yours.body, latest.body)
  const mergedSections = splitBodySections(mergedBody)
  const baseById = indexBodySections(baseSections)
  const yoursById = indexBodySections(yoursSections)
  const latestById = indexBodySections(latestSections)
  const mergedById = indexBodySections(mergedSections)
  const baseOrder = sectionOrderValue(baseSections)
  const yoursOrder = sectionOrderValue(yoursSections)
  const latestOrder = sectionOrderValue(latestSections)
  const mergedOrder = sectionOrderValue(mergedSections)
  const sectionSequenceChanged =
    baseOrder !== yoursOrder || baseOrder !== latestOrder
  const orderChanged =
    sectionSequenceChanged &&
    hasSameSectionMembership(baseSections, yoursSections) &&
    hasSameSectionMembership(baseSections, latestSections)
  const sectionIds = new Set([
    ...baseSections.map(({ id }) => id),
    ...yoursSections.map(({ id }) => id),
    ...latestSections.map(({ id }) => id),
    ...mergedSections.map(({ id }) => id),
  ])
  for (const id of sectionIds) {
    const baseSection = baseById.get(id)
    const yoursSection = yoursById.get(id)
    const latestSection = latestById.get(id)
    const mergedSection = mergedById.get(id)
    const baseValue =
      baseSection === undefined
        ? undefined
        : normalizeSectionContent(baseSection.content, sectionSequenceChanged)
    const yoursValue =
      yoursSection === undefined
        ? undefined
        : normalizeSectionContent(yoursSection.content, sectionSequenceChanged)
    const latestValue =
      latestSection === undefined
        ? undefined
        : normalizeSectionContent(latestSection.content, sectionSequenceChanged)
    const yoursChanged = baseValue !== yoursValue
    const latestChanged = baseValue !== latestValue
    if (!yoursChanged && !latestChanged) continue
    if (yoursValue === latestValue) continue
    const section = yoursSection ?? latestSection ?? baseSection
    if (section === undefined) continue
    rows.push({
      id: section.id,
      field: section.field,
      base: baseValue ?? null,
      yours: yoursValue ?? null,
      latest: latestValue ?? null,
      yoursChanged,
      latestChanged,
      keepSource: sameBodySectionValue(
        mergedSection,
        yoursSection,
        sectionSequenceChanged,
      )
        ? 'yours'
        : 'latest',
    })
  }
  const yoursReordered = baseOrder !== yoursOrder
  const latestReordered = baseOrder !== latestOrder
  if (orderChanged && yoursOrder !== latestOrder) {
    rows.push({
      id: 'body-order',
      field: 'Body order',
      base: baseOrder || null,
      yours: yoursOrder || null,
      latest: latestOrder || null,
      yoursChanged: yoursReordered,
      latestChanged: latestReordered,
      keepSource: mergedOrder === yoursOrder ? 'yours' : 'latest',
    })
  }
  return rows
}

function indexBodySections(
  sections: ReturnType<typeof splitBodySections>,
): Map<string, ReturnType<typeof splitBodySections>[number]> {
  return new Map(sections.map((section) => [section.id, section]))
}

function sectionOrderValue(sections: ReturnType<typeof splitBodySections>) {
  return sections.map(({ field }) => field).join('\n')
}

function hasSameSectionMembership(
  left: ReturnType<typeof splitBodySections>,
  right: ReturnType<typeof splitBodySections>,
) {
  if (left.length !== right.length) return false
  const leftFields = left.map(({ field }) => field).sort()
  const rightFields = right.map(({ field }) => field).sort()
  return leftFields.every((field, index) => field === rightFields[index])
}

function hasSharedSectionOrderChanged(
  before: ReturnType<typeof splitBodySections>,
  after: ReturnType<typeof splitBodySections>,
) {
  const afterIds = new Set(after.map(({ id }) => id))
  const beforeIds = new Set(before.map(({ id }) => id))
  const beforeSharedOrder = before
    .filter(({ id }) => afterIds.has(id))
    .map(({ id }) => id)
  const afterSharedOrder = after
    .filter(({ id }) => beforeIds.has(id))
    .map(({ id }) => id)
  return beforeSharedOrder.some((id, index) => id !== afterSharedOrder[index])
}

function normalizeSectionContent(value: string, sequenceChanged: boolean) {
  return sequenceChanged ? value.replace(/\n+$/u, '') : value
}

function sameBodySectionValue(
  left: ReturnType<typeof splitBodySections>[number] | undefined,
  right: ReturnType<typeof splitBodySections>[number] | undefined,
  normalize: boolean,
) {
  if (left === undefined || right === undefined) return left === right
  return (
    normalizeSectionContent(left.content, normalize) ===
    normalizeSectionContent(right.content, normalize)
  )
}

function mergeEditedBody(base: string, edited: string, latest: string) {
  return edited === base ? latest : edited
}

function appendConflictFields(
  base: JsonValue | undefined,
  yours: JsonValue | undefined,
  latest: JsonValue | undefined,
  merged: JsonValue | undefined,
  path: string,
  rows: ReviewDocumentConflictField[],
) {
  const values = [base, yours, latest, merged]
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
        isRecord(merged) ? merged[key] : undefined,
        `${path}.${key}`,
        rows,
      )
    }
    return
  }

  const yoursChanged = !areJsonValuesEqual(base, yours)
  const latestChanged = !areJsonValuesEqual(base, latest)
  if (!yoursChanged && !latestChanged) return
  if (areJsonValuesEqual(yours, latest)) return
  const field = displayFrontmatterField(path)
  if (field === null) return
  rows.push({
    id: path,
    field,
    base: formatConflictValue(base),
    yours: formatConflictValue(yours),
    latest: formatConflictValue(latest),
    yoursChanged,
    latestChanged,
    keepSource: areJsonValuesEqual(merged, yours) ? 'yours' : 'latest',
  })
}

function formatConflictValue(value: JsonValue | undefined): string | null {
  return value === undefined ? null : formatJson(value)
}

function displayFrontmatterField(path: string): string | null {
  if (path === 'frontmatter.steps' || path.startsWith('frontmatter.steps.')) {
    return null
  }
  return path.startsWith('frontmatter.')
    ? path.slice('frontmatter.'.length)
    : path
}

function displayPreviousEditField(path: string): string | null {
  return path === 'frontmatter.title'
    ? 'PR title'
    : displayFrontmatterField(path)
}

function splitBodySections(body: string) {
  const sections: Array<{ id: string; field: string; content: string }> = []
  let field = 'Body'
  let id = 'body'
  let lines: string[] = []
  let hasHeading = false
  const headingCounts = new Map<string, number>()
  const saveSection = () => {
    sections.push({ id, field, content: lines.join('\n') })
  }

  for (const line of body.split(/\r?\n/u)) {
    if (line.startsWith('## ') && line.slice(3).trim().length > 0) {
      if (hasHeading || lines.length > 0) saveSection()
      field = `## ${line.slice(3).trim()}`
      const count = (headingCounts.get(field) ?? 0) + 1
      headingCounts.set(field, count)
      id = `body:${field}:${String(count)}`
      lines = []
      hasHeading = true
    } else {
      lines.push(line)
    }
  }
  if (hasHeading || lines.length > 0) saveSection()
  return sections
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

function isRecord(
  value: JsonValue | undefined,
): value is { [key: string]: JsonValue } {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}
