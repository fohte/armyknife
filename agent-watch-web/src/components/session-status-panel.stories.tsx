import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentType } from 'react'

import { BackgroundTaskRowView } from '#components/running-task-row-view'
import { RunningTasksPanelView } from '#components/running-tasks-panel-view'
import { SessionStatusPanel } from '#components/session-status-panel'
import { SessionTasksPanel } from '#components/session-tasks-panel'
import { SessionTreePanel } from '#components/session-tree-panel'
import type { BackgroundTask, SessionTask, SessionTreeNode } from '#types'

const defaultStatusViewport = (Story: ComponentType) => (
  <div style={{ width: '420px', height: '600px', display: 'flex' }}>
    <Story />
  </div>
)

const meta = {
  title: 'Session/StatusPanel',
  component: SessionStatusPanel,
  args: {
    tabs: [],
    activeTabId: null,
    onTabChange: () => undefined,
    onClose: () => undefined,
  },
} satisfies Meta<typeof SessionStatusPanel>

export default meta
type Story = StoryObj<typeof meta>

export const OneRunningItemIsAvailable: Story = {
  name: 'The panel shows a count for one running item',
  decorators: [defaultStatusViewport],
  args: {
    tabs: [
      {
        id: 'running',
        label: 'Running',
        count: 1,
        content: <div className="session-status-preview">One running task</div>,
      },
    ],
    activeTabId: 'running',
  },
}

export const ManyTabsKeepCloseActionVisible: Story = {
  name: 'The panel scrolls many tabs while keeping the close action visible',
  decorators: [defaultStatusViewport],
  parameters: {
    overflowCheck: {
      ignoreSelectors: ['.session-status-panel-tablist'],
    },
  },
  args: {
    tabs: [
      'Running',
      'Browser preview',
      'Metrics dashboard',
      'Review queue',
      'Workspace integration with a long descriptive label',
      'Build output',
      'Deployment status',
      'Additional service view',
    ].map((label, index) => ({
      id: `view-${String(index + 1)}`,
      label,
      count: 1,
      content: <div className="session-status-preview">{label}</div>,
    })),
    activeTabId: 'view-8',
  },
}

export const NoTabsAreAvailable: Story = {
  name: 'The panel shows an empty state when no tabs have items',
  decorators: [defaultStatusViewport],
  args: {
    tabs: [],
    activeTabId: null,
  },
}

const statusTasks = (openCount: number, completedCount: number) => [
  ...Array.from({ length: openCount }, (_, index) => ({
    id: `status-open-task-${String(index + 1)}`,
    number: 2048 + index,
    title:
      [
        '通知の信頼性を上げる',
        '再送のテストを足す',
        '送信キューを分ける',
        '配信チェックを入れる',
      ][index] ?? '通知の再送処理を見直す',
    priority: index === 0 ? 1 : 2,
  })),
  ...Array.from({ length: completedCount }, (_, index) => ({
    id: `status-closed-task-${String(index + 1)}`,
    number: [2047, 2046, 2043, 2041][index % 4] ?? 2047,
    title:
      [
        '再送の上限を設定に出す',
        '送信キューを分ける',
        '失敗時の記録を残す',
        '再送のテストを足す',
      ][index % 4] ?? '再送の上限を設定に出す',
    priority: index % 3 === 0 ? 1 : null,
    isClosed: true,
    updatedAt: new Date(
      Date.now() - ([1, 2, 24, 48][index % 4] ?? 1) * 60 * 60 * 1_000,
    ).toISOString(),
  })),
]

type StatusStoryOptions = {
  size?: 'desktop' | 'phone'
  treeKeyboardFocus?: boolean
  openTaskCount?: number
}

const runningStatusContent = (
  <RunningTasksPanelView
    subagents={
      [
        {
          id: 'fixture-agent-task',
          description: '再送処理の呼び出し元を探す',
          elapsedSeconds: 42,
          kind: 'subagent',
          agentType: 'Explore',
        },
      ] satisfies BackgroundTask[]
    }
    backgroundTaskRows={[
      <BackgroundTaskRowView
        key="fixture-shell-task"
        task={{
          id: 'fixture-shell-task',
          description: 'cargo test -p service',
          elapsedSeconds: 65,
          kind: 'background_task',
        }}
        isOpen
        output={[
          'running 24 tests',
          'test retry::stops_after_limit ... ok',
          'test retry::backs_off ... ok',
        ].join('\n')}
        error={null}
        onToggle={() => undefined}
      />,
    ]}
  />
)

const statusTabs = ({
  size = 'desktop',
  treeKeyboardFocus = false,
  openTaskCount = 1,
}: StatusStoryOptions = {}) => [
  {
    id: 'running',
    label: 'Running',
    count: 2,
    content: runningStatusContent,
  },
  {
    id: 'tasks',
    label: 'Tasks',
    count: openTaskCount + 12,
    showCount: true,
    content: (
      <SessionTasksPanel
        repo="example/service"
        primaryTaskId="status-open-task-1"
        onMakePrimary={() => Promise.resolve(true)}
        tasks={statusTasks(openTaskCount, 12) satisfies SessionTask[]}
      />
    ),
  },
  {
    id: 'tree',
    label: 'Tree',
    count: 1,
    showCount: true,
    countTone: 'warning' as const,
    content: (
      <SessionTreePanel
        size={size}
        viewState={
          treeKeyboardFocus
            ? {
                expandedSessionIds: ['root-session', 'selected-session'],
                focusedSessionId: 'selected-session',
                treeHasFocus: true,
              }
            : null
        }
        selectedSessionId="selected-session"
        onSelectSession={() => undefined}
        sessions={
          [
            {
              id: 'root-session',
              parentId: null,
              engine: 'claude',
              workType: 'PM',
              category: 'in_progress',
              isActive: true,
              kind: null,
              title: '通知まわりの改修',
              preview: '通知の信頼性を上げる',
              elapsedSeconds: 720,
              task: {
                id: 'status-tree-task-1',
                number: 2048,
                title: '通知の信頼性を上げる',
                priority: 1,
              },
              repo: 'example/service',
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
            {
              id: 'selected-session',
              parentId: 'root-session',
              engine: 'claude',
              workType: 'development',
              category: 'needs_action',
              isActive: true,
              kind: 'Question',
              title: '通知の再送処理を見直す',
              preview: '再送処理を retry() にまとめました',
              elapsedSeconds: 8,
              task: {
                id: 'status-tree-task-2',
                number: 2048,
                title: '通知の信頼性を上げる',
                priority: 2,
              },
              repo: 'example/service',
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
            {
              id: 'record-session',
              parentId: 'selected-session',
              engine: 'codex',
              workType: 'development',
              category: 'in_progress',
              isActive: true,
              kind: null,
              title: '再送の記録を残す',
              preview: '失敗時の記録を残す',
              elapsedSeconds: 60,
              task: {
                id: 'status-tree-task-3',
                number: 2048,
                title: '通知の信頼性を上げる',
                priority: 1,
              },
              repo: 'example/service',
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
            {
              id: 'checks-session',
              parentId: 'root-session',
              engine: 'codex',
              workType: 'research',
              category: 'needs_action',
              isActive: true,
              kind: 'Review',
              title: '配信チェックの PR を確認する',
              preview: '配信チェックを入れる',
              elapsedSeconds: 120,
              task: {
                id: 'status-tree-task-4',
                number: 2050,
                title: '配信チェックを入れる',
                priority: 2,
              },
              repo: 'example/service',
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
            {
              id: 'queue-session',
              parentId: 'root-session',
              engine: 'claude',
              workType: 'development',
              category: 'done',
              isActive: false,
              kind: null,
              title: '送信キューを分ける',
              preview: '送信キューを分けました',
              elapsedSeconds: 7200,
              task: {
                id: 'status-tree-task-5',
                number: 2048,
                title: '通知の信頼性を上げる',
                priority: 1,
              },
              repo: 'example/service',
              vibeMode: { mode: 'disabled' },
              pullRequest: null,
            },
          ] satisfies SessionTreeNode[]
        }
      />
    ),
  },
]

const phoneStatusTabs = statusTabs({ size: 'phone', openTaskCount: 2 })
const phoneStatusManyTabs = statusTabs({ size: 'phone', openTaskCount: 4 })

const phoneStatusViewport = (Story: ComponentType) => (
  <div
    className="story-mobile-layout"
    style={{ width: '390px', height: '844px', display: 'flex' }}
  >
    <Story />
  </div>
)

const desktopStatusViewport = (Story: ComponentType) => (
  <div style={{ width: '640px', height: '900px', display: 'flex' }}>
    <Story />
  </div>
)

const phoneStatusStoryParameters = {
  overflowCheck: {
    ignoreSelectors: ['.session-status-panel-tablist'],
  },
}

const desktopStatusStory = (
  activeTabId: string,
  options: Omit<StatusStoryOptions, 'size'> = {},
) =>
  ({
    args: {
      tabs: statusTabs({ ...options, size: 'desktop' }),
      activeTabId,
    },
    decorators: [desktopStatusViewport],
  }) satisfies Story

export const StatusRunning: Story = {
  ...desktopStatusStory('running'),
  name: 'The desktop status panel shows running tasks.',
}

export const StatusTasks: Story = {
  ...desktopStatusStory('tasks', { openTaskCount: 2 }),
  name: 'The desktop status panel shows linked tasks.',
}

export const StatusTaskLinks: Story = {
  ...desktopStatusStory('tasks', { openTaskCount: 3 }),
  name: 'The desktop status panel shows multiple linked tasks.',
}

export const StatusTree: Story = {
  ...desktopStatusStory('tree'),
  name: 'The desktop status panel shows the session tree.',
}

export const StatusTreeKeyboardFocus: Story = {
  name: 'The desktop status tree shows its keyboard focus.',
  args: {
    tabs: statusTabs({ treeKeyboardFocus: true }),
    activeTabId: 'tree',
  },
  decorators: [desktopStatusViewport],
}

export const PhoneStatusRunning: Story = {
  name: 'The phone status page shows running tasks',
  args: {
    size: 'phone',
    sessionTitle: '通知の信頼性を上げる',
    tabs: phoneStatusTabs,
    activeTabId: 'running',
  },
  decorators: [phoneStatusViewport],
  parameters: phoneStatusStoryParameters,
}

export const PhoneStatusTasks: Story = {
  name: 'The phone status page shows linked tasks',
  args: {
    size: 'phone',
    sessionTitle: '通知の信頼性を上げる',
    tabs: phoneStatusTabs,
    activeTabId: 'tasks',
  },
  decorators: [phoneStatusViewport],
  parameters: phoneStatusStoryParameters,
}

export const PhoneStatusTasksMany: Story = {
  name: 'The phone status page shows several linked tasks',
  args: {
    size: 'phone',
    sessionTitle: '通知の信頼性を上げる',
    tabs: phoneStatusManyTabs,
    activeTabId: 'tasks',
  },
  decorators: [phoneStatusViewport],
  parameters: phoneStatusStoryParameters,
}

export const PhoneStatusTree: Story = {
  name: 'The phone status page shows the session tree',
  args: {
    size: 'phone',
    sessionTitle: '通知の信頼性を上げる',
    tabs: phoneStatusTabs,
    activeTabId: 'tree',
  },
  decorators: [phoneStatusViewport],
  parameters: phoneStatusStoryParameters,
}
