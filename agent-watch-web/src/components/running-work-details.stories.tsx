import type { Meta, StoryObj } from '@storybook/react-vite'

import { RunningWorkDetails } from '#components/conversation-status-band-running-work'

const meta = {
  component: RunningWorkDetails,
  args: {
    id: 'fixture-running-work',
    groups: [
      {
        label: 'Background tasks (1)',
        tasks: [
          {
            id: 'fixture-background-task',
            description: 'Rebuild the sample index',
            elapsedSeconds: 128,
            kind: 'background_task',
          },
        ],
      },
      {
        label: 'Subagents (1)',
        tasks: [
          {
            id: 'fixture-subagent',
            description: 'Survey the sample retry rules',
            elapsedSeconds: 150,
            kind: 'subagent',
          },
        ],
      },
    ],
  },
} satisfies Meta<typeof RunningWorkDetails>

export default meta
type Story = StoryObj<typeof meta>

export const TheTurnRunsACommand: Story = {
  name: 'The running command is listed above the counted work',
  args: { lead: 'Bash  cargo test --package fictional' },
  decorators: [
    // The command is monospace only inside the working band.
    (Story) => (
      <div className="conversation-status-band--working">
        <Story />
      </div>
    ),
  ],
}

export const BetweenTurns: Story = {
  name: 'Between turns, only the counted work is listed',
  args: { lead: null },
}
