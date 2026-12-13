import type { Meta, StoryObj } from '@storybook/react-vite'

import { DesktopConversationActionsMenu } from '#components/desktop-conversation-actions-menu'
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
  component: DesktopConversationActionsMenu,
  args: {
    canRestart: true,
    onClose: () => undefined,
    onLater: () => undefined,
    onRestart: () => undefined,
    onRestartWhenIdle: () => undefined,
    workTypes,
    repository: 'example-org/example-repo',
    currentWorkType: 'sample-role',
    workTypeStatus,
    skillModifiedAt: '2026-12-01T10:51:00.000Z',
    onSelectWorkType: () => undefined,
  },
} satisfies Meta<typeof DesktopConversationActionsMenu>

export default meta
type Story = StoryObj<typeof meta>

export const Closed: Story = {
  name: 'The header menu stays closed until requested',
}

export const Open: Story = {
  name: 'The open header menu offers work type, Later, restart, and close actions',
  args: { open: true },
}

export const OpenWorkTypeSubmenu: Story = {
  name: 'The Work type submenu shows the current role and repository options',
  args: { open: true, workTypeMenuOpen: true },
}
