import type { Meta, StoryObj } from '@storybook/react-vite'

import { SettledBand } from '#components/settled-band'

const card = { choice: null, answers: null }
const at = '2020-01-01T10:20:00'

const meta = {
  component: SettledBand,
  args: {
    now: new Date('2020-01-01T12:00:00'),
    outcome: {
      kind: 'Proposal',
      word: 'answered',
      at,
      detail: 'Stop after three attempts',
      card,
    },
  },
  decorators: [
    (Story) => (
      <div style={{ width: 800 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SettledBand>

export default meta
type Story = StoryObj<typeof meta>

export const Answered: Story = {
  name: 'An answered proposal names the chosen option after a check mark',
}

export const Rejected: Story = {
  name: 'A rejected to-do is marked with a cross',
  args: { outcome: { kind: 'To-do', word: 'rejected', at, card } },
}

export const LongAnswers: Story = {
  name: 'Answers too long for the band are cut off before the button',
  args: {
    outcome: {
      kind: 'Question',
      word: 'answered',
      at,
      detail:
        'Stop after three attempts, Log the last failure and drop the notification, Keep the current delay between attempts',
      card,
    },
  },
}
