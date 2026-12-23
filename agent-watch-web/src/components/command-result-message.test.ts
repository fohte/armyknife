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
])('recognizes a command result with $name', ({ status }) => {
  expect(
    isCommandResultText(
      `Command ${status} in /workspace/example.\n\nCommand:\n$ printf safe`,
    ),
  ).toBe(true)
})
