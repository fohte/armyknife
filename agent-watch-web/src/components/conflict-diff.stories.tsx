import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConflictDiff } from '#components/review-document-conflict'

const latestDocument = {
  id: 'fixture-draft',
  revision: 'fixture-latest-revision',
  frontmatter: { title: 'Agent title', summary: 'Latest summary' },
  body: 'The latest draft body.',
}

const meta = {
  component: ConflictDiff,
  args: {
    frontmatter: { title: 'My title', summary: 'Previous summary' },
    body: 'My draft body.',
    latestDocument,
    onBackToEditing: () => undefined,
    onKeepMyVersion: () => undefined,
    onUseLatestAndReedit: () => undefined,
  },
} satisfies Meta<typeof ConflictDiff>

export default meta
type Story = StoryObj<typeof meta>

export const ShowsEachChangedField: Story = {
  name: 'The comparison shows your changed fields beside the latest values.',
}

export const WaitsForTheLatestDraft: Story = {
  name: 'The comparison waits while the latest draft loads.',
  args: { latestDocument: null },
}
