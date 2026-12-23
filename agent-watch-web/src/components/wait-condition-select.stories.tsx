import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitConditionSelect } from '#components/wait-condition-select'

const meta = {
  component: WaitConditionSelect,
  args: {
    subject: 'PR #82',
    condition: 'merged',
    onChange: () => {},
    onEscape: () => {},
  },
  decorators: [
    (Story) => (
      <div style={{ padding: '96px 16px 16px', fontSize: 11 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof WaitConditionSelect>

export default meta
type Story = StoryObj<typeof meta>

export const WaitsForMerge: Story = {
  name: 'The condition waits for a merge',
}

export const WaitsForApproval: Story = {
  name: 'The condition waits for an approval',
  args: { condition: 'approved' },
}

export const ShowsChoices: Story = {
  name: 'The open menu offers merged and approved',
  args: { defaultOpen: true },
  parameters: {
    // The menu is wider than the button it opens from.
    overflowCheck: { ignoreSelectors: ['.wait-condition'] },
  },
}
