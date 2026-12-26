import type { Meta, StoryObj } from '@storybook/react-vite'

import { RestingDescription } from '#components/conversation-status-band-resting'
import { clockAt } from '#components/resting-clock-fixtures.test'

// Local times and a fixed clock, so that screenshots show the same labels.
const meta = {
  component: RestingDescription,
  args: {
    rest: {
      since: new Date(2030, 4, 2, 14, 2).toISOString(),
      until: new Date(2030, 4, 2, 14, 32).toISOString(),
    },
  },
  beforeEach: clockAt(14, 14),
} satisfies Meta<typeof RestingDescription>

export default meta
type Story = StoryObj<typeof meta>

export const TheRestIsDescribed: Story = {
  name: 'A rest says when it began and that a message ends it',
}
