import type { Meta, StoryObj } from '@storybook/react-vite'
import { spyOn } from 'storybook/test'

import { RestingSummary } from '#components/conversation-status-band-resting'

// Local times and a fixed clock, so that screenshots show the same labels.
const meta = {
  component: RestingSummary,
  args: {
    rest: {
      since: new Date(2030, 4, 2, 14, 2).toISOString(),
      until: new Date(2030, 4, 2, 14, 32).toISOString(),
    },
  },
} satisfies Meta<typeof RestingSummary>

export default meta
type Story = StoryObj<typeof meta>

const clockAt = (hours: number, minutes: number) => () => {
  spyOn(Date, 'now').mockReturnValue(
    new Date(2030, 4, 2, hours, minutes).getTime(),
  )
}

export const TheRestHasTimeLeft: Story = {
  name: 'A rest says when it resumes and how long is left',
  beforeEach: clockAt(14, 14),
}

export const TheRestOutlastsItsPlannedEnd: Story = {
  name: 'A rest past its planned end has no time left',
  beforeEach: clockAt(14, 33),
}
