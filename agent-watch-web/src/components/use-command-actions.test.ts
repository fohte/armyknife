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

// A run started elsewhere is older than a refused start of this page.
it('prefers the running record to a newer finished one', () => {
  const refused: AsyncAction = {
    ...record,
    id: 2,
    status: 'commandFailed',
    createdAt: 2_000,
  }
  const running: AsyncAction = {
    ...record,
    id: 1,
    status: 'runningCommand',
    createdAt: 1_000,
  }

  expect(
    findCommandAction([refused, running], {
      sessionId: 'sample-session',
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    }),
  ).toBe(running)
})
