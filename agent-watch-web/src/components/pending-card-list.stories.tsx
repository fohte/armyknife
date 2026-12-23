import '#components/pending-cards.css'
import '#components/pending-cards-phone.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { PendingCardList } from '#components/pending-card-list'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { pendingItems } from '#components/pending-cards-model'

const own = sessionWaitingForCritReview('sample-parent')
const child = sessionWaitingForCritReview('sample-child', {
  title: 'Check the sample response',
})

const items = pendingItems(
  [
    sampleTodo(own, 1),
    { ...sampleTodo(child, 2), own: false },
    sampleTodo(own, 3, { folded: true }),
  ],
  [],
)

const meta = {
  component: PendingCardList,
  args: { items, onSelect: () => undefined },
  argTypes: { items: { control: false } },
  decorators: [
    (Story, { parameters }) => (
      <div
        className="pending-cards"
        data-mobile={parameters['isPhone'] === true ? 'true' : undefined}
        style={{ width: parameters['isPhone'] === true ? '390px' : '760px' }}
      >
        <div className="pending-cards-panel">
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof PendingCardList>

export default meta
type Story = StoryObj<typeof meta>

export const Titles: Story = {
  name: 'Titles are listed with the sender and the later note under them',
}

export const PhoneTitles: Story = {
  name: 'The phone rows put the kind above the title',
  parameters: { isPhone: true },
}
