import { expect, it } from 'vitest'

import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import {
  keepReviewDocumentEditsOnLatest,
  reviewDocumentConflictFields,
  reviewDocumentPreviousEdits,
} from '#components/review-document-conflict-model'
import type { ReviewDocumentState } from '#components/review-document-operation'

it('marks nested values according to the result Keep my version will save', () => {
  const base: ReviewDocumentResponse = {
    id: 'fixture-draft',
    revision: 'fixture-opened-revision',
    frontmatter: {},
    body: '',
  }
  const yours: ReviewDocumentResponse = {
    ...base,
    frontmatter: { x: { a: 1 } },
  }
  const latest: ReviewDocumentResponse = {
    ...base,
    revision: 'fixture-latest-revision',
    frontmatter: { x: { b: 2 } },
  }
  const state: ReviewDocumentState = {
    sessionId: 'fixture-session',
    reviewDocumentId: base.id,
    document: yours,
    loadedDocument: base,
    error: null,
    loading: false,
    refreshError: null,
    refreshAfterAction: false,
    saveStatus: 'idle',
    saveError: null,
    newerVersionAvailable: true,
    latestDocument: latest,
    latestUpdatedAt: null,
    prConflictPending: false,
    syncedAt: null,
    conflictView: 'compare',
    previousEdits: [],
    reeditLoadedAt: null,
    reeditBannerDismissed: false,
    view: 'edit',
  }
  const kept = keepReviewDocumentEditsOnLatest(state)

  const snapshot = () => ({
    frontmatter: kept.document?.frontmatter,
    fields: reviewDocumentConflictFields(base, yours, latest).map((field) => ({
      field: field.field,
      yours: field.yours,
      latest: field.latest,
      keepSource: field.keepSource,
    })),
  })
  expect(snapshot()).toEqual({
    frontmatter: { x: { a: 1 } },
    fields: [
      { field: 'x.a', yours: '1', latest: null, keepSource: 'yours' },
      { field: 'x.b', yours: null, latest: '2', keepSource: 'yours' },
    ],
  })
})

it('shows readable changed sections and omits internal approval fields', () => {
  const base: ReviewDocumentResponse = {
    id: 'fixture-draft',
    revision: 'fixture-opened-revision',
    frontmatter: {
      title: 'Original title',
      depends_on: 'sample/repository#2',
      steps: { review: false },
    },
    body: '## Why\nOriginal reason.\n\n## What\nOriginal change.',
  }
  const yours: ReviewDocumentResponse = {
    ...base,
    frontmatter: {
      title: 'My title',
      depends_on: 'sample/repository#2',
      steps: { review: true },
    },
    body: '## Why\nMy reason.\n\n## What\nOriginal change.',
  }
  const latest: ReviewDocumentResponse = {
    ...base,
    revision: 'fixture-latest-revision',
    frontmatter: {
      title: 'Agent title',
      depends_on: 'sample/repository#3',
      steps: { review: false },
    },
    body: '## Why\nAgent reason.\n\n## What\nOriginal change.',
  }

  const snapshot = () => ({
    comparisonFields: reviewDocumentConflictFields(base, yours, latest).map(
      ({ field }) => field,
    ),
    previousEdits: reviewDocumentPreviousEdits(base, yours).map(
      ({ field, value, isBodySection }) => ({ field, value, isBodySection }),
    ),
  })
  expect(snapshot()).toEqual({
    comparisonFields: ['title', 'depends_on', '## Why'],
    previousEdits: [
      { field: 'PR title', value: 'My title', isBodySection: undefined },
      { field: '## Why', value: 'My reason.\n', isBodySection: true },
    ],
  })
})

const bodyWithTwoSections = '## Why\nReason.\n\n## What\nChange.'
const bodyWithReorderedSections = '## What\nChange.\n\n## Why\nReason.'

it.each([
  {
    name: 'LF line endings',
    baseBody: bodyWithTwoSections,
    yoursBody: bodyWithReorderedSections,
  },
  {
    name: 'CRLF line endings',
    baseBody: bodyWithTwoSections.replaceAll('\n', '\r\n'),
    yoursBody: bodyWithReorderedSections.replaceAll('\n', '\r\n'),
  },
])('preserves a body section reorder with $name', ({ baseBody, yoursBody }) => {
  const base: ReviewDocumentResponse = {
    id: 'fixture-draft',
    revision: 'fixture-opened-revision',
    frontmatter: {},
    body: baseBody,
  }
  const yours: ReviewDocumentResponse = {
    ...base,
    body: yoursBody,
  }
  const latest: ReviewDocumentResponse = {
    ...base,
    revision: 'fixture-latest-revision',
  }

  const snapshot = () => ({
    comparison: reviewDocumentConflictFields(base, yours, latest).map(
      ({
        field,
        base: before,
        yours: yourValue,
        latest: latestValue,
        keepSource,
      }) => ({
        field,
        before,
        yours: yourValue,
        latest: latestValue,
        keepSource,
      }),
    ),
    previousEdits: reviewDocumentPreviousEdits(base, yours).map(
      ({ field, before, value, isBodySection }) => ({
        field,
        before,
        value,
        isBodySection,
      }),
    ),
  })
  expect(snapshot()).toEqual({
    comparison: [
      {
        field: 'Body order',
        before: '## Why\n## What',
        yours: '## What\n## Why',
        latest: '## Why\n## What',
        keepSource: 'yours',
      },
    ],
    previousEdits: [
      {
        field: 'Body order',
        before: '## Why\n## What',
        value: '## What\n## Why',
        isBodySection: true,
      },
    ],
  })
})

it.each([
  {
    name: 'the user adds a section',
    baseBody: bodyWithTwoSections,
    editedBody: `${bodyWithTwoSections}\n\n## New\nNovel.`,
    latestBody: bodyWithTwoSections,
    expectedComparison: ['## New'],
    expectedPreviousEdits: ['## New'],
  },
  {
    name: 'the user removes a section',
    baseBody: bodyWithTwoSections,
    editedBody: '## Why\nReason.',
    latestBody: bodyWithTwoSections,
    expectedComparison: ['## What'],
    expectedPreviousEdits: ['## What'],
  },
  {
    name: 'the user renames a section',
    baseBody: bodyWithTwoSections,
    editedBody: '## Rationale\nReason.\n\n## What\nChange.',
    latestBody: bodyWithTwoSections,
    expectedComparison: ['## Why', '## Rationale'],
    expectedPreviousEdits: ['## Why', '## Rationale'],
  },
  {
    name: 'the agent adds a section',
    baseBody: bodyWithTwoSections,
    editedBody: bodyWithTwoSections,
    latestBody: `${bodyWithTwoSections}\n\n## New\nAgent.`,
    expectedComparison: ['## New'],
    expectedPreviousEdits: [],
  },
])(
  'does not report body order when $name',
  ({
    baseBody,
    editedBody,
    latestBody,
    expectedComparison,
    expectedPreviousEdits,
  }) => {
    const base: ReviewDocumentResponse = {
      id: 'fixture-draft',
      revision: 'fixture-opened-revision',
      frontmatter: {},
      body: baseBody,
    }
    const yours: ReviewDocumentResponse = {
      ...base,
      body: editedBody,
    }
    const latest: ReviewDocumentResponse = {
      ...base,
      revision: 'fixture-latest-revision',
      body: latestBody,
    }

    const snapshot = () => ({
      comparison: reviewDocumentConflictFields(base, yours, latest).map(
        ({ field }) => field,
      ),
      previousEdits: reviewDocumentPreviousEdits(base, yours).map(
        ({ field }) => field,
      ),
    })
    expect(snapshot()).toEqual({
      comparison: expectedComparison,
      previousEdits: expectedPreviousEdits,
    })
  },
)

it('keeps a mixed section reorder available without reporting a Body order card', () => {
  const base: ReviewDocumentResponse = {
    id: 'fixture-draft',
    revision: 'fixture-opened-revision',
    frontmatter: {},
    body: bodyWithTwoSections,
  }
  const yours: ReviewDocumentResponse = {
    ...base,
    body: `${bodyWithReorderedSections}\n\n## New\nNovel.`,
  }
  const latest: ReviewDocumentResponse = {
    ...base,
    revision: 'fixture-latest-revision',
  }

  const snapshot = () => ({
    comparison: reviewDocumentConflictFields(base, yours, latest).map(
      ({ field }) => field,
    ),
    previousEdits: reviewDocumentPreviousEdits(base, yours).map(
      ({ field, sectionOrder }) => ({
        field,
        sectionOrder: sectionOrder ?? null,
      }),
    ),
  })
  expect(snapshot()).toEqual({
    comparison: ['## New'],
    previousEdits: [
      { field: '## New', sectionOrder: ['## What', '## Why', '## New'] },
    ],
  })
})

it('keeps a reordered section list available when another section was removed', () => {
  const base: ReviewDocumentResponse = {
    id: 'fixture-draft',
    revision: 'fixture-opened-revision',
    frontmatter: {},
    body: `${bodyWithTwoSections}\n\n## When\nTrigger.`,
  }
  const yours: ReviewDocumentResponse = {
    ...base,
    body: bodyWithReorderedSections,
  }
  const latest: ReviewDocumentResponse = {
    ...base,
    revision: 'fixture-latest-revision',
  }

  const snapshot = () => ({
    comparison: reviewDocumentConflictFields(base, yours, latest).map(
      ({ field }) => field,
    ),
    previousEdits: reviewDocumentPreviousEdits(base, yours).map(
      ({ field, value, sectionOrder }) => ({
        field,
        value,
        sectionOrder: sectionOrder ?? null,
      }),
    ),
  })
  expect(snapshot()).toEqual({
    comparison: ['## When'],
    previousEdits: [
      { field: '## When', value: '', sectionOrder: ['## What', '## Why'] },
    ],
  })
})

it.each([
  {
    name: 'the user leaves the body unchanged',
    baseBody: '## Why\nOriginal reason.',
    yoursBody: '## Why\nOriginal reason.',
    latestBody: '## Why\nAgent reason.',
    expectedKeptBody: '## Why\nAgent reason.',
    expectedFields: [{ field: '## Why', keepSource: 'latest' }],
  },
  {
    name: 'the user edits a different section',
    baseBody: '## Why\nOriginal reason.\n\n## What\nOriginal change.',
    yoursBody: '## Why\nMy reason.\n\n## What\nOriginal change.',
    latestBody: '## Why\nOriginal reason.\n\n## What\nAgent change.',
    expectedKeptBody: '## Why\nMy reason.\n\n## What\nOriginal change.',
    expectedFields: [
      { field: '## Why', keepSource: 'yours' },
      { field: '## What', keepSource: 'yours' },
    ],
  },
])(
  'uses the same body selection for Keep and its comparison marker when $name',
  ({ baseBody, yoursBody, latestBody, expectedKeptBody, expectedFields }) => {
    const base: ReviewDocumentResponse = {
      id: 'fixture-draft',
      revision: 'fixture-opened-revision',
      frontmatter: {},
      body: baseBody,
    }
    const yours: ReviewDocumentResponse = {
      ...base,
      body: yoursBody,
    }
    const latest: ReviewDocumentResponse = {
      ...base,
      revision: 'fixture-latest-revision',
      body: latestBody,
    }
    const state: ReviewDocumentState = {
      sessionId: 'fixture-session',
      reviewDocumentId: base.id,
      document: yours,
      loadedDocument: base,
      error: null,
      loading: false,
      refreshError: null,
      refreshAfterAction: false,
      saveStatus: 'idle',
      saveError: null,
      newerVersionAvailable: true,
      latestDocument: latest,
      latestUpdatedAt: null,
      prConflictPending: false,
      syncedAt: null,
      conflictView: 'compare',
      previousEdits: [],
      reeditLoadedAt: null,
      reeditBannerDismissed: false,
      view: 'edit',
    }

    const snapshot = () => ({
      keptBody: keepReviewDocumentEditsOnLatest(state).document?.body,
      fields: reviewDocumentConflictFields(base, yours, latest).map(
        ({ field, keepSource }) => ({ field, keepSource }),
      ),
    })
    expect(snapshot()).toEqual({
      keptBody: expectedKeptBody,
      fields: expectedFields,
    })
  },
)
