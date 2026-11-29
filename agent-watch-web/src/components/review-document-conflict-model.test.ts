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
