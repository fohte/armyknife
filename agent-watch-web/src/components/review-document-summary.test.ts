import { expect, it } from 'vitest'

import { isReviewDocumentSummaryList } from '#components/review-document-summary'

it('accepts a review document summary list', () => {
  expect(
    isReviewDocumentSummaryList([
      {
        id: 'fixture-review-document',
        kind: 'draft',
        target: { path: 'docs/retry-plan.md' },
        startedAt: Date.now() - 180_000,
        canSave: true,
        canFinish: true,
      },
    ]),
  ).toEqual(true)
})

it('accepts an unavailable pull request lookup on a draft summary', () => {
  const summary = () =>
    isReviewDocumentSummaryList([
      {
        id: 'fixture-review-document',
        kind: 'pr_draft',
        target: {
          repository: 'sample-owner/sample-repository',
          branch: 'feature/example',
          pullRequestLookupUnavailable: true,
        },
        canSave: true,
        canFinish: true,
      },
    ])

  expect(summary()).toEqual(true)
})

it.each([
  {
    name: 'an unknown document kind',
    item: {
      id: 'fixture-review-document',
      kind: 'issue_discussion',
      target: {},
    },
  },
  {
    name: 'a missing target',
    item: {
      id: 'fixture-review-document',
      kind: 'issue_comment',
    },
  },
  {
    name: 'a non-string draft path',
    item: {
      id: 'fixture-review-document',
      kind: 'draft',
      target: { path: 1234 },
      canSave: true,
      canFinish: true,
    },
  },
  {
    name: 'an unsafe start timestamp',
    item: {
      id: 'fixture-review-document',
      kind: 'issue_comment',
      target: {},
      startedAt: Number.MAX_SAFE_INTEGER + 1,
      canSave: true,
      canFinish: true,
    },
  },
])('rejects a review document summary with $name', ({ item }) => {
  expect(isReviewDocumentSummaryList([item])).toEqual(false)
})
