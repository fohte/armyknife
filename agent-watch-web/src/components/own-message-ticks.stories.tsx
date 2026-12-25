import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import type { OwnMessageEntry } from '#components/own-message-list'
import { OwnMessageTicks } from '#components/own-message-ticks'

const texts = [
  'Keep the wording of the notification.',
  'Make the retry limit configurable.',
  'Shorten the wait in the tests.',
  'Continue from where we stopped.',
  'Do not send it again on a client error.',
]

const entries: OwnMessageEntry[] = [
  1, 3, 6, 11, 12, 19, 25, 31, 34, 42, 46, 48, 53, 58, 66, 73, 81, 88, 93,
].map((index, i) => ({
  id: `sample-${String(index)}`,
  index,
  timestamp: new Date(2020, 0, 2, 9, i).toISOString(),
  text: texts[i % texts.length] ?? '',
}))

const meta = {
  component: OwnMessageTicks,
  args: {
    count: 100,
    prefix: entries.slice(0, 10),
    latest: entries.slice(10),
    view: { from: 88, to: 95 },
    pointed: null,
    onPoint: () => undefined,
    onSelect: () => undefined,
    onWheel: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        className="conversation-pane"
        style={{ width: '100%', height: '560px' }}
      >
        <div className="conversation-timeline-area">
          <Story />
        </div>
      </div>
    ),
  ],
} satisfies Meta<typeof OwnMessageTicks>

export default meta
type Story = StoryObj<typeof meta>

export const Resting: Story = {
  name: 'Without the pointer, only the ticks and the part on the screen show',
}

export const PointedInTheMiddle: Story = {
  name: 'Pointing at the middle lists the nearest message with two on each side',
  args: { pointed: 0.48 },
}

export const PointedAtTheTop: Story = {
  name: 'Pointing at the top lists fewer rows',
  args: { pointed: 0 },
}

export const PointedAtTheBottom: Story = {
  name: 'Pointing at the bottom lists fewer rows and stops at the edge',
  // A message at the very end puts the bright row past the edge.
  args: {
    latest: [
      ...entries.slice(10),
      {
        index: 99,
        timestamp: new Date(2020, 0, 2, 10, 0).toISOString(),
        text: 'Run it once more.',
      },
    ],
    pointed: 1,
  },
}

export const WithoutDate: Story = {
  name: 'A message without a date shows its text only',
  args: {
    latest: [
      ...entries.slice(10),
      { index: 97, text: 'Queued from the terminal.' },
    ],
    pointed: 0.97,
  },
}

// The ticks and the tooltip are placed against the timeline area, so the width of
// a phone is given to one.
const phone: NonNullable<Story['decorators']> = (Story) => (
  <div className="conversation-timeline-area" style={{ width: '390px' }}>
    <Story />
  </div>
)

export const PhoneResting: Story = {
  name: 'On a phone, the ticks and the part on the screen show at the right edge',
  args: { isMobile: true, shown: true },
  decorators: phone,
}

export const PhoneDraggedInTheMiddle: Story = {
  name: 'On a phone, a finger at the middle lists the messages beside the ticks',
  args: { isMobile: true, shown: true, pointed: 0.48 },
  decorators: phone,
}

export const PhoneDraggedAtTheTop: Story = {
  name: 'On a phone, a finger at the top lists fewer rows',
  args: { isMobile: true, shown: true, pointed: 0 },
  decorators: phone,
}

export const PhoneDraggedAtTheBottom: Story = {
  name: 'On a phone, a finger at the bottom lists fewer rows and stops at the edge',
  args: { ...PointedAtTheBottom.args, isMobile: true, shown: true },
  decorators: phone,
}

export const NoOwnMessages: Story = {
  name: 'Without a message of yours, only the part on the screen shows',
  args: { prefix: [], latest: [] },
}
