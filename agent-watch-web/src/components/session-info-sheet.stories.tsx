import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionInfo } from '#components/session-info'
import { SessionInfoSheet } from '#components/session-info-sheet'

const meta = {
  component: SessionInfoSheet,
  parameters: { layout: 'fullscreen' },
  args: {
    title: 'Review the delivery retry flow',
    onClose: () => undefined,
    children: (
      <SessionInfo
        isMobile
        sessionId="fixture-session"
        pullRequests={[]}
        repo="example/service"
        onPullRequestListTarget={() => undefined}
        backgroundTasks={[
          {
            id: 'fixture-shell-task',
            description: 'cargo test -p fictional-crate',
            elapsedSeconds: 31,
            kind: 'background_task',
          },
        ]}
        tasks={[
          {
            id: 'example-open-task',
            number: 2048,
            title: 'Improve request reliability',
            priority: 1,
          },
        ]}
        primaryTaskId="example-open-task"
        tree={null}
        onClose={() => undefined}
      />
    ),
  },
  decorators: [
    (Story) => (
      <div style={{ width: 390, height: 844 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionInfoSheet>

export default meta
type Story = StoryObj<typeof meta>

export const SheetWithSessionInfo: Story = {
  name: 'The iPhone sheet shows the session info under the session title',
}

export const SheetWithLongTitle: Story = {
  name: 'The iPhone sheet keeps its close button beside a long session title',
  args: {
    title:
      'Review the delivery retry flow and document every queue limit it depends on',
  },
}
