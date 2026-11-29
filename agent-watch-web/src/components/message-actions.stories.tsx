import type { Meta, StoryObj } from '@storybook/react-vite'

import { MessageActions } from '#components/message-actions'

const meta = {
  component: MessageActions,
  args: {
    children: <p>Retries now stop after the configured limit.</p>,
    messageId: 'message-fixture',
    sessionId: 'session-fixture',
    text: 'Retries now stop after the configured limit.',
    isMobile: false,
    menuOpen: true,
  },
} satisfies Meta<typeof MessageActions>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopMenuIsVisible: Story = {
  name: 'The desktop message toolbar offers link and text copying',
}

export const PhoneMenuIsVisible: Story = {
  name: 'The phone message menu shows link and text copying',
  args: {
    isMobile: true,
  },
  render: (args) => (
    <div style={{ padding: '54px 10px 10px' }}>
      <MessageActions {...args} />
    </div>
  ),
}

export const MessageWithoutIdCanCopyOnlyText: Story = {
  name: 'A message without an id offers only text copying',
  args: {
    messageId: undefined,
  },
}
