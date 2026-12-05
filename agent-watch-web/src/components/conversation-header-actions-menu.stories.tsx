import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationHeaderActionsMenu } from '#components/conversation-header-actions-menu'

const meta = {
  component: ConversationHeaderActionsMenu,
  args: {
    isMobile: false,
    sessionId: 'fixture-session',
    sessionTitle: 'Update the setup guide',
    isDone: false,
    isStarred: false,
    open: true,
    restartAvailable: true,
    restartWhenIdlePending: false,
    onLater: () => undefined,
    onClose: () => undefined,
    onEditTitle: () => undefined,
    onRestartSession: () => undefined,
  },
} satisfies Meta<typeof ConversationHeaderActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopActions: Story = {
  name: 'The desktop menu offers restart actions between Later and Close',
}

export const MobileActions: Story = {
  name: 'The phone menu offers restart actions after Edit title',
  args: { isMobile: true },
}

export const MobileWithPendingRestart: Story = {
  name: 'The phone menu disables the idle restart that is already pending',
  args: { isMobile: true, restartWhenIdlePending: true },
}

export const DesktopDoneSession: Story = {
  name: 'The desktop menu keeps restart actions available for a restartable Done session',
  args: { onClose: undefined, isDone: true },
}
