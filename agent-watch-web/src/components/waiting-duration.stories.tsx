import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitingDuration } from '#components/waiting-duration'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Rework the notification resend',
  preview: null,
  elapsedSeconds: 240,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const meta = {
  component: WaitingDuration,
  args: { session },
} satisfies Meta<typeof WaitingDuration>

export default meta
type Story = StoryObj<typeof meta>

export const Minutes: Story = {
  name: 'A short wait is counted in minutes',
}

export const Hours: Story = {
  name: 'A wait from an hour to under a day is counted in hours',
  args: { session: { ...session, elapsedSeconds: 7_200 } },
}

export const Days: Story = {
  name: 'A wait of a day or more is counted in days',
  args: { session: { ...session, elapsedSeconds: 172_800 } },
}
