import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import { CommandResult } from '#components/command-result'
import { ReferenceWriter } from '#components/markdown-reference-links'
import {
  createReferencedItemStores,
  type ReferencedCard,
  ReferencedItemsContext,
} from '#referenced-items'

const script = `cd packages/notify
bun install --frozen-lockfile
bun run build && \\
  bun run test --reporter=verbose src/notify/retry.test.ts`

const meta = {
  component: CommandResult,
  args: {
    result: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example/web-app',
      command: 'bun run test',
      output: ' Test Files  7 passed (7)\n      Tests  45 passed (45)',
    },
    time: '12:03',
  },
} satisfies Meta<typeof CommandResult>

export default meta
type Story = StoryObj<typeof meta>

export const Succeeded: Story = {
  name: 'A successful command shows Ran and its output',
}

export const Failed: Story = {
  name: 'A failed command shows its exit code in red',
  args: {
    result: {
      status: 'failed',
      exitCode: 1,
      cwd: '~/src/example/web-app',
      command: 'bun run test',
      output:
        '   × stops after the limit\n     AssertionError: expected 4 to be 3',
    },
  },
}

export const Cancelled: Story = {
  name: 'A cancelled command with no output shows that it is empty',
  args: {
    result: {
      status: 'cancelled',
      cwd: '~/src/example/web-app',
      command: 'bun run test',
      output: '(empty)',
    },
  },
}

export const TimedOut: Story = {
  name: 'A command stopped by a past time limit shows Timed out in red',
  args: {
    result: {
      status: 'timedOut',
      cwd: '~/src/example/web-app',
      command: 'bun run test',
      output: ' ✓ src/notify/queue.test.ts (9 tests) 1.24s',
    },
  },
}

export const MultipleLines: Story = {
  name: 'A script of several lines shows its first line and the number of others',
  args: {
    result: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example/web-app',
      command: script,
      output: ' Test Files  1 passed (1)',
    },
  },
}

export const MultipleLinesOpen: Story = {
  name: 'A script of several lines is shown in full below the heading',
  args: { ...MultipleLines.args, defaultLinesOpen: true },
}

export const LongOutput: Story = {
  name: 'A long output scrolls inside the frame from its start',
  args: {
    result: {
      status: 'succeeded',
      exitCode: 0,
      cwd: '~/src/example/web-app',
      command: 'seq 30',
      output: Array.from({ length: 30 }, (_, index) => String(index + 1)).join(
        '\n',
      ),
    },
  },
}

export const Queued: Story = {
  name: 'A result the agent has not read yet says Queued instead of a time',
  args: { time: 'Queued' },
}

export const Phone: Story = {
  name: 'A result on a phone has a taller heading and smaller output',
  args: { ...MultipleLines.args, isMobile: true },
}

// Stands in for what the stores know about the to-do.
function withTodoCard(state: ReferencedCard['state']): Decorator {
  const stores = createReferencedItemStores()
  const card = {
    status: 'found' as const,
    value: {
      reference: 'todo-3',
      title: 'Run the tests and check them',
      state,
    },
  }
  const items = { ...stores, cards: { ...stores.cards, get: () => card } }
  return (Story) => (
    <ReferencedItemsContext.Provider value={items}>
      <ReferenceWriter.Provider value="sample-session">
        <Story />
      </ReferenceWriter.Provider>
    </ReferencedItemsContext.Provider>
  )
}

const todoResult = (state: string) => ({
  ...meta.args.result,
  todo: { seq: 3, state },
})

export const TodoDone: Story = {
  name: 'A result that completed its to-do says now done',
  args: { result: todoResult('now done') },
  decorators: [withTodoCard('done')],
}

export const TodoOpen: Story = {
  name: 'A failed result says its to-do is still open',
  args: {
    result: { ...todoResult('still open'), status: 'failed', exitCode: 1 },
  },
  decorators: [withTodoCard('waiting')],
}

export const TodoWaiting: Story = {
  name: 'A successful result says other commands of its to-do have not succeeded',
  args: {
    result: todoResult('still open, other commands have not succeeded yet'),
  },
  decorators: [withTodoCard('waiting')],
}

export const TodoAlreadyClosed: Story = {
  name: 'A result of a to-do closed during the run says already closed',
  args: { result: todoResult('already closed') },
  decorators: [withTodoCard('done')],
}

export const TodoMultipleLinesOpen: Story = {
  name: 'The to-do line is below all lines of an open script',
  args: {
    result: { ...todoResult('now done'), command: script },
    defaultLinesOpen: true,
  },
  decorators: [withTodoCard('done')],
}

export const TodoPhone: Story = {
  name: 'A to-do line on a phone has larger text and a taller link',
  args: { result: todoResult('now done'), isMobile: true },
  decorators: [withTodoCard('done')],
}
