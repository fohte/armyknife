import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionViewPanelStack } from '#components/session-view-panel-stack'

const tabs = [
  { id: 'conversation', label: 'Conversation' },
  { id: 'crit', label: 'crit' },
  { id: 'review-document', label: 'Drafts', count: 2 },
]

const meta = {
  title: 'Session/SessionViewPanelStack',
  component: SessionViewPanelStack,
  args: {
    tabs,
    activeTabId: 'conversation',
    visitedTabIds: new Set(['conversation']),
    panels: [
      {
        id: 'crit',
        content: <div>Review content for a sample web UI.</div>,
      },
      {
        id: 'review-document',
        content: <div>Review content for a sample draft.</div>,
      },
    ],
    onSelect: () => undefined,
    children: (
      <p>Conversation messages stay mounted while another tab is open.</p>
    ),
  },
  decorators: [
    (Story) => (
      <div
        style={{
          width: '900px',
          height: '720px',
          display: 'flex',
          background: '#0a0a0a',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionViewPanelStack>

export default meta
type Story = StoryObj<typeof meta>

export const ConversationIsSelected: Story = {
  name: 'the conversation remains visible by default',
}

export const TheVisitedDraftIsSelected: Story = {
  name: 'a visited draft stays mounted while its tab is selected',
  args: {
    activeTabId: 'review-document',
    visitedTabIds: new Set(['conversation', 'review-document']),
  },
}
