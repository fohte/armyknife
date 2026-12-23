import '#components/pending-cards.css'
import '#components/pending-cards-phone.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingCardItem } from '#components/pending-card-item'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { itemKey, type PendingItem } from '#components/pending-cards-model'
import type { PendingCard } from '#types'

const session = sessionWaitingForCritReview('sample-parent', {
  ancestorSessionIds: [],
})
const child = sessionWaitingForCritReview('sample-child', {
  title: 'Check the sample response',
  ancestorSessionIds: ['sample-parent'],
})

function itemOf(card: PendingCard): PendingItem {
  return { kind: 'card', key: itemKey(card), card, waitingSince: 0 }
}

const reviewItem: PendingItem = {
  kind: 'review',
  key: `review:${child.id}`,
  review: {
    id: child.id,
    title: child.title,
    waitingSince: 0,
    url: `http://127.0.0.1:4100/${child.id}`,
    exposedUrl: null,
    session: child,
  },
  waitingSince: 0,
}

const meta = {
  component: PendingCardItem,
  args: {
    item: itemOf(sampleTodo(session, 1)),
    count: 3,
    session,
    isMobile: false,
    actions: null,
    actionsReady: true,
    onBack: () => undefined,
    onOpenCrit: () => undefined,
    onAction: () => Promise.resolve(true),
    onSelectSession: () => undefined,
  },
  argTypes: { item: { control: false } },
  decorators: [
    (Story, { args }) => (
      <div
        className="pending-cards"
        data-mobile={args.isMobile ? 'true' : undefined}
        style={{ width: args.isMobile ? '390px' : '760px' }}
      >
        <div className="pending-cards-panel">
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof PendingCardItem>

export default meta
type Story = StoryObj<typeof meta>

export const FromTheList: Story = {
  name: 'An item opened from the list has a button back to it',
}

export const Only: Story = {
  name: 'The only item opens without a button back to a list',
  args: { count: 1 },
}

export const FromChild: Story = {
  name: 'A child item links to the conversation that sent it',
  args: { item: itemOf({ ...sampleTodo(child, 2), own: false }) },
}

export const Later: Story = {
  name: 'A put off item says so under its title',
  args: { item: itemOf(sampleTodo(session, 3, { folded: true })) },
}

export const Review: Story = {
  name: 'A crit review offers to open it in crit',
  args: { item: reviewItem },
}

export const Phone: Story = {
  name: 'The phone indents the item less and enlarges the button back',
  args: { isMobile: true },
}
