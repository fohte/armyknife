import '#components/session-view-panel-stack.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionInfo } from '#components/session-info'
import { SessionInfoColumn } from '#components/session-info-column'

const meta = {
  component: SessionInfoColumn,
  args: {
    groups: [
      {
        name: 'Pull requests',
        dots: [
          { key: 'pr-42', className: 'session-pr-ci-dot is-running' },
          { key: 'pr-43', className: 'session-pr-ci-dot is-passed' },
        ],
      },
      {
        name: 'Running',
        dots: [{ key: 'run', className: 'session-info-mark' }],
      },
      {
        name: 'Tasks',
        dots: [{ key: 'task', className: 'session-info-mark' }],
      },
      {
        name: 'Tree',
        dots: [
          {
            key: 'working',
            className: 'session-row-status category-in_progress',
          },
          {
            key: 'needs-action',
            className: 'session-row-status category-needs_action',
          },
          { key: 'done', className: 'session-row-status category-done' },
        ],
      },
    ],
    open: false,
    layout: {
      pinned: false,
      wide: true,
      width: 340,
      onPinnedChange: () => undefined,
      onWidthChange: () => undefined,
    },
    onToggle: () => undefined,
    children: (
      <SessionInfo
        isMobile={false}
        sessionId="fixture-session"
        pullRequests={[]}
        repo="example-org/example-repo"
        onPullRequestListTarget={() => undefined}
        backgroundTasks={[]}
        tasks={[
          {
            id: 'example-task',
            number: 18,
            title: 'Improve request reliability',
            priority: 1,
          },
        ]}
        primaryTaskId="example-task"
        tree={null}
      />
    ),
  },
  decorators: [
    (Story) => (
      <div
        className="session-view-panel-stack-row"
        style={{ width: '100%', maxWidth: 900, height: 480 }}
      >
        <div className="session-view-panel-stack-body" />
        <div className="session-view-panel-stack-aside">
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfoColumn>

export default meta
type Story = StoryObj<typeof meta>

const pinnedLayout = { ...meta.args.layout, pinned: true }

export const Dots: Story = {
  name: 'The column shows one dot per session info row',
}

export const Open: Story = {
  name: 'The full column lies over the dots and the conversation',
  args: { open: true },
}

export const OpenLineHovered: Story = {
  name: 'The line of the overlaid column offers to keep it open',
  args: { open: true, edgeHover: true },
}

export const Pinned: Story = {
  name: 'The pinned column sits beside the conversation without the dots',
  args: { layout: pinnedLayout },
}

export const PinnedLineHovered: Story = {
  name: 'The line of the pinned column offers to hide it',
  args: { layout: pinnedLayout, edgeHover: true },
}
