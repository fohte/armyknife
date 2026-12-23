import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionFinishedPullRequests } from '#components/session-finished-pull-requests'
import type { PullRequest } from '#types'

const pullRequests: PullRequest[] = Array.from({ length: 12 }, (_, index) => ({
  number: 41 - index,
  state: index === 1 ? 'Closed' : 'Merged',
  title: `Sample change ${String(12 - index)}`,
}))

const meta = {
  component: SessionFinishedPullRequests,
  args: {
    pullRequests,
    repo: 'example-org/example-repo',
    open: false,
    onOpen: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="session-info" style={{ width: 300, height: 420 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionFinishedPullRequests>

export default meta
type Story = StoryObj<typeof meta>

export const Folded: Story = {
  name: 'One row counts the merged and closed pull requests',
}

export const FirstTen: Story = {
  name: 'The open row lists the newest ten and offers the rest',
  args: { open: true },
}
