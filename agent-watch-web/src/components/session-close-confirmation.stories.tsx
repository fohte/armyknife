import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import type { BackgroundTask, Session } from '#types'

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

export const UnansweredTodo: Story = {
  name: 'The dialog lists the to-do the session is waiting for',
  args: {
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Todo',
      waitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
      ],
    },
  },
}

export const DoneSessionWithLaterTodo: Story = {
  name: 'The dialog lists the to-do set aside for later in a Done session',
  args: {
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      todoLaterCount: 1,
      unlistedWaitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
      ],
    },
  },
}

export const DoneSessionWithSeveralLaterTodos: Story = {
  name: 'The dialog lists every to-do set aside for later in a Done session',
  args: {
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      todoLaterCount: 3,
      unlistedWaitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:01Z',
          title: 'Check the sample output',
        },
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:02Z',
          title: 'Review the example results',
        },
      ],
    },
  },
}

export const StoppedWithoutRequest: Story = {
  name: 'The dialog explains that the stopped session asked for nothing',
  args: {
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'stopped',
      kind: 'Stopped',
    },
  },
}

const stoppedSession: Session = {
  ...session,
  category: 'waiting',
  activityStatus: 'stopped',
  waitingForBackgroundTasks: true,
  runningTaskCounts: { backgroundTasks: 2, subagents: 1 },
}

const tasks: BackgroundTask[] = [
  {
    id: 'sample-benchmark',
    description: 'Run the sample benchmark',
    elapsedSeconds: 250,
    kind: 'background_task',
  },
  {
    id: 'sample-server',
    description:
      'Serve the sample documentation site with every optional section enabled',
    elapsedSeconds: 760,
    kind: 'background_task',
  },
  {
    id: 'sample-subagent',
    description: 'Look for unused sample settings',
    elapsedSeconds: 112,
    kind: 'subagent',
  },
]

export const SeveralUnansweredTodos: Story = {
  name: 'The dialog lists every to-do and the running work below them',
  args: {
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Todo',
      runningTaskCounts: { backgroundTasks: 1, subagents: 0 },
      waitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:01Z',
          title: 'Check the sample output',
        },
      ],
    },
    runningWork: { status: 'loaded', tasks: tasks.slice(0, 1), loadedAt: null },
  },
}

export const RunningWorkLoading: Story = {
  name: 'The dialog shows counted placeholder rows while the running work loads',
  args: { session: stoppedSession, runningWork: { status: 'loading' } },
}

export const RunningWorkLoadingMobile: Story = {
  name: 'The mobile sheet shows counted placeholder rows while the running work loads',
  args: { ...RunningWorkLoading.args, mobile: true },
}

export const RunningWorkListed: Story = {
  name: 'The dialog lists every running task that closing stops',
  args: {
    session: stoppedSession,
    runningWork: { status: 'loaded', tasks, loadedAt: null },
  },
}

export const RunningWorkListedMobile: Story = {
  name: 'The mobile sheet lists every running task that closing stops',
  args: { ...RunningWorkListed.args, mobile: true },
}

export const OneRunningTask: Story = {
  name: 'The dialog speaks of a single running task',
  args: {
    session: {
      ...stoppedSession,
      runningTaskCounts: { backgroundTasks: 1, subagents: 0 },
    },
    runningWork: {
      status: 'loaded',
      tasks: tasks.slice(0, 1),
      loadedAt: null,
    },
  },
}

export const OneRunningTaskMobile: Story = {
  name: 'The mobile sheet speaks of a single running task',
  args: { ...OneRunningTask.args, mobile: true },
}

export const RunningWorkFailed: Story = {
  name: 'The dialog offers a retry when the running work cannot be loaded',
  args: { session: stoppedSession, runningWork: { status: 'failed' } },
}

export const RunningWorkFailedMobile: Story = {
  name: 'The mobile sheet offers a retry when the running work cannot be loaded',
  args: { ...RunningWorkFailed.args, mobile: true },
}

export const QuestionSessionWithRunningWork: Story = {
  name: 'The question dialog adds the tasks that closing also stops',
  args: {
    session: {
      ...session,
      category: 'needs_action',
      kind: 'Question',
      activityStatus: 'waiting',
      runningTaskCounts: { backgroundTasks: 2, subagents: 1 },
    },
    runningWork: { status: 'loaded', tasks, loadedAt: null },
  },
}

export const QuestionSessionWithRunningWorkMobile: Story = {
  name: 'The mobile question sheet adds the tasks that closing also stops',
  args: { ...QuestionSessionWithRunningWork.args, mobile: true },
}

const proposalSession: Session = {
  ...session,
  category: 'needs_action',
  kind: 'Proposal',
}

export const ProposalSessionWhileWorking: Story = {
  name: 'The proposal dialog adds that closing also stops the running turn',
  args: { session: proposalSession },
}

export const ProposalSessionWhileWorkingMobile: Story = {
  name: 'The mobile proposal sheet adds that closing also stops the running turn',
  args: { ...ProposalSessionWhileWorking.args, mobile: true },
}

export const LaterSessionWhileWorking: Story = {
  name: 'The Later dialog adds that closing also stops the running turn',
  args: { session: { ...session, category: 'later' } },
}

export const ProposalSessionWhileWorkingWithRunningWork: Story = {
  name: 'The proposal dialog adds the running turn and then the running tasks',
  args: {
    session: {
      ...proposalSession,
      runningTaskCounts: { backgroundTasks: 2, subagents: 1 },
    },
    runningWork: { status: 'loaded', tasks, loadedAt: null },
  },
}

const livingChildren = [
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
] satisfies readonly Session[]

export const SessionWithLivingChildren: Story = {
  name: 'The dialog offers three actions and lists every living child',
  args: { children: livingChildren },
}

export const DoneSessionWithLivingChildren: Story = {
  name: 'The Done dialog warns that child sessions remain open',
  args: {
    session: { ...session, category: 'done', activityStatus: 'stopped' },
    children: livingChildren,
  },
}

export const DoneSessionWithLivingChildrenAndLaterTodo: Story = {
  name: 'The Done dialog shows child sessions above to-dos set aside for later',
  args: {
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      todoLaterCount: 1,
      unlistedWaitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
      ],
    },
    children: livingChildren,
  },
}

export const DoneSessionWithLivingChildrenMobile: Story = {
  name: 'The mobile sheet stacks actions for a Done session with living children',
  args: { ...DoneSessionWithLivingChildren.args, mobile: true },
}

export const MobileSheet: Story = {
  name: 'The mobile dialog appears as a bottom sheet',
  args: { mobile: true },
}
