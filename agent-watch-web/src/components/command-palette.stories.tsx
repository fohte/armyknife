import type { Meta, StoryObj } from '@storybook/react-vite'
import { http, HttpResponse } from 'msw'

import { CommandPalette } from '#components/command-palette'
import type { Session } from '#types'

const sessions: Session[] = [
  {
    id: 'session-review',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Review the notification rollout',
    preview: null,
    elapsedSeconds: 8,
    unread: true,
    task: {
      id: 'task-notifications',
      number: 42,
      title: 'Improve notifications',
      priority: 1,
    },
    tasks: [
      {
        id: 'task-notifications',
        number: 42,
        title: 'Improve notifications',
        priority: 1,
      },
      {
        id: 'task-delivery',
        number: 43,
        title: 'Document delivery behavior',
        priority: null,
      },
    ],
    repo: 'example/web-app',
    branch: 'feature/notification-rollout',
    engine: 'claude',
    canOpenInTerminal: true,
    project: 'notification refresh',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-tests',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Add delivery retry coverage',
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: {
      id: 'task-notifications',
      number: 42,
      title: 'Improve notifications',
      priority: 1,
    },
    repo: 'example/web-app',
    branch: 'feature/retry-coverage',
    project: 'notification refresh',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-health',
    category: 'needs_action',
    isPaused: false,
    kind: 'Error',
    title: 'Investigate notification delivery errors',
    preview: null,
    elapsedSeconds: 720,
    unread: true,
    task: {
      id: 'task-notifications',
      number: 42,
      title: 'Improve notifications',
      priority: 1,
    },
    repo: 'example/web-app',
    branch: 'feature/notification-health',
    canOpenInTerminal: true,
    project: 'notification refresh',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-deploy',
    category: 'needs_action',
    isPaused: false,
    kind: 'Plan',
    title: 'Plan notification deployment',
    preview: null,
    elapsedSeconds: 120,
    unread: true,
    task: {
      id: 'task-deployment',
      number: 57,
      title: 'Prepare a deployment plan',
      priority: null,
    },
    repo: 'example/web-app',
    branch: 'feature/notification-deploy',
    canOpenInTerminal: true,
    project: 'notification refresh',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'session-docs',
    category: 'done',
    isPaused: false,
    kind: null,
    title: 'Update the setup guide',
    preview: null,
    elapsedSeconds: 21_600,
    unread: false,
    task: null,
    repo: 'example/handbook',
    branch: null,
    project: 'developer guides',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
]

// The scope tabs scroll sideways on a narrow phone.
const scrollingScopes = '.command-palette-scopes'

const meta = {
  component: CommandPalette,
  parameters: {
    overflowCheck: { ignoreSelectors: [scrollingScopes] },
    msw: {
      handlers: [
        http.get('/api/sessions/:sessionId/actions', () =>
          HttpResponse.json({
            message: true,
            answerQuestion: false,
            interrupt: false,
            openInTerminal: true,
            rewind: false,
            restart: true,
          }),
        ),
      ],
    },
  },
  args: {
    sessions,
    recentSessionIds: ['session-tests', 'session-docs'],
    onClose: () => undefined,
    onCloseSession: () => undefined,
    onRestartSession: () => undefined,
    onOpenSession: () => undefined,
    onOpenSessionBeside: () => undefined,
    onLater: () => undefined,
    onOpenInTerminal: () => undefined,
    onRunCommand: () => undefined,
  },
} satisfies Meta<typeof CommandPalette>

export default meta
type Story = StoryObj<typeof meta>

export const NothingIsTyped: Story = {
  name: 'Needs-action sessions, recent activity, and commands appear by default',
}

export const SearchShowsMatchingDestinations: Story = {
  name: 'Matching sessions, tasks, and projects appear while searching',
  args: { initialQuery: 'notification' },
}

export const OpenSessionCanBeClosedAfterAsking: Story = {
  name: 'Close this session says it asks before closing the open conversation',
  args: { initialQuery: '>close', openSessionId: 'session-review' },
}

export const OpenDoneSessionClosesWithoutAsking: Story = {
  name: 'Close this session on a Done conversation does not say it asks',
  args: { initialQuery: '>close', openSessionId: 'session-docs' },
}

export const EndedSessionCannotBeClosed: Story = {
  name: 'Close this session is absent while the open conversation has ended',
  args: {
    initialQuery: '>close',
    openSessionId: 'session-review',
    sessions: sessions.map((session) => ({ ...session, isEnded: true })),
  },
}

export const NoConversationIsOpen: Story = {
  name: 'Close this session is absent while no conversation is open',
  args: { initialQuery: '>close' },
}

export const TaskScopeShowsMatchingTasks: Story = {
  name: 'The task scope shows matching tq tasks',
  args: { initialQuery: '#notification' },
}

export const PickedTaskShowsItsSessions: Story = {
  name: 'A picked task is a chip above the list of its sessions',
  args: { initialPickedItemId: 'task:task-notifications' },
}

export const PickedTaskOnAPhone: Story = {
  name: 'On a phone the chip of a picked task is cut short beside the input',
  args: { initialPickedItemId: 'task:task-notifications', mobile: true },
  parameters: {
    viewport: { defaultViewport: 'mobile1' },
    // The 44px hit area of the chip's × reaches past the chip on purpose.
    overflowCheck: {
      ignoreSelectors: [scrollingScopes, '.command-palette-chip'],
    },
  },
}

export const BranchSearchShowsSessionActions: Story = {
  name: 'The actions of a session lie over the list it was picked from',
  args: {
    initialQuery: 'feature/notification-rollout',
    initialActionItemId: 'session-review',
  },
}

export const TerminalOpenRequestIsSending: Story = {
  name: 'The terminal action shows progress while its request is sending',
  args: {
    initialQuery: 'feature/notification-rollout',
    initialActionItemId: 'session-review',
    pendingFocusSessionId: 'session-review',
  },
}

export const TaskActionsOverTheList: Story = {
  name: 'The actions of a task lie over the list and offer Open in tq',
  args: {
    initialQuery: '#notification',
    initialActionItemId: 'task:task-notifications',
  },
}

export const TaskActionsOnAPhone: Story = {
  name: 'On a phone the actions of a task lie over the list',
  args: {
    initialQuery: '#notification',
    initialActionItemId: 'task:task-notifications',
    mobile: true,
  },
  globals: { viewport: { value: 'mobile1' } },
}

export const SessionActionsOnAPhone: Story = {
  name: 'On a phone every action of a session fits over the list',
  args: {
    initialQuery: 'feature/notification-rollout',
    initialActionItemId: 'session-review',
    mobile: true,
  },
  globals: { viewport: { value: 'mobile1' } },
}

export const TaskSheetOnAPhone: Story = {
  name: 'On a phone the actions sheet of a task lies over the palette',
  args: {
    initialQuery: '#notification',
    initialSheetItemId: 'task:task-notifications',
    mobile: true,
  },
  globals: { viewport: { value: 'mobile1' } },
}
