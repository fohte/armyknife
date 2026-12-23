import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionViewTabs } from '#components/session-view-tabs'

const meta = {
  title: 'Session/SessionViewTabs',
  component: SessionViewTabs,
  args: {
    tabs: [
      { id: 'conversation', label: 'Conversation' },
      { id: 'crit', label: 'crit' },
      { id: 'review-document', label: 'Drafts', count: 3 },
    ],
    activeTabId: 'crit',
    onSelect: () => undefined,
  },
} satisfies Meta<typeof SessionViewTabs>

export default meta
type Story = StoryObj<typeof meta>

export const WebUiIsSelected: Story = {
  name: 'the web UI tab is selected',
}

export const DraftsAreSelected: Story = {
  name: 'the draft tab shows its count',
  args: { activeTabId: 'review-document' },
}
