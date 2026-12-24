import { expect, it } from 'vitest'

import { isCommandResultText } from '#components/command-result-message'

it.each([
  {
    name: 'a timeout reported in minutes',
    status: 'timed out after 10 minutes',
  },
  {
    name: 'a timeout reported in seconds',
    status: 'timed out after 30 seconds',
  },
  { name: 'an exit code', status: 'exited with code 1' },
  { name: 'a cancellation', status: 'cancelled' },
])('recognizes a command result with $name', ({ status }) => {
  expect(
    isCommandResultText(
      `Command ${status} in /workspace/example.\n\nCommand:\n$ printf safe`,
    ),
  ).toBe(true)
})

it.each([
  { name: 'one output block', blocks: 'Output:\nsample' },
  {
    name: 'separate stdout and stderr blocks',
    blocks: 'stdout:\nsample\n\nstderr:\n(empty)',
  },
])('recognizes a command result with $name', ({ blocks }) => {
  expect(
    isCommandResultText(
      `Command exited with code 0 in /workspace/example.\n\nCommand:\n$ printf safe\n\n${blocks}`,
    ),
  ).toBe(true)
})
