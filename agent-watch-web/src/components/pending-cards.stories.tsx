import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingCards } from '#components/pending-cards'
import {
  TitleReferences,
  titleWithReferences,
} from '#components/title-reference-fixtures.test'
import type { PendingCard, Session, SessionActions } from '#types'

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

const descendantTodo: PendingCard = {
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

const laterTodo = {
  sessionId: parentSession.id,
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
} satisfies PendingCard

const childProposal: PendingCard = {
  sessionId: childSession.id,
  sessionTitle: childSession.title,
  item: {
    type: 'proposal',
    seq: 4,
    title: 'Choose the sample validation window',
    summary: 'Select a window for validating the change.',
    options: [
      {
        label: 'Short window',
        description: 'Collect feedback quickly.',
        pros: [],
        cons: [],
        recommended: false,
      },
      {
        label: 'Long window',
        description: 'Observe the change for longer.',
        pros: [],
        cons: [],
        recommended: true,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:03:00Z',
    comment: null,
  },
}

const phoneLongCommandProposal: PendingCard = {
  sessionId: parentSession.id,
  sessionTitle: parentSession.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 6,
    title: 'Inspect the sample report',
    summary: 'Choose how to validate the sample report.',
    options: [
      {
        label: 'Run the full inspection',
        description:
          'Use this command to inspect the sample report:\n\n```sh\ndemo-inspector inspect --profile example-profile --resource demo-resource --output /tmp/example-inspection-report.json --include-metadata --timeout 45s\n```',
        pros: [],
        cons: [],
        recommended: false,
      },
      {
        label: 'Skip the inspection',
        description: 'Continue without running the sample command.',
        pros: [],
        cons: [],
        recommended: false,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:05:00Z',
    comment: null,
  },
}

const longTitleCards: PendingCard[] = [
  {
    ...childProposal,
    sessionId: parentSession.id,
    sessionTitle: parentSession.title,
    own: true,
    item: {
      ...childProposal.item,
      seq: 7,
      title:
        'Decide whether a sample notification that still fails after every retry should be discarded, or reported to an operator who can send it again by hand',
      createdAt: '2026-01-01T00:00:00Z',
    },
  },
  {
    ...descendantTodo,
    item: {
      ...descendantTodo.item,
      seq: 8,
      title:
        'Pause the sample destination in staging, confirm that delivery stops after three retries, and check that exactly one failure reason is left in the sample delivery log',
    },
  },
  {
    ...laterTodo,
    item: {
      ...laterTodo.item,
      seq: 9,
      title:
        'Open https://example.com/sample/reports/a-very-long-path-segment-without-any-spaces-to-wrap-at and compare the totals',
    },
  },
]

const cards: PendingCard[] = [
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
  laterTodo,
]

const laterOnlyCards: PendingCard[] = [laterTodo]
const laterOnlyCardsMany: PendingCard[] = [
  laterTodo,
  {
    ...laterTodo,
    item: {
      ...laterTodo.item,
      seq: 5,
      title: 'Check the sample release note later',
      createdAt: '2026-01-01T00:04:00Z',
    },
  },
]
const waitingAndLaterCards = cards.filter(
  (card) => card.item.type === 'proposal' || card.item.folded === true,
)
const ownProposalCards = cards.filter(
  (card) => card.own === true && card.item.type === 'proposal',
)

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
    onOpenChange: () => undefined,
    onAction: () => Promise.resolve(true),
    onSelectSession: () => undefined,
    onCardEditingChange: () => undefined,
  },
  decorators: [
    (Story, { args, parameters }) => {
      const desktopHeight = parameters['isTall'] === true ? '760px' : '440px'
      const frame = args.isMobile
        ? { width: '390px', height: '844px' }
        : parameters['isNarrow'] === true
          ? { width: '440px', height: '760px' }
          : { width: '760px', height: desktopHeight }
      return (
        <div
          className={args.isMobile ? 'story-mobile-layout' : undefined}
          data-layout={args.isMobile ? 'mobile' : 'desktop'}
          style={{
            ...frame,
            position: 'relative',
            display: 'flex',
            flexDirection: 'column',
            justifyContent: 'flex-end',
            background: 'var(--aw-bg-app)',
          }}
        >
          <Story />
        </div>
      )
    },
  ],
} satisfies Meta<typeof PendingCards>

export default meta
type Story = StoryObj<typeof meta>

export const ManyWaiting: Story = {
  name: 'Rows from several sessions are listed under the counts',
}

export const ManyWaitingOpen: Story = {
  name: 'The open list shows one expanded proposal',
  parameters: { isTall: true },
  args: { defaultOpen: true },
}

export const OnlyLater: Story = {
  name: 'Only later to-dos leave the line gray',
  args: { sessions: [], cards: laterOnlyCards },
}

export const OnlyLaterOpen: Story = {
  name: 'The open desktop list keeps a later to-do ready to answer',
  args: { sessions: [], cards: laterOnlyCards, defaultOpen: true },
}

export const OnlyLaterMany: Story = {
  name: 'Two later to-dos use a count in the gray line',
  args: { sessions: [], cards: laterOnlyCardsMany },
}

export const WaitingAndLater: Story = {
  name: 'One waiting card stays ahead of one later to-do',
  args: { sessions: [], cards: waitingAndLaterCards },
}

export const ChildTodoOpen: Story = {
  name: 'The open child to-do links back to its session',
  args: { sessions: [], cards: [descendantTodo], defaultOpen: true },
}

export const PhoneLine: Story = {
  name: 'The phone lists rows under a line with a larger tap target',
  args: { isMobile: true },
}

export const PhoneList: Story = {
  name: 'The phone list shows one expanded proposal',
  args: { isMobile: true, defaultOpen: true },
}

export const PhoneOnlyLaterOpen: Story = {
  name: 'The open phone list keeps a later to-do ready to answer',
  args: {
    sessions: [],
    cards: laterOnlyCards,
    isMobile: true,
    defaultOpen: true,
  },
}

export const PhoneProposalOpen: Story = {
  name: 'The phone list shows the open proposal without a keyboard hint',
  args: {
    sessions: [],
    cards: ownProposalCards,
    isMobile: true,
    defaultOpen: true,
  },
}

export const PhoneProposalLongCommandOpen: Story = {
  name: 'The phone list contains a long command inside a proposal option',
  parameters: {
    overflowCheck: { ignoreSelectors: ['.syntax-code-block'] },
  },
  args: {
    sessions: [],
    cards: [phoneLongCommandProposal],
    isMobile: true,
    defaultOpen: true,
  },
}

export const PhoneChildTodoOpen: Story = {
  name: 'The phone list shows the open child to-do',
  args: {
    sessions: [],
    cards: [descendantTodo],
    isMobile: true,
    defaultOpen: true,
  },
}

export const ChildProposalOpen: Story = {
  name: 'The open child proposal links to its session',
  args: { sessions: [], cards: [childProposal], defaultOpen: true },
}

export const NarrowLongTitles: Story = {
  name: 'A narrow desktop list wraps long titles and clamps closed rows',
  parameters: { isNarrow: true },
  args: { sessions: [], cards: longTitleCards, defaultOpen: true },
}

export const PhoneLongTitles: Story = {
  name: 'The phone list wraps long titles and clamps closed rows',
  args: {
    sessions: [],
    cards: longTitleCards,
    isMobile: true,
    defaultOpen: true,
  },
}

export const PhoneChildProposalOpen: Story = {
  name: 'The phone list shows the open child proposal',
  args: {
    sessions: [],
    cards: [childProposal],
    isMobile: true,
    defaultOpen: true,
  },
}

export const ChildRow: Story = {
  name: 'A single child item is listed under its session heading',
  args: { sessions: [], cards: [descendantTodo] },
}

export const PhoneChildRow: Story = {
  name: 'The phone lists a single child item under its session heading',
  args: { sessions: [], cards: [descendantTodo], isMobile: true },
}

export const Folded: Story = {
  name: 'Folded rows leave only the counts on the line',
  args: { defaultFolded: true },
}

export const PhoneFolded: Story = {
  name: 'The phone folds the rows away under the counts',
  args: { defaultFolded: true, isMobile: true },
}

export const ChildLine: Story = {
  name: 'The folded line names the child that sent the only waiting item',
  args: { sessions: [], cards: [descendantTodo], defaultFolded: true },
}

export const PhoneChildLine: Story = {
  name: 'The folded phone line names the child that sent the only waiting item',
  args: {
    sessions: [],
    cards: [descendantTodo],
    isMobile: true,
    defaultFolded: true,
  },
}

export const PhoneOnlyLater: Story = {
  name: 'Only later to-dos leave a single gray line on the phone',
  args: { sessions: [], cards: laterOnlyCards, isMobile: true },
}

const manyTodos: PendingCard[] = Array.from({ length: 12 }, (_, index) => ({
  ...descendantTodo,
  item: {
    ...descendantTodo.item,
    seq: index + 10,
    title: `Check sample result ${String(index + 1)}`,
  },
}))

export const ManyRows: Story = {
  name: 'Rows past four tenths of the screen scroll inside the list',
  parameters: { isTall: true },
  args: { sessions: [], cards: manyTodos },
}

export const PhoneManyRows: Story = {
  name: 'The phone rows past four tenths of the screen scroll inside the list',
  args: { sessions: [], cards: manyTodos, isMobile: true },
}

const longChildTitleCards: PendingCard[] = [
  {
    ...descendantTodo,
    sessionTitle:
      'Move the sample delivery log to a separate store, keep only daily totals there, and delete every old entry in one batch each night after the totals have been checked',
  },
]

export const LongChildTitle: Story = {
  name: 'A long child title is clamped to two lines in its heading',
  parameters: { isNarrow: true },
  args: { sessions: [], cards: longChildTitleCards, defaultOpen: true },
}

export const PhoneLongChildTitle: Story = {
  name: 'The phone list clamps a long child title to two lines',
  args: {
    sessions: [],
    cards: longChildTitleCards,
    isMobile: true,
    defaultOpen: true,
  },
}

export const OnlyLaterRows: Story = {
  name: 'Shown later to-dos are listed as gray rows',
  args: { sessions: [], cards: laterOnlyCardsMany, defaultFolded: false },
}

export const PhoneOnlyLaterRows: Story = {
  name: 'The phone lists shown later to-dos as gray rows',
  args: {
    sessions: [],
    cards: laterOnlyCardsMany,
    isMobile: true,
    defaultFolded: false,
  },
}

export const ReviewOpen: Story = {
  name: 'The open review offers to open it in crit',
  args: { cards: [], defaultOpen: true },
}

export const PhoneReviewOpen: Story = {
  name: 'The phone offers to open the open review in crit',
  args: { cards: [], isMobile: true, defaultOpen: true },
}

export const ManyRowsOpen: Story = {
  name: 'An opened row grows a long list up to the top of the conversation',
  parameters: { isTall: true },
  args: { sessions: [], cards: manyTodos, defaultOpen: true },
}

export const PhoneManyRowsOpen: Story = {
  name: 'An opened row grows a long phone list up to the top of the conversation',
  args: { sessions: [], cards: manyTodos, isMobile: true, defaultOpen: true },
}

export const PhoneCommentTyping: Story = {
  name: 'The phone keeps only the opened row while its comment is typed',
  args: { isMobile: true, defaultOpen: true, defaultTypingIn: 'list' },
}

export const PhoneReplyTyping: Story = {
  name: 'The phone leaves only the line while the reply is typed',
  args: { isMobile: true, defaultTypingIn: 'reply' },
}

const titleReferenceArgs = {
  sessions: [],
  cards: [
    {
      ...descendantTodo,
      item: { ...descendantTodo.item, title: titleWithReferences },
    },
  ],
}

const withTitleReferences: Story['decorators'] = [
  (Story) => (
    <TitleReferences>
      <Story />
    </TitleReferences>
  ),
]

export const RowTitleReferences: Story = {
  name: 'A closed row shows the references of its title without links',
  decorators: withTitleReferences,
  args: titleReferenceArgs,
}

export const OpenRowTitleReferences: Story = {
  name: 'An open row links the references of its title',
  decorators: withTitleReferences,
  args: { ...titleReferenceArgs, defaultOpen: true },
}

export const PhoneOpenRowTitleReferences: Story = {
  name: 'An open phone row links the references of its title',
  decorators: withTitleReferences,
  args: { ...titleReferenceArgs, defaultOpen: true, isMobile: true },
}

export const LineTitleReferences: Story = {
  name: 'The folded line cuts a title with references to one line',
  decorators: withTitleReferences,
  args: { ...titleReferenceArgs, defaultFolded: true },
}

export const PhoneLineTitleReferences: Story = {
  name: 'The folded phone line cuts a title with references to one line',
  decorators: withTitleReferences,
  args: { ...titleReferenceArgs, defaultFolded: true, isMobile: true },
}
