export type ReviewDocumentSummary = {
  id: string
  kind: 'pr_draft' | 'issue_comment' | 'issue_body' | 'review_replies' | 'draft'
  target: {
    path?: string
    repository?: string
    branch?: string
    issueNumber?: number
    pullRequestNumber?: number
    pullRequestLookupUnavailable?: boolean
    title?: string
    threadCount?: number
  }
  startedAt?: number
  canSave: boolean
  canFinish: boolean
}

type DocumentTarget = Pick<ReviewDocumentSummary, 'kind' | 'target'>

export function isNewIssueDraft(summary: DocumentTarget | undefined): boolean {
  return summary?.kind === 'draft' && summary.target.repository !== undefined
}

export function kindLabel(summary: DocumentTarget) {
  if (isNewIssueDraft(summary)) return 'New issue'
  switch (summary.kind) {
    case 'pr_draft':
      return 'PR draft'
    case 'issue_comment':
      return 'Issue comment'
    case 'issue_body':
      return 'Issue'
    case 'review_replies':
      return 'Review replies'
    case 'draft':
      return 'Draft'
  }
}

export function targetLabel(summary: DocumentTarget) {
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

export function shortTargetLabel(summary: DocumentTarget) {
  const { target } = summary
  switch (summary.kind) {
    case 'pr_draft':
      return target.branch ?? target.repository ?? ''
    case 'issue_comment':
    case 'issue_body':
      return target.issueNumber === undefined
        ? (target.repository ?? '')
        : `#${String(target.issueNumber)}`
    case 'review_replies':
      return target.pullRequestNumber === undefined
        ? 'Review replies'
        : `PR #${String(target.pullRequestNumber)}`
    case 'draft':
      return target.path?.split('/').at(-1) ?? target.repository ?? 'Draft'
  }
}

export type ReviewDocumentSummariesState =
  | { status: 'ready'; summaries: ReviewDocumentSummary[] }
  | { status: 'unavailable'; error: string }

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isReviewDocumentSummaryList(
  value: unknown,
): value is ReviewDocumentSummary[] {
  return (
    Array.isArray(value) &&
    value.every(
      (item) =>
        isRecord(item) &&
        typeof item['id'] === 'string' &&
        (item['kind'] === 'pr_draft' ||
          item['kind'] === 'issue_comment' ||
          item['kind'] === 'issue_body' ||
          item['kind'] === 'review_replies' ||
          item['kind'] === 'draft') &&
        isRecord(item['target']) &&
        (item['target']['path'] === undefined ||
          typeof item['target']['path'] === 'string') &&
        (item['target']['repository'] === undefined ||
          typeof item['target']['repository'] === 'string') &&
        (item['target']['branch'] === undefined ||
          typeof item['target']['branch'] === 'string') &&
        (item['target']['issueNumber'] === undefined ||
          typeof item['target']['issueNumber'] === 'number') &&
        (item['target']['pullRequestNumber'] === undefined ||
          typeof item['target']['pullRequestNumber'] === 'number') &&
        (item['target']['pullRequestLookupUnavailable'] === undefined ||
          typeof item['target']['pullRequestLookupUnavailable'] ===
            'boolean') &&
        (item['target']['title'] === undefined ||
          typeof item['target']['title'] === 'string') &&
        (item['target']['threadCount'] === undefined ||
          typeof item['target']['threadCount'] === 'number') &&
        (item['startedAt'] === undefined ||
          (typeof item['startedAt'] === 'number' &&
            Number.isSafeInteger(item['startedAt']) &&
            item['startedAt'] >= 0)) &&
        typeof item['canSave'] === 'boolean' &&
        typeof item['canFinish'] === 'boolean',
    )
  )
}
