import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { TodoRecord } from '#components/todo-record'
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

// Stands in for what the store knows about the to-do.
const withTodoCard: Decorator = (Story) => {
  const stores = createReferencedItemStores()
  const card: { status: 'found'; value: ReferencedCard } = {
    status: 'found',
    value: { reference: 'todo-3', title: 'Restart the server', state: 'done' },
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

// The store hands this out as a snapshot, which has to stay the same object.
const missingCard = { status: 'missing' as const }

const withoutTodoCard: Decorator = (Story) => {
  const stores = createReferencedItemStores()
  return (
    <ReferencedItemsContext.Provider
      value={{ ...stores, cards: { ...stores.cards, get: () => missingCard } }}
    >
      <Story />
    </ReferencedItemsContext.Provider>
  )
}

const todo = {
  seq: 3,
  title: 'Restart the server',
  resolution: 'rejected' as const,
  comment: 'This is no longer needed.\n\nCheck the log first.',
}

const longComment = Array.from(
  { length: 14 },
  (_, index) => `Step ${String(index + 1)} of the check.`,
).join('\n')

const meta = {
  component: TodoRecord,
  decorators: [withTodoCard],
  args: {
    todo,
    sessionId: 'sample-session',
    imageSources,
    timestamp: '2030-05-02T10:00:00.000Z',
    now: new Date('2030-05-02T10:05:00.000Z'),
  },
} satisfies Meta<typeof TodoRecord>

export default meta
type Story = StoryObj<typeof meta>

export const Rejected: Story = {
  name: 'A rejected to-do shows its comment under the strip',
}

export const RejectedWithoutComment: Story = {
  name: 'A rejected to-do without a comment is the strip alone',
  args: { todo: { ...todo, comment: null } },
}

export const Done: Story = {
  name: 'A finished to-do without a comment says Done in green',
  args: { todo: { ...todo, resolution: 'completed', comment: null } },
}

export const LongTitle: Story = {
  name: 'A long title wraps in the strip',
  args: {
    todo: {
      ...todo,
      resolution: 'completed',
      title:
        'Deploy the change that reads the retry limit from the config file to the development environment and check how it behaves',
      comment: 'It stopped after three tries.',
    },
  },
}

export const MissingRecord: Story = {
  name: 'A to-do without a record keeps its title as plain text',
  decorators: [withoutTodoCard],
}

export const LongComment: Story = {
  name: 'A comment over 12 lines shows 10 and offers the rest',
  args: { todo: { ...todo, seq: 4, comment: longComment } },
}

export const WithImage: Story = {
  name: 'A comment with an image shows the image below its text',
  args: {
    todo: {
      ...todo,
      resolution: 'completed',
      comment: `It came out in this order.\n\n${image}`,
    },
  },
}

export const ImagesAlone: Story = {
  name: 'Two images without text are evenly spaced below the strip',
  args: { todo: { ...todo, comment: `${image}\n${image}` } },
}

export const WithFile: Story = {
  name: 'A comment with a file shows its name below the text',
  args: {
    todo: { ...todo, resolution: 'completed', comment: 'From yesterday.' },
    files: ['sample.csv'],
  },
}

export const ImageAndFile: Story = {
  name: 'The name of a file follows the image',
  args: {
    todo: { ...todo, comment: `It came out in this order.\n\n${image}` },
    files: ['sample.csv'],
  },
}

export const LongCommentWithFile: Story = {
  name: 'The name of a file has space above it under the fold button',
  args: {
    todo: { ...todo, seq: 6, comment: longComment },
    files: ['sample.csv'],
  },
}

export const FileAlone: Story = {
  name: 'A file without a comment shows its name right below the strip',
  args: { todo: { ...todo, comment: null }, files: ['sample.csv'] },
}

export const TwoFiles: Story = {
  name: 'Two files take a row each and a long name wraps',
  args: {
    todo: { ...todo, comment: null },
    files: [
      'sample.csv',
      'a-fictional-report-with-a-very-long-name-that-does-not-fit-on-a-single-row-of-the-record-on-any-screen.txt',
    ],
  },
}

export const PhoneWithFile: Story = {
  name: 'A file on a phone is listed in the larger text of the record',
  args: {
    isMobile: true,
    todo: { ...todo, comment: 'From yesterday.' },
    files: ['sample.csv'],
  },
}

export const Phone: Story = {
  name: 'A record on a phone is wider with larger text and a taller button',
  args: {
    isMobile: true,
    todo: { ...todo, seq: 5, comment: `${longComment}\n\n${image}` },
  },
}
