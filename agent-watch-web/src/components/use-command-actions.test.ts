import { expect, it } from 'vitest'

import type { AsyncAction } from '#async-action-model'
import { findCommandAction } from '#components/use-command-actions'

const record = {
  kind: 'command',
  sessionId: 'sample-session',
  sessionTitle: 'Sample session',
  command: 'printf safe',
  commandMessageText: 'Run `! printf safe`.',
} as const

// A start of this page that is refused, while another page runs the commands.
const refused: AsyncAction = {
  ...record,
  id: 2,
  status: 'commandFailed',
  createdAt: 2_000,
  completedAt: 2_100,
}
// The run of the other page, listed before this page was refused.
const run = { ...record, id: 1, createdAt: 1_000 }

it.each<{ name: string; run: AsyncAction }>([
  {
    name: 'the run that is still running',
    run: { ...run, status: 'runningCommand' },
  },
  {
    name: 'the run that finished after the refusal',
    run: { ...run, status: 'ranCommand', completedAt: 3_000 },
  },
])('shows $name', ({ run }) => {
  expect(
    findCommandAction([refused, run], {
      sessionId: 'sample-session',
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    }),
  ).toBe(run)
})
