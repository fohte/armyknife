import type { Meta, StoryObj } from '@storybook/react-vite'

import { AsyncActionDiscardControls } from '#components/async-action-discard-controls'

const meta = {
  component: AsyncActionDiscardControls,
  args: { canRetry: true },
} satisfies Meta<typeof AsyncActionDiscardControls>

export default meta

type Story = StoryObj<typeof meta>

export const Toast: Story = {
  name: 'a toast offers to close anyway, retry or see details',
  args: { form: 'toast' },
}

export const Row: Story = {
  name: 'an Activity row offers the terminal instead of details',
  args: { form: 'row' },
}
