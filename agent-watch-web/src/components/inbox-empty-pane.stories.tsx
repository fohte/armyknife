import type { Meta, StoryObj } from '@storybook/react-vite'

import { InboxEmptyPane } from '#components/inbox-empty-pane'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-resend',
  category: 'in_progress',
  isPaused: false,
  kind: null,
  title: 'Rework the notification resend',
  preview: 'Capping the retries at three and adding a test.',
  elapsedSeconds: 60,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  isToday: true,
}

const meta = {
  component: InboxEmptyPane,
  args: {
    sessions: [
      session,
      {
        ...session,
        id: 'sample-retention',
        category: 'waiting',
        title: 'Decide how long to keep delivery logs',
        preview: null,
        elapsedSeconds: 120,
      },
    ],
    onSelectSession: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: 700, height: 360 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxEmptyPane>

export default meta
type Story = StoryObj<typeof meta>

export const Starred: Story = {
  name: 'Starred sessions are listed below the empty message',
}

export const PhoneStarred: Story = {
  name: 'The iPhone lists the starred sessions at its larger text size',
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{ width: 390 }}
      >
        <Story />
      </div>
    ),
  ],
}

export const NothingStarred: Story = {
  name: 'Without starred sessions only the empty message remains',
  args: { sessions: [] },
}
