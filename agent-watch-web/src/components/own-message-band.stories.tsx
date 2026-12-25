import '#components/conversation-pane.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { OwnMessageBand } from '#components/own-message-band'

const desktopDecorator: Decorator = (Story) => (
  <div className="conversation-pane" style={{ width: '100%', height: '100px' }}>
    <div className="conversation-timeline-area">
      <div className="conversation-scroll" />
      <Story />
    </div>
  </div>
)

const iPhoneDecorator: Decorator = (Story) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ width: 'min(390px, 100%)', height: '100px' }}
  >
    <div className="conversation-timeline-area">
      <div className="conversation-scroll" />
      <Story />
    </div>
  </div>
)

const meta = {
  component: OwnMessageBand,
  args: {
    time: '11:30',
    text: 'Make the log output consistent.',
    onSelect: () => undefined,
    onWheel: () => undefined,
  },
  decorators: [desktopDecorator],
} satisfies Meta<typeof OwnMessageBand>

export default meta
type Story = StoryObj<typeof meta>

export const Desktop: Story = {
  name: 'The desktop band shows when you sent the message and its first line',
}

export const IPhone: Story = {
  name: 'The iPhone band is tall enough to tap',
  decorators: [iPhoneDecorator],
}

export const LongText: Story = {
  name: 'A first line too long for the band ends with an ellipsis',
  args: {
    text: 'Make the log output consistent, print the reason in one line when the limit is reached, handle a resend from the admin page the same way, and list the changed files when you are done.',
  },
  decorators: [iPhoneDecorator],
}
