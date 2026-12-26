import type { Meta, StoryObj } from '@storybook/react-vite'

import { WorkingElapsedTime } from '#components/working-elapsed-time'

const meta = {
  component: WorkingElapsedTime,
} satisfies Meta<typeof WorkingElapsedTime>

export default meta
type Story = StoryObj<typeof meta>

export const MinutesAndSeconds: Story = {
  name: 'The running time of a turn shows minutes and seconds',
  args: { elapsedSeconds: 72 },
}
