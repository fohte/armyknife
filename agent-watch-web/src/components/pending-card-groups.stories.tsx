import '#components/pending-cards.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingCardGroups } from '#components/pending-card-groups'
import { pendingGroups, pendingItems } from '#components/pending-cards-model'
import type { PendingCard, Session } from '#types'

const session = {
  id: 'sample-parent',
  category: 'needs_action',
  kind: null,
  isPaused: false,
  title: 'Review sample work',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/sample',
  project: 'sample work',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
} satisfies Session

const ownTodo = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'todo',
    seq: 1,
    title: 'Check the sample settings',
    detail: 'Open the sample settings and review the list.',
    folded: false,
    addedFolded: false,
    completed: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:00Z',
    comment: null,
  },
} satisfies PendingCard

const childTodo: PendingCard = {
  sessionId: 'sample-child',
  sessionTitle: 'Verify the sample notification',
  item: {
    ...ownTodo.item,
    seq: 2,
    title: 'Check the sample notification sound',
  },
}

const meta = {
  component: PendingCardGroups,
  args: {
    groups: pendingGroups(pendingItems([ownTodo, childTodo], [])),
    expandedKey: null,
    requestedKey: null,
    requestedRowRef: () => undefined,
    onSelectRow: () => undefined,
    onOpenCrit: () => undefined,
    onEditingChange: () => undefined,
    session,
    isMobile: false,
    actions: null,
    actionsReady: true,
    onAction: () => Promise.resolve(true),
    onSelectSession: () => undefined,
  },
} satisfies Meta<typeof PendingCardGroups>

export default meta
type Story = StoryObj<typeof meta>

export const OwnAndChild: Story = {
  name: 'Each sending session gets its own group of rows',
}
