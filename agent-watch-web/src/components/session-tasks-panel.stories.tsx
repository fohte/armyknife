import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionTasksPanel } from '#components/session-tasks-panel'

const meta = {
  component: SessionTasksPanel,
  args: {
    primaryTaskId: 'example-open-task',
    completedOpen: false,
    onOpenCompleted: () => undefined,
    onMakePrimary: () => Promise.resolve(true),
    tasks: [
      {
        id: 'example-open-task',
        number: 2048,
        title: 'Improve request reliability',
        priority: 1,
      },
      {
        id: 'example-secondary-open-task',
        number: 9002,
        title: 'Outline verification steps',
        priority: 2,
      },
      ...Array.from({ length: 5 }, (_, index) => ({
        id: `example-completed-task-${String(index + 1)}`,
        number: 2047 - index,
        title: `Document request behavior ${String(index + 1)}`,
        priority: null,
        isClosed: true,
      })),
    ],
  },
  decorators: [
    (Story) => (
      <div className="session-info" style={{ width: 300, height: 360 }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof SessionTasksPanel>

export default meta
type Story = StoryObj<typeof meta>

export const CompletedTasksAreCollapsed: Story = {
  name: 'The open tasks are followed by one row that counts the completed ones',
}

export const FourCompletedTasksAreShown: Story = {
  name: 'Four completed tasks are followed by a row that shows the rest',
  args: { completedOpen: true },
}

export const OnlyCompletedTasks: Story = {
  name: 'A session with only completed tasks shows their count row alone',
  args: {
    primaryTaskId: 'example-completed-task',
    tasks: [
      {
        id: 'example-completed-task',
        number: 2047,
        title: 'Document request behavior',
        priority: null,
        isClosed: true,
      },
    ],
  },
}
