import '#components/conversation-pane-view.css'
import '#components/mobile-conversation-layout.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationParentLink } from '#components/conversation-parent-link'

const meta = {
  component: ConversationParentLink,
  args: {
    parent: {
      id: 'story-parent-session',
      title: 'Coordinate queue maintenance',
    },
    onSelectSession: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="conversation-pane" style={{ width: 520, padding: 16 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationParentLink>

export default meta
type Story = StoryObj<typeof meta>

export const ParentTitlePrecedesTheSessionTitle: Story = {
  name: 'The parent title ends with a chevron',
}

export const ParentTitleFitsOnMobile: Story = {
  name: 'The parent title appears above the mobile session title',
  args: { isMobile: true },
  decorators: [
    (Story) => (
      <div
        className="conversation-pane"
        data-mobile="true"
        style={{ width: 390 }}
      >
        <Story />
      </div>
    ),
  ],
}
