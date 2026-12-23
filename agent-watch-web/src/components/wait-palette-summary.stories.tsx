import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteSummary } from '#components/wait-palette-summary'
import type { WaitCandidate } from '#components/wait-palette-types'

const pullRequest: WaitCandidate = {
  id: 'pr-paper-boat-release',
  kind: 'pull-request',
  number: 82,
  title: 'Ship an imaginary release',
}

const task: WaitCandidate = {
  id: 'task-imaginary-system',
  kind: 'task',
  number: 73,
  title: 'Map an imaginary system',
}

const meta = {
  component: WaitPaletteSummary,
  args: {
    candidates: [pullRequest, task],
    task: { ...task, id: 'task-imaginary-launch', number: 52 },
    linkedSessionCount: 2,
    onConditionChange: () => {},
    onEscape: () => {},
  },
} satisfies Meta<typeof WaitPaletteSummary>

export default meta
type Story = StoryObj<typeof meta>

export const WaitsForMergeAndTask: Story = {
  name: 'The summary waits for a merged pull request and a closed task',
}

export const WaitsForApprovalAndTask: Story = {
  name: 'The summary waits for an approved pull request and a closed task',
  args: {
    candidates: [{ ...pullRequest, condition: 'approved' }, task],
  },
}
