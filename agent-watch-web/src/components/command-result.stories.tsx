import type { Meta, StoryObj } from '@storybook/react-vite'

import { CommandResult } from '#components/command-result'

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
