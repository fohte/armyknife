import '#components/conversation-pane.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { BackToLatestButton } from '#components/back-to-latest-button'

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
  component: BackToLatestButton,
  args: { onClick: () => undefined },
} satisfies Meta<typeof BackToLatestButton>

export default meta
type Story = StoryObj<typeof meta>

export const AwayFromLatest: Story = {
  name: 'A small square arrow sits at the bottom right of the conversation',
  decorators: [desktopDecorator],
}

export const TooltipOpen: Story = {
  name: 'A tooltip above the arrow reads Back to latest with its key',
  args: { tooltipOpen: true },
  decorators: [desktopDecorator],
}

export const IPhoneAwayFromLatest: Story = {
  name: 'The iPhone shows a larger square arrow at the bottom right',
  decorators: [iPhoneDecorator],
}
