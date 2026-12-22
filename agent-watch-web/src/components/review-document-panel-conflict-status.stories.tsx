import type { Meta, StoryObj } from '@storybook/react-vite'

import { ReviewDocumentPanelConflictStatus } from '#components/review-document-panel-conflict-status'

const meta = {
  component: ReviewDocumentPanelConflictStatus,
  args: {
    conflict: 'band',
    syncedAt: null,
    conflictUpdatedAt: '2026-11-29T09:35:00.000Z',
    newerVersionAvailable: false,
    refreshError: null,
    onCompare: () => undefined,
  },
} satisfies Meta<typeof ReviewDocumentPanelConflictStatus>

export default meta
type Story = StoryObj<typeof meta>

export const AgentRewriteKeepsTheEdits: Story = {
  name: 'The band shows that the agent rewrote the draft while edits were kept.',
}

export const AgentRewriteKeepsTheEditsOnIPhone: Story = {
  name: 'The iPhone band puts Compare below the rewrite notice.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const DraftSyncedToTheLatest: Story = {
  name: 'The notice shows when the panel synced to the agent’s latest draft.',
  args: {
    conflict: 'synced',
    syncedAt: '2026-11-29T09:35:00.000Z',
    conflictUpdatedAt: null,
  },
}
