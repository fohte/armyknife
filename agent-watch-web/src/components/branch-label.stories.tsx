import type { Meta, StoryObj } from '@storybook/react-vite'

import { BranchLabel } from '#components/repository-label'

const meta = {
  component: BranchLabel,
  args: {
    branch: 'feature/retry-request-after-timeout',
  },
  decorators: [
    (Story) => (
      <div style={{ display: 'flex', width: '200px' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof BranchLabel>

export default meta
type Story = StoryObj<typeof meta>

export const LongBranchName: Story = {
  name: 'A long branch name ends with an ellipsis',
}
