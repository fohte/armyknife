import type { Meta, StoryObj } from '@storybook/react-vite'

import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import { ConflictDiff } from '#components/review-document-conflict'

const openedDocument: ReviewDocumentResponse = {
  id: 'fixture-draft',
  revision: 'fixture-opened-revision',
  frontmatter: { title: 'Original title', summary: 'Original summary' },
  body: 'The original draft body.',
}

const latestDocument: ReviewDocumentResponse = {
  id: 'fixture-draft',
  revision: 'fixture-latest-revision',
  frontmatter: { title: 'Agent title', summary: 'Original summary' },
  body: 'The original draft body.',
}

const lineChangeBaseDocument: ReviewDocumentResponse = {
  ...openedDocument,
  body: 'Keep the opening line.\nReplace this line.\nKeep the closing line.',
}

const lineChangeLatestDocument: ReviewDocumentResponse = {
  ...latestDocument,
  body: 'Keep the opening line.\nThe agent changed this line.\nKeep the closing line.',
}

const meta = {
  component: ConflictDiff,
  args: {
    baseDocument: openedDocument,
    frontmatter: { title: 'Original title', summary: 'Original summary' },
    body: 'My draft body.',
    latestDocument,
    latestUpdatedAt: '2026-11-29T09:35:00.000Z',
    onBackToEditing: () => undefined,
    onRetryLatest: () => undefined,
  },
} satisfies Meta<typeof ConflictDiff>

export default meta
type Story = StoryObj<typeof meta>

export const ShowsEachChangedField: Story = {
  name: 'The comparison marks which version changed each field.',
}

export const ShowsLineByLineChanges: Story = {
  name: 'The comparison lists only changed lines in both versions.',
  args: {
    baseDocument: lineChangeBaseDocument,
    frontmatter: openedDocument.frontmatter,
    body: 'Keep the opening line.\nI changed this line.\nKeep the closing line.',
    latestDocument: lineChangeLatestDocument,
  },
}

export const ShowsWhichVersionKeepPreserves: Story = {
  name: 'The comparison shows the version kept by Keep my version.',
  args: {
    frontmatter: openedDocument.frontmatter,
    body: openedDocument.body,
  },
}

export const MarksAFieldTheAgentRemoved: Story = {
  name: 'The comparison says a field was removed in the latest draft.',
  args: {
    frontmatter: openedDocument.frontmatter,
    body: openedDocument.body,
    latestDocument: {
      ...latestDocument,
      frontmatter: { title: 'Original title' },
    },
  },
}

export const WaitsForTheLatestDraft: Story = {
  name: 'The comparison waits while the latest draft loads.',
  args: { latestDocument: null },
}

export const RetriesAFailedLatestDraftRequest: Story = {
  name: 'The comparison offers a retry when loading the latest draft fails.',
  args: {
    latestDocument: null,
    latestUpdatedAt: '2026-11-29T09:35:00.000Z',
    refreshError: 'The server could not be reached.',
  },
}

export const ShowsTheKnownLatestAfterARefreshFailure: Story = {
  name: 'The comparison keeps showing the latest draft after refresh fails.',
  args: {
    refreshError: 'The server could not be reached.',
  },
}

export const KeepsTheUsersNewNestedObject: Story = {
  name: 'The comparison identifies the version kept for a nested value.',
  args: {
    baseDocument: {
      ...openedDocument,
      frontmatter: {},
      body: '',
    },
    frontmatter: { x: { a: 1 } },
    body: '',
    latestDocument: {
      ...latestDocument,
      frontmatter: { x: { b: 2 } },
      body: '',
    },
  },
}
