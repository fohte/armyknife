import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionStateLabel } from '#components/session-state-label'

const meta = {
  component: SessionStateLabel,
  args: {
    session: { category: 'needs_action', kind: 'Todo' },
  },
} satisfies Meta<typeof SessionStateLabel>

export default meta
type Story = StoryObj<typeof meta>

export const ToDo: Story = {
  name: 'A session waiting on a to-do has a yellow square',
}

export const Working: Story = {
  name: 'A working session has a blue dot and elapsed time',
  args: {
    session: {
      category: 'in_progress',
      kind: null,
      id: 'sample-session',
      elapsedSeconds: 18,
    },
    showWorkingElapsedTime: true,
  },
}

export const Done: Story = {
  name: 'A Done session has a check and muted label',
  args: { session: { category: 'done', kind: null } },
}
