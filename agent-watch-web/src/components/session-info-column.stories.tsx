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
        style={{
          position: 'relative',
          display: 'flex',
          justifyContent: 'flex-end',
          width: 600,
          height: 480,
        }}
      >
        <div style={{ display: 'flex', width: 44 }}>
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfoColumn>

export default meta
type Story = StoryObj<typeof meta>

export const Dots: Story = {
  name: 'The column shows one dot per session info row',
}

export const Open: Story = {
  name: 'The full column lies over the dots and the conversation',
  args: { open: true },
}
