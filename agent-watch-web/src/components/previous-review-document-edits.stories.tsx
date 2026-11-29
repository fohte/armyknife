import type { Meta, StoryObj } from '@storybook/react-vite'

import { PreviousReviewDocumentEdits } from '#components/review-document-conflict'

const meta = {
  component: PreviousReviewDocumentEdits,
  args: {
    edits: [
      { field: 'frontmatter.title', value: 'My title' },
      { field: 'body', value: 'My draft body.' },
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
