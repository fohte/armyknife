import type { Meta, StoryObj } from '@storybook/react-vite'

import { MessageActionsFeedback } from '#components/message-actions-feedback'

const meta = {
  component: MessageActionsFeedback,
  args: {
    message: 'Message text copied',
  },
} satisfies Meta<typeof MessageActionsFeedback>

export default meta
type Story = StoryObj<typeof meta>

export const CopySucceeded: Story = {
  name: 'The message action confirms copied text',
}

export const CopyFailed: Story = {
  name: 'The message action explains when copying fails',
  args: {
    message: 'Could not copy message text',
  },
}
