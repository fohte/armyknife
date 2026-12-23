import '#components/reference-card.css'

import type { Meta, StoryObj } from '@storybook/react-vite'

import { TaskSessions } from '#components/task-sessions'
import {
  fewSessions,
  relatedSession,
} from '#components/task-sessions-fixtures.test'
import {
  createReferencedItemStores,
  type ReferencedItems,
  ReferencedItemsContext,
} from '#referenced-items'
import type { Session } from '#types'

// Stands in for what the store knows about the task.
function withLookup(
  lookup: ReturnType<ReferencedItems['taskSessions']['get']>,
): NonNullable<Meta<typeof TaskSessions>['render']> {
  return (args) => {
    const stores = createReferencedItemStores()
    return (
      <ReferencedItemsContext.Provider
        value={{
          ...stores,
          taskSessions: { ...stores.taskSessions, get: () => lookup },
        }}
      >
        <TaskSessions {...args} />
      </ReferencedItemsContext.Provider>
    )
  }
}

const found = (sessions: Session[]) =>
  withLookup({ status: 'found', value: { number: 2048, sessions } })

const meta = {
  component: TaskSessions,
  args: { number: 2048 },
  decorators: [
    (Story, { parameters }) => (
      <div
        className="reference-card"
        data-sheet={parameters['sheet'] === true ? 'true' : undefined}
      >
        <Story />
      </div>
    ),
  ],
  render: found(fewSessions()),
} satisfies Meta<typeof TaskSessions>

export default meta
type Story = StoryObj<typeof meta>

export const FewSessions: Story = {
  name: 'Open sessions come first, each with its state, title and age',
}

export const PhoneSheet: Story = {
  parameters: { sheet: true },
  name: 'In the phone sheet each session row is tall enough to tap',
}

export const ManySessions: Story = {
  render: found([
    relatedSession('working-1', 'Implement the retry limit', 'working', 2),
    relatedSession('closed-1', 'Fix how the config is read', 'closed', 60),
    relatedSession('3f2a91c0-untitled', '', 'closed', 300),
    relatedSession('closed-2', 'Count the retries', 'closed', 1440),
    relatedSession('closed-3', 'Fix the notification settings', 'closed', 2880),
    ...Array.from({ length: 7 }, (_, index) =>
      relatedSession(`old-${String(index)}`, 'Old work', 'closed', 4320),
    ),
  ]),
  name: 'Sessions after the fifth are only counted, and all of them are closed',
}

export const Loading: Story = {
  render: withLookup({ status: 'loading' }),
  name: 'A gray line stands in while the sessions are looked up',
}

export const Failed: Story = {
  render: withLookup({ status: 'failed' }),
  name: 'A failed lookup says that the sessions could not be loaded',
}

export const NoSessions: Story = {
  render: found([]),
  name: 'A task without sessions says that none is open or recently closed',
}
