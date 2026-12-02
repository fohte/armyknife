import type { Meta, StoryObj } from '@storybook/react-vite'

import { MessageActions } from '#components/message-actions'
import { MessageActionsFeedback } from '#components/message-actions-feedback'

const meta = {
  component: MessageActionsFeedback,
  args: {
    message: 'Message text copied',
  },
  decorators: [
    (Story) => (
      <div style={{ paddingTop: 56 }}>
        <MessageActions
          messageId="message-fixture"
          menuOpen
          sessionId="session-fixture"
          text="Message preview"
          isMobile={false}
        >
          <p>Message preview</p>
          <Story />
        </MessageActions>
      </div>
    ),
  ],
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
