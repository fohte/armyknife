import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'in_progress',
  activityStatus: 'working',
  isPaused: false,
  kind: null,
  title: 'Implement the sample workflow',
  preview: null,
  elapsedSeconds: 42,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const meta = {
  component: SessionCloseConfirmation,
  args: {
    session,
    onCancel: () => undefined,
    onConfirm: () => undefined,
  },
} satisfies Meta<typeof SessionCloseConfirmation>

export default meta
type Story = StoryObj<typeof meta>

export const WorkingSession: Story = {
  name: 'The dialog explains that closing stops active work',
}

export const QuestionSession: Story = {
  name: 'The dialog explains that the question will stay unanswered',
  args: {
    session: {
      ...session,
      category: 'needs_action',
      kind: 'Question',
      activityStatus: 'waiting',
    },
  },
}

export const WaitingSessionWithBackgroundTasks: Story = {
  name: 'The dialog warns that closing a waiting session stops its background work',
  args: {
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'waiting',
      waitingForBackgroundTasks: true,
    },
  },
}

export const SessionWithLivingChildren: Story = {
  name: 'The dialog lists living children and requires a choice',
  args: {
    children: [
      {
        ...session,
        id: 'sample-child-session',
        category: 'in_progress',
        title: 'Review the sample workflow',
        ancestorSessionIds: [session.id],
      },
      {
        ...session,
        id: 'sample-waiting-child',
        category: 'needs_action',
        title: 'Prepare the sample report',
        ancestorSessionIds: [session.id],
      },
    ],
  },
}

export const MobileSheet: Story = {
  name: 'The mobile dialog appears as a bottom sheet',
  args: { mobile: true },
}
