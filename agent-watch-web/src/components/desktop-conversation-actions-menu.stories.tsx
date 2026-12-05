import type { Meta, StoryObj } from '@storybook/react-vite'

import { DesktopConversationActionsMenu } from '#components/desktop-conversation-actions-menu'

const meta = {
  component: DesktopConversationActionsMenu,
  args: {
    canRestart: true,
    onClose: () => undefined,
    onLater: () => undefined,
    onRestart: () => undefined,
    onRestartWhenIdle: () => undefined,
  },
} satisfies Meta<typeof DesktopConversationActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const Closed: Story = {
  name: 'The header menu stays closed until requested',
}

export const Open: Story = {
  name: 'The open header menu offers Later, restart, and close actions',
  args: { open: true },
}
