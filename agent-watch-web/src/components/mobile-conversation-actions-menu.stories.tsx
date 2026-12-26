import type { Meta, StoryObj } from '@storybook/react-vite'

import { MobileConversationActionsMenu } from '#components/mobile-conversation-actions-menu'
import type { WorkTypeOption, WorkTypeStatus } from '#work-type-api'

const workTypes: WorkTypeOption[] = [
  { name: 'sample-role', persistent: true },
  { name: 'sample-review', persistent: false },
]

const workTypeStatus: WorkTypeStatus = {
  session_id: 'sample-session',
  engine: 'claude',
  work_type: 'sample-role',
  pinned: true,
  persistent: true,
  current_skill_path:
    '/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
  current_skill_version: 'abcdef0123456789',
  version_in_context: 'abcdef0123456789',
  context_skill_name: 'sample-role',
  injected_at: '2026-12-01T10:42:00.000Z',
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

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
    repository: 'example-org/example-repo',
    currentWorkType: 'sample-role',
    workTypeStatus,
    skillModifiedAt: '2026-12-01T10:51:00.000Z',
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
    vibeMode: { mode: 'inherited', parentTitle: 'Sample parent' },
    open: true,
  },
}

export const OpenWithUnavailableVibe: Story = {
  name: 'The open menu shows a crossed-out bolt for unavailable vibe mode',
  args: { vibeMode: { mode: 'repo_disabled' }, open: true },
}

export const OpenWithRestartActions: Story = {
  name: 'The open menu offers restart actions for an active session',
  args: { open: true, canRestart: true },
}

export const OpenWithPendingRestart: Story = {
  name: 'The open menu disables the idle restart that is already pending',
  args: { open: true, canRestart: true, restartWhenIdlePending: true },
}

export const OpenWorkTypeSheet: Story = {
  name: 'The Work type sheet shows the current role and repository options',
  args: { workTypeSelectorOpen: true },
}
