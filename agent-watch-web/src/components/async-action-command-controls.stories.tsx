import type { Meta, StoryObj } from '@storybook/react-vite'

import { AsyncActionCommandControls } from '#components/async-action-command-controls'

const meta = {
  component: AsyncActionCommandControls,
} satisfies Meta<typeof AsyncActionCommandControls>

export default meta
type Story = StoryObj<typeof meta>

export const Running: Story = {
  name: 'a running command offers Cancel',
  args: { status: 'runningCommand' },
}

export const Failed: Story = {
  name: 'a failed command offers its output',
  args: { status: 'commandFailed' },
}
