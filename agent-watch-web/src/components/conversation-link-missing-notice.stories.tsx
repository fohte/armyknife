import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/mobile-conversation-layout.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { ConversationLinkMissingNotice } from '#components/conversation-link-missing-notice'

const desktopDecorator: Decorator = (Story) => (
  <div className="conversation-pane" style={{ width: '100%', height: '100px' }}>
    <div className="conversation-timeline-area">
      <Story />
      <div className="conversation-scroll" />
    </div>
  </div>
)

const iPhoneDecorator: Decorator = (Story) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ width: 'min(390px, 100%)', height: '100px' }}
  >
    <div
      className="conversation-timeline-area"
      data-linked-message-missing="true"
    >
      <Story />
      <div className="conversation-scroll" />
    </div>
  </div>
)

const meta = {
  component: ConversationLinkMissingNotice,
  args: { onDismiss: () => undefined },
  decorators: [desktopDecorator],
} satisfies Meta<typeof ConversationLinkMissingNotice>

export default meta
type Story = StoryObj<typeof meta>

export const Desktop: Story = {
  name: 'The desktop notice explains where the conversation opened',
}

export const IPhone: Story = {
  name: 'The iPhone notice keeps its dismiss control easy to tap',
  decorators: [iPhoneDecorator],
}
