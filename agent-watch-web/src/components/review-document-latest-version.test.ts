import { expect, it } from 'vitest'

import { latestReviewDocumentState } from '#components/review-document-latest-version'

const loadedDocument = {
  id: 'fixture-review',
  revision: 'fixture-revision-one',
  frontmatter: { title: 'Original title' },
  body: 'Original body',
}

const firstLatestDocument = {
  ...loadedDocument,
  revision: 'fixture-revision-two',
}

it('refreshes the latest timestamp when another revision arrives', () => {
  const state = {
    loadedDocument,
    latestDocument: firstLatestDocument,
    latestUpdatedAt: '2026-01-10T00:00:00.000Z',
  }
  const secondLatestDocument = {
    ...loadedDocument,
    revision: 'fixture-revision-three',
  }

  expect(
    latestReviewDocumentState(
      state,
      secondLatestDocument,
      '2026-01-10T00:01:00.000Z',
    ),
  ).toEqual({
    newerVersionAvailable: true,
    latestDocument: secondLatestDocument,
    latestUpdatedAt: '2026-01-10T00:01:00.000Z',
    reeditBannerDismissed: false,
  })
})

it('keeps the latest timestamp when the revision stays the same', () => {
  expect(
    latestReviewDocumentState(
      {
        loadedDocument,
        latestDocument: firstLatestDocument,
        latestUpdatedAt: '2026-01-10T00:00:00.000Z',
      },
      firstLatestDocument,
      '2026-01-10T00:01:00.000Z',
    ),
  ).toEqual({
    newerVersionAvailable: true,
    latestDocument: firstLatestDocument,
    latestUpdatedAt: '2026-01-10T00:00:00.000Z',
  })
})
