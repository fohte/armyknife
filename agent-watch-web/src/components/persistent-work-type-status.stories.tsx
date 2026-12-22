import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { PersistentWorkTypeStatus } from '#components/persistent-work-type-status'
import type { WorkTypeStatus } from '#work-type-api'

const baseStatus: WorkTypeStatus = {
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
  injected_at: '2026-12-01T10:51:00.000Z',
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

const pendingStatus: WorkTypeStatus = {
  ...baseStatus,
  current_skill_version: '123456789abcdef0',
  status: 'pending',
}

const deliveringStatus: WorkTypeStatus = {
  ...baseStatus,
  delivery_next_part: 1,
  delivery_parts: 2,
  status: 'delivering',
}

const errorStatus: WorkTypeStatus = {
  ...baseStatus,
  status: 'error',
  error: 'The role instructions could not be injected.',
}

const layoutDecorator: Decorator = (Story, context) => (
  <div
    data-layout={context.args['isMobile'] === true ? 'mobile' : 'desktop'}
    style={{
      width: context.args['isMobile'] === true ? 390 : 560,
      minHeight: 180,
    }}
  >
    <Story />
  </div>
)

const meta = {
  component: PersistentWorkTypeStatus,
  args: {
    status: baseStatus,
    open: true,
    skillModifiedAt: '2026-12-01T10:51:00.000Z',
  },
  decorators: [layoutDecorator],
} satisfies Meta<typeof PersistentWorkTypeStatus>

export default meta
type Story = StoryObj<typeof meta>

export const Applied: Story = {
  name: 'The current role is applied',
}

export const Pending: Story = {
  name: 'The role update waits for the next hook',
  args: { status: pendingStatus },
}

export const Delivering: Story = {
  name: 'The role is being delivered in parts',
  args: { status: deliveringStatus },
}

export const Error: Story = {
  name: 'The role injection shows its error',
  args: { status: errorStatus },
}

export const NoRole: Story = {
  name: 'The usage row has no role status',
  args: { status: null, open: false },
}

export const AppliedOnIPhone: Story = {
  name: 'The current role is applied on iPhone',
  args: { isMobile: true },
}

export const PendingOnIPhone: Story = {
  name: 'The role update waits for the next hook on iPhone',
  args: { isMobile: true, status: pendingStatus },
}

export const DeliveringOnIPhone: Story = {
  name: 'The role is being delivered in parts on iPhone',
  args: { isMobile: true, status: deliveringStatus },
}

export const ErrorOnIPhone: Story = {
  name: 'The role injection shows its error on iPhone',
  args: { isMobile: true, status: errorStatus },
}

export const NoRoleOnIPhone: Story = {
  name: 'The usage row has no role status on iPhone',
  args: { isMobile: true, status: null, open: false },
}
