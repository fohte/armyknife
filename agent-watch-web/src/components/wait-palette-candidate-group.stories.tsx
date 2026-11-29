import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteCandidateGroup } from '#components/wait-palette-candidates'
import type { WaitCandidate } from '#components/wait-palette-types'

const candidates: WaitCandidate[] = [
  {
    id: 'task-imaginary-system',
    kind: 'task',
    number: 73,
    title: 'Map an imaginary system',
    priority: 1,
    parentTaskNumber: 61,
  },
  {
    id: 'pull-request-paper-boat',
    kind: 'pull-request',
    number: 82,
    title: 'Ship an imaginary release',
    repository: 'paper-boat',
    ciState: 'InProgress',
  },
  {
    id: 'session-imaginary-review',
    kind: 'session',
    title: 'Review the imaginary system',
    waitsForTask: 'waits for tq #73',
    sessionDetails: {
      title: 'Review the imaginary system',
      category: 'in_progress',
      kind: null,
      elapsedSeconds: 3600,
      preview: null,
      task: {
        id: 'task-imaginary-system',
        number: 73,
        title: 'Map an imaginary system',
        priority: 1,
      },
      repo: 'paper-boat',
      branch: null,
      engine: 'claude',
      workType: 'development',
    },
  },
]

const meta = {
  component: WaitPaletteCandidateGroup,
  args: {
    title: 'RELATED TO THIS SESSION',
    candidates,
    selectedIds: [],
    activeCandidateId: 'task-imaginary-system',
  },
} satisfies Meta<typeof WaitPaletteCandidateGroup>

export default meta
type Story = StoryObj<typeof meta>

export const RelatedWorkShowsTaskPullRequestAndSessionRows: Story = {
  name: 'Related work shows task details and Inbox style session rows',
}

export const ASelectedCandidateShowsOnlyItsCheckmark: Story = {
  name: 'A selected candidate shows only its checkmark',
  args: {
    selectedIds: ['pull-request-paper-boat'],
    activeCandidateId: 'pull-request-paper-boat',
  },
}

export const RecentSessionWithoutDetailsAlignsItsRepository: Story = {
  name: 'A recent session without details aligns its repository with related sessions',
  args: {
    title: 'RECENT',
    candidates: [
      {
        id: 'recent-session-copper-kite',
        kind: 'session',
        title: 'Review a quiet harbor',
        detail: 'copper-kite',
      },
    ],
    selectedIds: [],
    activeCandidateId: 'recent-session-copper-kite',
  },
}
