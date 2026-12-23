import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationHeaderActionsMenu } from '#components/conversation-header-actions-menu'

const meta = {
  component: ConversationHeaderActionsMenu,
  args: {
    isMobile: false,
    sessionId: 'fixture-session',
    session: {
      category: 'in_progress',
      kind: null,
      title: 'Update the setup guide',
    },
    isDone: false,
    isStarred: false,
    open: true,
    restartAvailable: true,
    restartWhenIdlePending: false,
    onLater: () => undefined,
    onToggleStarred: () => undefined,
    onEditTitle: () => undefined,
    onRestartSession: () => undefined,
  },
} satisfies Meta<typeof ConversationHeaderActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopActions: Story = {
  name: 'The desktop menu offers restart actions between Later and Close',
  args: { onClose: () => undefined },
}

export const MobileActions: Story = {
  name: 'The phone menu offers restart actions after Edit title',
  args: { isMobile: true, onClose: () => undefined },
}

export const MobileWithPendingRestart: Story = {
  name: 'The phone menu disables the idle restart that is already pending',
  args: {
    isMobile: true,
    restartWhenIdlePending: true,
    onClose: () => undefined,
  },
}

export const DesktopWithoutListedActions: Story = {
  name: 'The desktop menu of an unlisted session separates Work type from restart',
  args: { onSelectWorkType: () => undefined },
  // Without Later and Close handlers, as for a session the list does not have.
  render: (args) => {
    const props = { ...args }
    delete props.onLater
    return <ConversationHeaderActionsMenu {...props} />
  },
}

export const DesktopDoneSession: Story = {
  name: 'The desktop menu keeps restart actions available for a restartable Done session',
  args: { isDone: true },
}
