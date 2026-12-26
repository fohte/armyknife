import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteNoTask } from '#components/wait-palette-no-task'

const noop = () => undefined

const meta = {
  component: WaitPaletteNoTask,
  args: {
    sessionTitle: 'Prepare an imaginary announcement',
    repo: 'sample-org/paper-boat',
    failure: null,
    unlinkedTaskNumber: null,
    onCreate: noop,
    onOpenList: noop,
  },
} satisfies Meta<typeof WaitPaletteNoTask>

export default meta

type Story = StoryObj<typeof meta>

export const Offer: Story = {
  name: 'offers to create or link a task named after the session',
}

export const WithoutRepository: Story = {
  name: 'names the new task without a repository',
  args: { repo: '' },
}

export const CreateFailed: Story = {
  name: 'says why the task could not be created',
  args: {
    failure: {
      from: 'create',
      title: 'Could not create the tq task',
      reason: 'tq is busy',
    },
  },
}

export const CreatedButNotLinked: Story = {
  name: 'links the created task instead of creating another',
  args: {
    unlinkedTaskNumber: 64,
    failure: {
      from: 'create',
      title: 'Created tq-64, but could not link it to this session',
      reason: 'tq is busy',
    },
  },
}
