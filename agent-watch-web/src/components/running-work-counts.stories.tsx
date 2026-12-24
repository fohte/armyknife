import type { Meta, StoryObj } from '@storybook/react-vite'

import { RunningWorkCounts } from '#components/conversation-status-band-running-work'

const meta = {
  component: RunningWorkCounts,
} satisfies Meta<typeof RunningWorkCounts>

export default meta
type Story = StoryObj<typeof meta>

export const BothKindsAreCounted: Story = {
  name: 'Background tasks and subagents are counted side by side',
  args: {
    groups: [
      { label: 'Background tasks (2)', tasks: [] },
      { label: 'Subagents (1)', tasks: [] },
    ],
  },
}

export const OneKindIsCounted: Story = {
  name: 'A single count has no separator',
  args: { groups: [{ label: 'Subagents (1)', tasks: [] }] },
}
