import '#components/conversation-pane-view.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { ConversationHeaderContext } from '#components/conversation-header-context'
import type { Session, SessionTask } from '#types'

const primaryTask: SessionTask = {
  id: 'story-primary-task',
  number: 73,
  title: 'Stabilize queue recovery',
  priority: 2,
}

const desktopSession: Session = {
  id: 'story-desktop-session',
  engine: 'claude',
  category: 'in_progress',
  isPaused: false,
  kind: 'Message',
  title: 'Review queue recovery behavior',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: primaryTask,
  tasks: [primaryTask],
  repo: 'fictional-lab/queue-console',
  project: 'queue-console',
  parent: { id: 'story-parent-session', title: 'Coordinate queue maintenance' },
  ancestorSessionIds: ['story-parent-session'],
  branch: 'feature/queue-recovery',
  worktreePath: '/workspace/sample/queue-console/.worktrees/queue-recovery',
  pullRequest: null,
}

const meta = {
  component: ConversationHeaderContext,
  args: {
    session: desktopSession,
    onOpenTasks: () => undefined,
  },
  decorators: [
    (Story) => (
      <div className="conversation-pane" style={{ width: 680 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof ConversationHeaderContext>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopContextShowsTheBranch: Story = {
  name: 'The desktop context shows the task, repository, and branch',
}
