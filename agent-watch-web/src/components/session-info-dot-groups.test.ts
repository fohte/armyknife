import { expect, it } from 'vitest'

import { getSessionInfoDotGroups } from '#components/session-info-dot-groups'

it('keeps one dot per open row, grouped in the column order', () => {
  const groups = getSessionInfoDotGroups({
    pullRequests: [
      { number: 41, state: 'Open', ciState: 'Failed' },
      { number: 40, state: 'Merged' },
      {
        number: 42,
        state: 'Open',
        ciState: 'Successful',
        isCurrentBranch: true,
      },
    ],
    backgroundTasks: [
      {
        id: 'fixture-command',
        description: 'Run the fictional check',
        elapsedSeconds: 1,
        kind: 'background_task',
      },
      {
        id: 'fixture-agent',
        description: 'Inspect the fictional module',
        elapsedSeconds: 1,
        kind: 'subagent',
      },
    ],
    tasks: [
      { id: 'fixture-open-task', number: 7, title: 'Fix', priority: null },
      {
        id: 'fixture-closed-task',
        number: 8,
        title: 'Ship',
        priority: null,
        isClosed: true,
      },
    ],
    treeSessions: [],
  })

  expect(
    groups.map(({ name, dots }) => ({
      name,
      classNames: dots.map(({ className }) => className),
    })),
  ).toEqual([
    {
      name: 'Pull requests',
      classNames: [
        'session-pr-ci-dot is-passed',
        'session-pr-ci-dot is-failed',
      ],
    },
    { name: 'Running', classNames: ['session-info-mark', 'session-info-mark'] },
    { name: 'Tasks', classNames: ['session-info-mark'] },
  ])
})
