import type { Meta, StoryObj } from '@storybook/react-vite'

import { MobileConversationActionsMenu } from '#components/mobile-conversation-actions-menu'
import type { WorkTypeOption } from '#work-type-api'

const workTypes: WorkTypeOption[] = [
  { name: 'sample-role', persistent: true },
  { name: 'sample-review', persistent: false },
]

const meta = {
  component: MobileConversationActionsMenu,
  args: {
    sessionId: 'sample-session',
    vibeMode: { mode: 'disabled' },
    isDone: false,
    isStarred: false,
    canRestart: false,
    open: false,
    onLater: () => undefined,
    onToggleStarred: () => undefined,
    onEditTitle: () => undefined,
    onOpenVibe: () => undefined,
    onClose: () => undefined,
    onRestart: () => undefined,
    onRestartWhenIdle: () => undefined,
    workTypes,
    currentWorkType: 'sample-role',
    onSelectWorkType: () => undefined,
  },
} satisfies Meta<typeof MobileConversationActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const Closed: Story = {
  name: 'The session actions menu stays closed until requested',
}

export const OpenForAStarredDoneSession: Story = {
  name: 'The open menu offers actions for a starred Done session',
  args: {
    isDone: true,
    isStarred: true,
    open: true,
    onClose: () => undefined,
  },
}

export const OpenWithInheritedVibe: Story = {
  name: 'The open menu puts the inherited vibe state first',
  args: {
    vibeMode: { mode: 'inherited', ancestorSessionId: 'sample-parent' },
    open: true,
  },
}

export const OpenWithRestartActions: Story = {
  name: 'The open menu offers restart actions for an active session',
  args: { open: true, canRestart: true },
}

export const OpenWithPendingRestart: Story = {
  name: 'The open menu disables the idle restart that is already pending',
  args: { open: true, canRestart: true, restartWhenIdlePending: true },
}
