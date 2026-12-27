import { expect, it } from 'vitest'

import { getSessionCloseCopy } from '#session-close-copy'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'in_progress',
  activityStatus: 'working',
  isPaused: false,
  kind: null,
  title: 'Implement the sample workflow',
  preview: null,
  elapsedSeconds: 42,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const failedUntilDoneRunningSession: Session = {
  ...session,
  untilDoneNeedsAction: true,
  untilDoneResult: {
    outcome: 'failed',
    taskId: 'sample-task',
    targets: [
      {
        id: 'sample-target',
        kind: 'github_pull_request',
        reference: 'sample-target',
        title: 'Sample target',
        url: null,
        state: 'failed',
      },
    ],
    occurredAt: '2035-01-01T00:00:00Z',
    reason: 'Sample target failed',
  },
}

it.each([
  {
    name: 'to-do sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Todo',
      waitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
      ],
    } satisfies Session,
    expected: {
      title: 'Close before doing the to-do?',
      description:
        'It is waiting for you to do this to-do. Closing ends the session and withdraws it.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'Done sessions with one to-do set aside for later',
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      todoLaterCount: 1,
      unlistedWaitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'Sample task' },
      ],
    } satisfies Session,
    expected: {
      title: 'Close with a to-do left?',
      description:
        'You set this to-do aside for later. Closing ends the session and withdraws it.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'Done sessions with multiple to-dos set aside for later',
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      todoLaterCount: 3,
      unlistedWaitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'First task' },
        { kind: 'Review', since: '2035-01-01T00:00:01Z', title: 'Review item' },
        { kind: 'Todo', since: '2035-01-01T00:00:02Z', title: 'Second task' },
        { kind: 'Todo', since: '2035-01-01T00:00:03Z', title: 'Third task' },
      ],
    } satisfies Session,
    expected: {
      title: 'Close with 3 to-dos left?',
      description:
        'You set these to-dos aside for later. Closing ends the session and withdraws them.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'sessions stopped after a failed Later wait',
    session: {
      ...failedUntilDoneRunningSession,
      category: 'needs_action',
      activityStatus: 'stopped',
      kind: 'Stopped',
      waitingItems: [{ kind: 'Stopped', since: '2035-01-01T00:00:00Z' }],
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'It stopped without asking you anything. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'to-do sessions without a listed to-do',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'stopped',
      kind: 'Todo',
      waitingItems: [{ kind: 'Stopped', since: '2035-01-01T00:00:00Z' }],
      unlistedWaitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'Later work' },
      ],
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'It stopped without asking you anything. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'working sessions',
    session,
    expected: {
      title: 'Stop and close this session?',
      description:
        'It is working now. Closing stops the work in progress and ends the session.',
      confirmLabel: 'Stop and close',
    },
  },
  {
    name: 'sessions still working after a failed Later wait',
    session: failedUntilDoneRunningSession,
    expected: {
      title: 'Stop and close this session?',
      description:
        'It is working now. Closing stops the work in progress and ends the session.',
      confirmLabel: 'Stop and close',
    },
  },
  {
    name: 'working sessions without a terminal pane',
    session: { ...session, canOpenInTerminal: false } satisfies Session,
    expected: {
      title: 'Close without stopping the work?',
      description:
        'This session has no terminal pane to stop. Closing marks it ended, but the work in progress may continue.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'waiting sessions with background tasks',
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'waiting',
      waitingForBackgroundTasks: true,
    } satisfies Session,
    expected: {
      title: 'Stop and close this session?',
      description:
        'These are still running. Closing stops them and ends the session.',
      confirmLabel: 'Stop and close',
    },
  },
  {
    name: 'waiting sessions with one running task',
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'waiting',
      waitingForBackgroundTasks: true,
      runningTaskCounts: { backgroundTasks: 0, subagents: 1 },
    } satisfies Session,
    expected: {
      title: 'Stop and close this session?',
      description:
        'This is still running. Closing stops it and ends the session.',
      confirmLabel: 'Stop and close',
    },
  },
  {
    name: 'waiting sessions with background tasks and no terminal pane',
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'waiting',
      waitingForBackgroundTasks: true,
      canOpenInTerminal: false,
    } satisfies Session,
    expected: {
      title: 'Close without stopping the work?',
      description:
        'This session has no terminal pane to stop. Closing marks it ended, but the work in progress may continue.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'question sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Question',
    } satisfies Session,
    expected: {
      title: 'Close without answering?',
      description:
        'It is waiting for your answer to a question. Closing ends the session, and the question stays unanswered.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'proposal sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Proposal',
    } satisfies Session,
    expected: {
      title: 'Close without choosing?',
      description:
        'It is waiting for you to choose a proposal. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'approval sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Approve',
    } satisfies Session,
    expected: {
      title: 'Close without allowing?',
      description:
        'It is waiting for permission to run a command. Closing ends the session without running it.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'review sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Review',
    } satisfies Session,
    expected: {
      title: 'Close before reviewing?',
      description:
        'It is waiting for your review. Closing ends the session; the pull request stays open.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'plan sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Plan',
    } satisfies Session,
    expected: {
      title: 'Close without confirming the plan?',
      description:
        'It is waiting for you to confirm its plan. Closing ends the session before any of the plan is carried out.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'error sessions',
    session: {
      ...session,
      category: 'needs_action',
      activityStatus: 'waiting',
      kind: 'Error',
    } satisfies Session,
    expected: {
      title: 'Close with the error unresolved?',
      description:
        'Its last run failed. Closing ends the session without fixing the error.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'waiting sessions',
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'waiting',
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'It is waiting for your next message. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'waiting sessions stopped on their own wait',
    session: {
      ...session,
      category: 'waiting',
      activityStatus: 'stopped',
      kind: 'Stopped',
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'It is waiting for your next message. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'done sessions with a to-do kind',
    session: {
      ...session,
      category: 'done',
      activityStatus: 'stopped',
      kind: 'Todo',
      waitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'Later work' },
      ],
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'It is waiting for your next message. Closing ends the session.',
      confirmLabel: 'Close session',
    },
  },
  {
    name: 'Later sessions with an earlier request kind',
    session: {
      ...session,
      category: 'later',
      kind: 'Question',
    } satisfies Session,
    expected: {
      title: 'Close this session?',
      description:
        'You set it aside for later. Closing ends the session, and it leaves Later.',
      confirmLabel: 'Close session',
    },
  },
])(
  'returns the state-specific confirmation copy for $name',
  ({ session, expected }) => {
    expect(getSessionCloseCopy(session)).toEqual(expected)
  },
)

it.each([
  {
    name: 'one child session',
    childCount: 1,
    childNote: 'Close all also closes the sessions it started.',
  },
  {
    name: 'several child sessions',
    childCount: 2,
    childNote: 'Close all also closes the sessions they started.',
  },
])(
  'keeps the state copy and adds the child note for $name',
  ({ childCount, childNote }) => {
    expect(getSessionCloseCopy(session, undefined, childCount)).toEqual({
      title: 'Stop and close this session?',
      description:
        'It is working now. Closing stops the work in progress and ends the session.',
      confirmLabel: 'Close only this one',
      childNote,
    })
  },
)

it.each([
  {
    name: 'one child session',
    childCount: 1,
    expected: {
      title: 'Close with a child session still open?',
      description:
        'This session is done, but the session it started is still open. Close all also closes the sessions it started.',
      confirmLabel: 'Close only this one',
    },
  },
  {
    name: 'several child sessions',
    childCount: 3,
    expected: {
      title: 'Close with 3 child sessions still open?',
      description:
        'This session is done, but the sessions it started are still open. Close all also closes the sessions they started.',
      confirmLabel: 'Close only this one',
    },
  },
])('returns Done copy for $name', ({ childCount, expected }) => {
  expect(
    getSessionCloseCopy(
      { ...session, category: 'done', activityStatus: 'stopped' },
      undefined,
      childCount,
    ),
  ).toEqual(expected)
})
