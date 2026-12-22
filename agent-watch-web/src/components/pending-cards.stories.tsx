import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingCards } from '#components/pending-cards'
import type { PendingDescendantCard, Session, SessionActions } from '#types'

const parentSession = {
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

const childSession = {
  ...parentSession,
  id: 'sample-child',
  title: 'Check the sample response',
  parent: { id: 'sample-parent', title: 'Review sample work' },
  ancestorSessionIds: ['sample-parent'],
  isWaitingForCritReview: true,
  webUis: [{ name: 'crit', url: 'http://127.0.0.1:4400/sample' }],
} satisfies Session

const descendantTodo: PendingDescendantCard = {
  sessionId: 'sample-child-two',
  sessionTitle: 'Verify the sample notification',
  item: {
    type: 'todo',
    seq: 2,
    title: 'Check the sample notification sound',
    detail: 'Trigger the sample notification and listen for the sound.',
    folded: false,
    addedFolded: false,
    completed: false,
    resolution: null,
    createdAt: '2026-01-01T00:01:00Z',
    comment: null,
  },
}

const cards: PendingDescendantCard[] = [
  {
    sessionId: parentSession.id,
    sessionTitle: parentSession.title,
    own: true,
    item: {
      type: 'proposal',
      seq: 1,
      title: 'Choose the sample retry limit',
      summary: 'Pick a safe retry limit for the sample flow.',
      options: [
        {
          label: 'Stop after three attempts',
          description: 'Keep retries short.',
          pros: ['Limits duplicate work'],
          cons: [],
          recommended: true,
        },
        {
          label: 'Allow five attempts',
          description: 'Handles slower services.',
          pros: [],
          cons: ['Takes longer'],
          recommended: false,
        },
      ],
      answer: null,
      resolved: false,
      resolution: null,
      createdAt: '2026-01-01T00:00:00Z',
      comment: null,
    },
  },
  descendantTodo,
  {
    sessionId: 'sample-parent',
    sessionTitle: parentSession.title,
    own: true,
    item: {
      type: 'todo',
      seq: 3,
      title: 'Review the sample report later',
      detail: 'Read the sample report after the next update.',
      folded: true,
      addedFolded: true,
      completed: false,
      resolution: null,
      createdAt: '2026-01-01T00:02:00Z',
      comment: null,
    },
  },
]

const laterOnlyCards: PendingDescendantCard[] = cards.slice(2, 3)

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const meta = {
  component: PendingCards,
  args: {
    session: parentSession,
    sessions: [childSession],
    cards,
    isMobile: false,
    actions,
    actionsReady: true,
    onAction: () => Promise.resolve(true),
    onSelectSession: () => undefined,
    onCardEditingChange: () => undefined,
  },
  decorators: [
    (Story, { args }) => (
      <div
        className={args.isMobile ? 'story-mobile-layout' : undefined}
        data-layout={args.isMobile ? 'mobile' : 'desktop'}
        style={{
          width: args.isMobile ? '390px' : '760px',
          height: args.isMobile ? '844px' : '440px',
          position: 'relative',
          display: 'flex',
          flexDirection: 'column',
          justifyContent: 'flex-end',
          background: 'var(--aw-bg-app)',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof PendingCards>

export default meta
type Story = StoryObj<typeof meta>

export const ManyWaiting: Story = {
  name: 'The line counts proposals, to-dos, and reviews together',
}

export const ManyWaitingOpen: Story = {
  name: 'The open list shows one expanded proposal',
  args: { defaultOpen: true },
}

export const OnlyLater: Story = {
  name: 'Only later to-dos leave the line gray',
  args: { cards: laterOnlyCards },
}

export const ChildTodoOpen: Story = {
  name: 'The open child to-do links back to its session',
  args: { sessions: [], cards: [descendantTodo], defaultOpen: true },
}

export const PhoneLine: Story = {
  name: 'The phone line keeps its larger tap target',
  args: { isMobile: true },
}

export const PhoneList: Story = {
  name: 'The phone list opens in a bottom sheet',
  args: { isMobile: true, defaultOpen: true },
}

export const PhoneChildTodoOpen: Story = {
  name: 'The phone sheet shows the open child to-do',
  args: {
    sessions: [],
    cards: [descendantTodo],
    isMobile: true,
    defaultOpen: true,
  },
}
