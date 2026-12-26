import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { ProposalRecord } from '#components/todo-record'
import {
  createReferencedItemStores,
  type ReferencedCard,
  ReferencedItemsContext,
} from '#referenced-items'

const imagePath = '/api/images/sample~image~settings.png'
const image = `![settings.png](${imagePath})`
const imageSources = {
  [imagePath]: `data:image/svg+xml,${encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="900" height="500"><rect width="900" height="500" fill="#3f3f46"/></svg>',
  )}`,
}

// Stands in for what the store knows about the proposal.
const withProposalCard: Decorator = (Story) => {
  const stores = createReferencedItemStores()
  const card: { status: 'found'; value: ReferencedCard } = {
    status: 'found',
    value: {
      reference: 'proposal-4',
      title: 'Pick a format',
      state: 'answered',
    },
  }
  return (
    <ReferencedItemsContext.Provider
      value={{ ...stores, cards: { ...stores.cards, get: () => card } }}
    >
      <div style={{ display: 'flex', flexDirection: 'column' }}>
        <Story />
      </div>
    </ReferencedItemsContext.Provider>
  )
}

const answer = {
  seq: 4,
  title: 'Pick a format',
  choice: 'Keep it in a CSV file',
  comment: null,
}

const longComment = Array.from(
  { length: 14 },
  (_, index) => `Step ${String(index + 1)} of the check.`,
).join('\n')

const meta = {
  component: ProposalRecord,
  decorators: [withProposalCard],
  args: {
    answer,
    sessionId: 'sample-session',
    imageSources,
    timestamp: '2030-05-02T10:00:00.000Z',
    now: new Date('2030-05-02T10:05:00.000Z'),
  },
} satisfies Meta<typeof ProposalRecord>

export default meta
type Story = StoryObj<typeof meta>

export const Chosen: Story = {
  name: 'A chosen option without a comment is the strip alone',
}

export const WithComment: Story = {
  name: 'A comment shows under the chosen option',
  args: {
    answer: { ...answer, comment: 'Please include a header row as well.' },
  },
}

export const LongComment: Story = {
  name: 'A comment over 12 lines shows 10 and offers the rest',
  args: { answer: { ...answer, seq: 5, comment: longComment } },
}

export const WithImage: Story = {
  name: 'A comment with an image shows the image below its text',
  args: { answer: { ...answer, comment: `Like this one.\n\n${image}` } },
}

export const FileAlone: Story = {
  name: 'A file without a comment shows its name right below the strip',
  args: { answer: { ...answer, files: ['sample.csv'] } },
}

export const NoneFit: Story = {
  name: 'No option that fits says None fit in red without an option line',
  args: {
    answer: {
      ...answer,
      choice: null,
      comment: 'All of them take too much room.',
    },
  },
}

export const LongTitleAndChoice: Story = {
  name: 'A long title and a long option both wrap in the strip',
  args: {
    answer: {
      ...answer,
      title:
        'Where to show that a fictional job has reached the retry limit that was set for it in the settings',
      choice:
        'Show it as a red mark on the row of the list, together with the number of tries and the time of the last one',
    },
  },
}

export const Phone: Story = {
  name: 'A record on a phone is wider with larger text',
  args: {
    isMobile: true,
    answer: { ...answer, comment: 'Please include a header row as well.' },
  },
}
