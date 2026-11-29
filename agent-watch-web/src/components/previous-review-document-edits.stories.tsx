import type { Meta, StoryObj } from '@storybook/react-vite'

import { PreviousReviewDocumentEdits } from '#components/review-document-conflict'

const meta = {
  component: PreviousReviewDocumentEdits,
  args: {
    loadedAt: '2026-11-29T09:35:00.000Z',
    edits: [
      { field: 'PR title', value: 'My title' },
      {
        field: '## What',
        value: 'My draft body.\nUnchanged line.',
        before: 'Original draft body.\nUnchanged line.',
        isBodySection: true,
      },
    ],
  },
} satisfies Meta<typeof PreviousReviewDocumentEdits>

export default meta
type Story = StoryObj<typeof meta>

export const PreviousEditsCanBeCopied: Story = {
  name: 'The previous edits are listed with a copy button for each field.',
}

export const NoPreviousEditsAreShown: Story = {
  name: 'The panel omits the previous edits section when there are no edits.',
  args: { edits: [] },
}

export const TheLoadedLatestNoticeWasDismissed: Story = {
  name: 'The previous edits remain after the loaded latest notice is dismissed.',
  args: { dismissed: true },
}
