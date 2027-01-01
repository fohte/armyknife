import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteTaskList } from '#components/wait-palette-task-list'

const noop = () => undefined

const meta = {
  component: WaitPaletteTaskList,
  args: {
    now: new Date('2026-01-10T12:00:00Z'),
    activeTaskId: null,
    isMobile: false,
    onLink: noop,
    onCreate: noop,
    onRetry: noop,
  },
} satisfies Meta<typeof WaitPaletteTaskList>

export default meta

type Story = StoryObj<typeof meta>

export const Tasks: Story = {
  name: 'lists open tasks and leaves out what a task does not have',
  args: {
    activeTaskId: 'task-imaginary-plan',
    list: {
      query: '',
      status: 'ready',
      tasks: [
        {
          id: 'task-imaginary-plan',
          number: 71,
          title: 'Outline a fictional feature',
          priority: 2,
          project: 'paper-boat',
          updatedAt: '2026-01-10T10:00:00Z',
        },
        {
          id: 'task-imaginary-garden',
          number: 58,
          title: 'Water the fictional plants',
          updatedAt: null,
        },
      ],
    },
  },
}

export const Loading: Story = {
  name: 'shows placeholder rows while the tasks load',
  args: { list: { query: '', status: 'loading' } },
}

export const Empty: Story = {
  name: 'offers to create a task when none is open',
  args: { list: { query: '', status: 'ready', tasks: [] } },
}

export const NoMatch: Story = {
  name: 'says that no task matches the search',
  args: { list: { query: 'paper', status: 'ready', tasks: [] } },
}

export const Failed: Story = {
  name: 'offers to retry when the tasks could not be loaded',
  args: { list: { query: '', status: 'failed' } },
}

export const Matches: Story = {
  name: 'highlights what matched the search in the number, title and project',
  args: {
    list: {
      query: 'pantry 64',
      status: 'ready',
      tasks: [
        {
          id: 'task-imaginary-pantry',
          number: 64,
          title: 'Label the fictional pantry',
          project: 'pantry',
          updatedAt: null,
        },
      ],
    },
  },
}
