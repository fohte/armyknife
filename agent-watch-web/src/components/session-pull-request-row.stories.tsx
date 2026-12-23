import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionPullRequestRow } from '#components/session-pull-request-row'

const meta = {
  component: SessionPullRequestRow,
  args: {
    repo: 'example-org/example-repo',
    pullRequest: {
      number: 41,
      state: 'Closed',
      title: 'Record attempts',
    },
    markLabel: 'Closed',
    markClass: 'is-merged',
    children: <span className="session-info-row-meta">Closed</span>,
  },
  decorators: [
    (Story) => (
      <div className="session-info" style={{ width: 300, height: 120 }}>
        <ul className="session-pr-rows">
          <Story />
        </ul>
      </div>
    ),
  ],
} satisfies Meta<typeof SessionPullRequestRow>

export default meta
type Story = StoryObj<typeof meta>

export const ClosedRow: Story = {
  name: 'The row marks a closed pull request in gray and says Closed',
}
