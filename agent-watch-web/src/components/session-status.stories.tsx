import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionStatus } from '#components/session-status'

const meta = {
  component: SessionStatus,
} satisfies Meta<typeof SessionStatus>

export default meta
type Story = StoryObj<typeof meta>

export const NeedsAction: Story = {
  name: 'A session that needs action shows its kind icon',
  args: { session: { category: 'needs_action', kind: 'Question' } },
}

export const Failed: Story = {
  name: 'A failed session shows a red warning icon',
  args: { session: { category: 'needs_action', kind: 'Error' } },
}

export const Working: Story = {
  name: 'A working session shows a blue dot',
  args: { session: { category: 'in_progress', kind: null } },
}

export const Waiting: Story = {
  name: 'A waiting session shows a gray hourglass',
  args: { session: { category: 'waiting', kind: null } },
}

export const Done: Story = {
  name: 'A finished session shows a check mark',
  args: { session: { category: 'done', kind: null } },
}
