import type { Meta, StoryObj } from '@storybook/react-vite'
import { type ComponentProps, useState } from 'react'
import { createPortal } from 'react-dom'

import { SessionInfo } from '#components/session-info'
import { SessionPullRequestRows } from '#components/session-pull-requests'
import { SessionTreePanel } from '#components/session-tree-panel'
import type { PullRequest, SessionTreeNode } from '#types'

const pullRequests: PullRequest[] = [
  {
    number: 2050,
    state: 'Open',
    owner: 'example',
    repo: 'service',
    title: 'Move retries into one helper',
    headSha: 'sample-head-sha',
    ciState: 'Successful',
    isCurrentBranch: true,
  },
]

const sessions: SessionTreeNode[] = [
  {
    id: 'fixture-session',
    parentId: null,
    engine: 'claude',
    workType: 'development',
    category: 'in_progress',
    isActive: true,
    kind: null,
    title: 'Review the delivery retry flow',
    preview: null,
    elapsedSeconds: 45,
    task: null,
    repo: 'example/service',
    vibeMode: { mode: 'disabled' },
    pullRequest: null,
  },
]

function SessionInfoWithContents(props: ComponentProps<typeof SessionInfo>) {
  const [target, setTarget] = useState<HTMLDivElement | null>(null)
  return (
    <>
      <SessionInfo {...props} onPullRequestListTarget={setTarget} />
      {target === null
        ? null
        : createPortal(
            <SessionPullRequestRows
              pullRequests={props.pullRequests}
              repo="example/service"
              isMobile={props.isMobile}
              onMerge={() => undefined}
            />,
            target,
          )}
    </>
  )
}

const meta = {
  component: SessionInfo,
  args: {
    isMobile: false,
    sessionId: 'fixture-session',
    onClose: () => undefined,
    pullRequests,
    repo: 'example/service',
    onPullRequestListTarget: () => undefined,
    backgroundTasks: [
      {
        id: 'fixture-agent-task',
        description: 'Find the callers of the retry helper',
        elapsedSeconds: 72,
        kind: 'subagent',
        agentType: 'Explore',
      },
      {
        id: 'fixture-shell-task',
        description: 'cargo test -p fictional-crate',
        elapsedSeconds: 31,
        kind: 'background_task',
      },
    ],
    tasks: [
      {
        id: 'example-open-task',
        number: 2048,
        title: 'Improve request reliability',
        priority: 1,
      },
      {
        id: 'example-completed-task',
        number: 2047,
        title: 'Document request behavior',
        priority: null,
        isClosed: true,
      },
    ],
    primaryTaskId: 'example-open-task',
    onMakePrimary: () => Promise.resolve(true),
    tree: {
      count: sessions.length,
      content: (
        <SessionTreePanel
          sessions={sessions}
          selectedSessionId="fixture-session"
          onSelectSession={() => undefined}
        />
      ),
    },
  },
  render: (args) => <SessionInfoWithContents {...args} />,
  decorators: [
    (Story, { args }) => (
      <div style={{ width: args.isMobile ? 390 : 300, height: 720 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfo>

export default meta
type Story = StoryObj<typeof meta>

export const EverySectionHasItems: Story = {
  name: 'The column lists pull requests, running work, tasks and the tree',
}

export const PhoneContents: Story = {
  name: 'The iPhone contents use taller rows and side insets',
  args: {
    isMobile: true,
    tree: {
      count: sessions.length,
      content: (
        <SessionTreePanel
          sessions={sessions}
          selectedSessionId="fixture-session"
          onSelectSession={() => undefined}
          size="phone"
        />
      ),
    },
  },
}

export const EverySectionIsEmpty: Story = {
  name: 'The column says there are no items when every section is empty',
  args: {
    pullRequests: [],
    backgroundTasks: [],
    tasks: [],
    primaryTaskId: null,
    tree: null,
  },
}

export const FinishedPullRequestsFolded: Story = {
  name: 'The merged and closed pull requests fold into one row under the open ones',
  args: {
    pullRequests: [
      ...pullRequests,
      { number: 2041, state: 'Merged', title: 'Tidy the retry logs' },
      { number: 2038, state: 'Closed', title: 'Split the send queue' },
    ],
  },
}
