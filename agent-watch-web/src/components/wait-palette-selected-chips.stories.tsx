import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteSelectedChips } from '#components/wait-palette-candidates'
import type { WaitCandidate } from '#components/wait-palette-types'

const candidates: WaitCandidate[] = [
  {
    id: 'task-imaginary-system',
    kind: 'task',
    number: 73,
    title: 'Map an imaginary system',
  },
  {
    id: 'pull-request-paper-boat',
    kind: 'pull-request',
    number: 82,
    title: 'Ship an imaginary release',
  },
]

const sessionCandidate: WaitCandidate = {
  id: 'session-imaginary-review',
  kind: 'session',
  title: 'Review the imaginary system',
  waitsForTask: 'waits for tq #73',
}

const meta = {
  component: WaitPaletteSelectedChips,
  args: {
    candidates,
    onRemove: () => {},
  },
} satisfies Meta<typeof WaitPaletteSelectedChips>

export default meta
type Story = StoryObj<typeof meta>

export const SelectedTaskAndPullRequestCanBeRemoved: Story = {
  name: 'Selected task and pull request appear as removable chips',
}

export const SelectedSessionCanBeRemoved: Story = {
  name: 'A selected session appears as a removable chip',
  args: { candidates: [sessionCandidate] },
}
