import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionSheetStatus } from '#components/session-sheet-status'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Review the sample service changes',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const meta = {
  component: SessionSheetStatus,
  args: { session },
} satisfies Meta<typeof SessionSheetStatus>

export default meta
type Story = StoryObj<typeof meta>

export const NeedsAction: Story = {
  name: 'A session waiting for a review shows Review in yellow',
}

export const Working: Story = {
  name: 'A working session shows a round blue mark',
  args: {
    session: {
      ...session,
      category: 'in_progress',
      activityStatus: 'working',
      kind: null,
    },
  },
}

export const Done: Story = {
  name: 'A Done session shows Done in a dim color',
  args: { session: { ...session, category: 'done', kind: null } },
}

export const Later: Story = {
  name: 'A session set aside shows Later in gray',
  args: { session: { ...session, category: 'later', kind: null } },
}

export const Failed: Story = {
  name: 'A failed session shows Error in red',
  args: { session: { ...session, kind: 'Error' } },
}
