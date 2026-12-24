import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { InboxView } from '#components/inbox-view'
import { listInboxItems } from '#inbox-items'
import type { Session, WaitingItem } from '#types'

function waiting(
  kind: WaitingItem['kind'],
  secondsAgo: number,
  item: Partial<WaitingItem> = {},
): WaitingItem {
  return {
    kind,
    since: new Date(Date.now() - secondsAgo * 1_000).toISOString(),
    ...item,
  }
}

function sampleSession(
  id: string,
  category: Session['category'],
  title: string,
  overrides: Partial<Session> = {},
): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: null,
    title,
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: null,
    tasks: [],
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...overrides,
  }
}

const sessions: Session[] = [
  {
    id: 'sample-later',
    category: 'later',
    isPaused: false,
    categoryWhenNotLater: 'needs_action',
    kind: 'Question',
    title: 'Review the service retry policy',
    preview: 'Can retries also use backoff?',
    elapsedSeconds: 120,
    unread: true,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    laterUntil: '2030-01-02T09:00:00.000Z',
  },
  {
    id: 'sample-later-secondary',
    category: 'later',
    isPaused: false,
    categoryWhenNotLater: 'in_progress',
    kind: null,
    title: 'Wait for the staging build',
    preview: null,
    elapsedSeconds: 240,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    laterUntil: '2030-01-02T10:00:00.000Z',
  },
  {
    id: 'sample-question',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Update retry handling',
    preview: 'Should retries stop after three attempts?',
    elapsedSeconds: 8,
    unread: true,
    task: {
      id: 'sample-task',
      number: 2048,
      title: 'Improve request reliability',
      priority: 1,
    },
    repo: 'example/service',
    project: 'sample project',
    ancestorSessionIds: [],
    parent: null,
    pullRequest: null,
    isToday: true,
    waitingItems: [
      waiting('Question', 8, {
        title: 'Should retries stop after three attempts?',
      }),
      waiting('Todo', 180, { seq: 1, title: 'Try a retry on staging' }),
    ],
  },
  ...Array.from({ length: 5 }, (_, index) =>
    sampleSession(
      `sample-action-${String(index + 1)}`,
      'needs_action',
      `Review the delivery check ${String(index + 1)}`,
      {
        preview: 'The latest update needs your attention.',
        elapsedSeconds: 120 + index * 60,
        unread: index < 3,
        waitingItems: [
          [
            waiting('Review', 120, {
              document: {
                id: 'sample-document',
                kind: 'review_replies',
                target: { title: 'Add a check before delivery' },
              },
            }),
            waiting('Error', 240, { title: 'Tests exited with code 101' }),
            waiting('Plan', 300, { title: 'Plan for a staged rollout' }),
            waiting('Approve', 360, { tool: 'Bash' }),
            waiting('Proposal', 720, {
              seq: 2,
              title: 'Where to send the alerts',
            }),
          ][index] ?? waiting('Question', 60),
        ],
      },
    ),
  ),
  {
    id: 'sample-work',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Add request metrics',
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: null,
    repo: 'example/observability',
    project: 'sample project',
    ancestorSessionIds: [],
    parent: null,
    pullRequest: null,
  },
  {
    id: 'sample-done',
    category: 'done',
    isPaused: false,
    kind: null,
    title: 'Document request limits',
    preview: null,
    elapsedSeconds: 3600,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    ancestorSessionIds: [],
    parent: null,
    pullRequest: { number: 2049, state: 'Merged' },
  },
  ...Array.from({ length: 3 }, (_, index) =>
    sampleSession(
      `sample-done-extra-${String(index + 1)}`,
      'done',
      `Document the delivery result ${String(index + 1)}`,
      {
        elapsedSeconds: 7200 + index * 3600,
        repo: 'example/service',
      },
    ),
  ),
]

const iPhoneViewportDecorator: Decorator = (Story) => (
  <div
    className="story-mobile-layout"
    data-layout="mobile"
    style={{
      width: '390px',
      height: '844px',
      display: 'flex',
      position: 'relative',
    }}
  >
    <Story />
  </div>
)

const meta = {
  component: InboxView,
  args: {
    sessions,
    selectedId: 'sample-question',
    selectedGroupId: listInboxItems(sessions)[0]?.key ?? null,
    loaded: true,
    error: null,
    connectionError: null,
    lastUpdatedAt: new Date(2026, 0, 1, 22, 0).getTime(),
    onSelect: () => undefined,
    laterExpanded: false,
    onToggleLater: () => undefined,
    onToggleToday: () => undefined,
    isMobile: false,
    doneExpanded: false,
    onToggleDone: () => undefined,
    onCloseDone: () => undefined,
    onSaveView: () => undefined,
    onSaveViewOpenChange: () => undefined,
    onSaveViewNameChange: () => undefined,
  },
  decorators: [
    (Story, context) => (
      <div
        className={
          context.args.isMobile
            ? 'story-inbox-container story-mobile-layout'
            : 'story-inbox-container'
        }
        data-layout={context.args.isMobile ? 'mobile' : 'desktop'}
        style={context.args.isMobile ? { width: '100%' } : undefined}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof InboxView>

export default meta
type Story = StoryObj<typeof meta>

export const InboxHasSessionsAcrossStatuses: Story = {
  name: 'The inbox lists one row per waiting item above the Later and Done rows',
}

export const InboxHasNoFilters: Story = {
  name: 'The inbox shows the filter shortcut before any filters are set',
  args: { filterQuery: '' },
}

export const InboxShowsCompletedSessions: Story = {
  name: 'The desktop inbox shows the completed sessions under the Done row',
  args: { doneExpanded: true },
}

export const InboxExcludesFoldedTodoSessionsFromCloseAll: Story = {
  name: 'The Done row dims Close all when its only session keeps a to-do for later',
  args: {
    doneExpanded: true,
    selectedId: null,
    sessions: [
      sampleSession('sample-todo-done', 'done', 'Choose a notification sound', {
        todoLaterCount: 1,
        todoLaterTitle: 'Check the alert sound on a phone',
      }),
    ],
  },
}

export const InboxFiltersSessionsByProjectAndKind: Story = {
  name: 'The inbox shows project and kind filters as removable chips',
  args: { filterQuery: 'project:sample project kind:question,review' },
}

export const InboxFiltersCanBeSavedAsAView: Story = {
  name: 'The filtered inbox offers a button to save its view',
  args: { filterQuery: 'project:sample project kind:question,review' },
}

export const InboxNamesASavedView: Story = {
  name: 'The filtered inbox shows the saved view name field',
  args: {
    filterQuery: 'project:sample project kind:question,review',
    saveViewOpen: true,
    saveViewName: 'Sample questions',
  },
}

export const InboxFilterDialogIsOpen: Story = {
  name: 'The filter dialog shows available session values and counts',
  args: { filterQuery: 'project:sample project', filterDialogOpen: true },
}

export const IPhoneFilterIsOpen: Story = {
  name: 'The iPhone shows the full-screen filter with the available values',
  parameters: {
    overflowCheck: { ignoreSelectors: ['.inbox-filter-fields'] },
  },
  args: {
    isMobile: true,
    filterQuery: 'kind:question,review',
    filterDialogOpen: true,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneInboxShowsFilteredSessions: Story = {
  name: 'The iPhone shows matching sessions with removable filter chips',
  args: {
    isMobile: true,
    filterQuery: 'project:sample project kind:question,review',
    selectedId: null,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneInboxSavesTheFilteredView: Story = {
  name: 'The iPhone shows the Save view sheet for its active filters',
  args: {
    isMobile: true,
    filterQuery: 'project:sample project kind:question,review',
    saveViewOpen: true,
    saveViewName: 'Sample service reviews',
    selectedId: null,
  },
  decorators: [iPhoneViewportDecorator],
}

export const InboxIsLoading: Story = {
  name: 'The inbox shows a loading state before the first response',
  args: { sessions: [], loaded: false },
}

export const InboxHasOnlyWorkingAndWaitingSessions: Story = {
  name: 'The inbox shows an empty state when every session is working or waiting',
  args: {
    selectedId: null,
    sessions: [
      sampleSession('sample-working', 'in_progress', 'Add request metrics'),
      sampleSession('sample-waiting', 'waiting', 'Wait for the review', {
        waitingReason: 'Waiting for a reviewer response',
      }),
    ],
  },
}

export const InboxHasNoSessions: Story = {
  name: 'The inbox shows an empty state when there are no sessions',
  args: { sessions: [], loaded: true, selectedId: null },
}

export const InboxCannotLoadSessions: Story = {
  name: 'The inbox explains when a session request fails',
  args: {
    sessions: [],
    loaded: false,
    error: 'Unable to load sessions. Reconnecting…',
  },
}

export const InboxFitsAnIPhone: Story = {
  name: 'The inbox uses its narrow layout on an iPhone',
  args: {
    isMobile: true,
    selectedId: null,
    laterExpanded: false,
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{
          width: '390px',
          height: '844px',
          display: 'flex',
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const IPhoneInboxShowsItsLastUpdateWhenDisconnected: Story = {
  name: 'The iPhone inbox shows its last update when disconnected',
  args: {
    isMobile: true,
    error: 'The session feed disconnected.',
    connectionError: 'The session feed disconnected.',
    selectedId: null,
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{
          width: '390px',
          height: '844px',
          display: 'flex',
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const IPhoneInboxHasNoLaterSessions: Story = {
  name: 'The iPhone inbox says nothing is waiting under its empty Later section',
  args: {
    isMobile: true,
    sessions: [],
    selectedId: null,
    laterExpanded: false,
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{
          width: '390px',
          height: '844px',
          display: 'flex',
        }}
      >
        <Story />
      </div>
    ),
  ],
}

const waitingPullRequest = {
  id: 'https://example.test/org/service/pull/6817',
  kind: 'github_pull_request',
  reference: 'https://example.test/org/service/pull/6817',
  title: 'Retry uploads after a rate limit',
  url: 'https://example.test/org/service/pull/6817',
  state: 'waiting',
} as const

const waitingTask = {
  id: 'fixture-task-6818',
  kind: 'tq_task',
  reference: '6818',
  title: 'Set a retry limit',
  url: null,
  state: 'waiting',
} as const

const laterGroupSessions: Session[] = [
  sampleSession(
    'fixture-later-session-a',
    'later',
    'Review upload retry behavior',
    {
      untilDone: {
        waiting: true,
        taskId: 'fixture-wait-6817',
        targets: [waitingPullRequest, waitingTask],
      },
    },
  ),
  sampleSession('fixture-later-session-b', 'later', 'Add retry coverage', {
    untilDone: {
      waiting: true,
      taskId: 'fixture-wait-6817',
      targets: [waitingPullRequest, waitingTask],
    },
  }),
  sampleSession(
    'fixture-timed-later-session',
    'later',
    'Check the next deployment window',
    { laterUntil: '2030-05-02T10:00:00.000Z' },
  ),
]

export const LaterGroupsShowTheirWaitingTargets: Story = {
  name: 'The desktop Later section groups sessions by their waiting targets',
  args: {
    sessions: laterGroupSessions,
    selectedId: null,
    laterExpanded: true,
  },
}

export const IPhoneLaterGroupsShowTheirWaitingTargets: Story = {
  name: 'The iPhone Later section shows grouped waits before timed sessions',
  args: {
    isMobile: true,
    sessions: laterGroupSessions,
    selectedId: null,
    laterExpanded: true,
  },
  decorators: [iPhoneViewportDecorator],
}

const multiTargetLaterSession = sampleSession(
  'fixture-multi-target-later-session',
  'later',
  'Review upload retries across both targets',
  {
    untilDone: {
      waiting: true,
      taskId: 'fixture-wait-6819',
      targets: [waitingPullRequest, waitingTask],
    },
  },
)

export const MultiTargetSessionAppearsInEachDesktopGroup: Story = {
  name: 'The desktop Later section places a session in each target group',
  args: {
    sessions: [multiTargetLaterSession],
    selectedId: null,
    laterExpanded: true,
  },
}

export const MultiTargetSessionAppearsInEachIPhoneGroup: Story = {
  name: 'The iPhone Later section places a session in each target group',
  args: {
    isMobile: true,
    sessions: [multiTargetLaterSession],
    selectedId: null,
    laterExpanded: true,
  },
  decorators: [iPhoneViewportDecorator],
}

const failedWaitTarget = {
  ...waitingPullRequest,
  state: 'failed',
} as const

const failedWaitSession = sampleSession(
  'fixture-failed-wait-session',
  'needs_action',
  'Review the failed upload change',
  {
    waitingItems: [
      waiting('Question', 90, { title: 'Should the upload change be redone?' }),
    ],
    untilDoneNeedsAction: true,
    untilDoneResult: {
      outcome: 'failed',
      taskId: 'fixture-wait-6817',
      targets: [failedWaitTarget],
      occurredAt: '2030-05-02T10:00:00.000Z',
      reason: 'The pull request closed before merging.',
    },
  },
)

export const InboxShowsAFailedWait: Story = {
  name: 'The inbox explains a failed wait in red on the item of its session',
  args: {
    sessions: [failedWaitSession],
    selectedId: null,
  },
}

export const IPhoneInboxShowsAFailedWait: Story = {
  name: 'The iPhone inbox explains a failed wait in red on the item',
  args: {
    isMobile: true,
    sessions: [failedWaitSession],
    selectedId: null,
  },
  decorators: [iPhoneViewportDecorator],
}

export const IPhoneInboxShowsCompletedSessions: Story = {
  name: 'The iPhone inbox shows expanded completed sessions',
  args: {
    isMobile: true,
    laterExpanded: false,
    doneExpanded: true,
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        data-layout="mobile"
        style={{
          width: '390px',
          height: '844px',
          display: 'flex',
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const InboxGroupsItemsByProject: Story = {
  name: 'The project sort puts a project heading over its items',
  args: { sort: 'project' },
}

export const InboxHasOnlyLaterAndDoneSessions: Story = {
  name: 'The inbox shows only Later and Done when nothing waits for an answer',
  args: {
    selectedId: null,
    sessions: sessions.filter(
      (session) => session.category === 'later' || session.category === 'done',
    ),
  },
}

export const IPhoneInboxShowsStarredSessionsWhenNothingWaits: Story = {
  name: 'The iPhone inbox lists starred replies under Later and Done when nothing waits',
  args: {
    isMobile: true,
    selectedId: null,
    sessions: [
      ...sessions.filter(
        (session) =>
          session.category === 'later' || session.category === 'done',
      ),
      sampleSession('sample-starred', 'in_progress', 'Rework the resend', {
        preview: 'Capping the retries at three and adding a test.',
        isToday: true,
      }),
    ],
  },
  decorators: [iPhoneViewportDecorator],
}
