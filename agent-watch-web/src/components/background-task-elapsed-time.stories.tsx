import type { Meta, StoryObj } from '@storybook/react-vite'

import { BackgroundTaskElapsedTime } from '#components/conversation-status-band-running-work'

const meta = {
  component: BackgroundTaskElapsedTime,
} satisfies Meta<typeof BackgroundTaskElapsedTime>

export default meta
type Story = StoryObj<typeof meta>

export const MinutesAndSeconds: Story = {
  name: 'The elapsed time shows minutes and seconds',
  args: { elapsedSeconds: 128 },
}
