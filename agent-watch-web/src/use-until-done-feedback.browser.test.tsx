import { act, useCallback, useEffect } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { Session, UntilDoneResult, UntilDoneTarget } from '#types'
import { useUntilDoneFeedback } from '#use-until-done-feedback'

let container: HTMLDivElement
let root: Root | null = null
const ignoreOpenSession = () => undefined

function FeedbackHarness({
  loaded,
  sessions,
  onOpenSession,
}: {
  loaded: boolean
  sessions: readonly Session[]
  onOpenSession: (sessionId: string) => void
}) {
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  const feedback = useOptionalAsyncActionFeedback()
  const openSession = useCallback(
    (sessionId: string) => {
      onOpenSession(sessionId)
    },
    [onOpenSession],
  )
  const onSessionSnapshot = useUntilDoneFeedback({
    startAsyncAction,
    recordUntilDoneActions: feedback?.recordUntilDoneActions,
    openSession,
  })
  useEffect(() => {
    if (loaded) onSessionSnapshot(sessions)
  }, [loaded, onSessionSnapshot, sessions])

  return (
    <button
      type="button"
      onClick={() => {
        feedback?.openActivity()
      }}
    >
      Show activity
    </button>
  )
}

function session(
  untilDoneResult?: UntilDoneResult,
  id = 'example-session',
): Session {
  return {
    id,
    category: 'later',
    isPaused: true,
    kind: null,
    title: 'Review the example rollout',
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'example-org/example-service',
    project: 'example-project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    ...(untilDoneResult === undefined ? {} : { untilDoneResult }),
  }
}

function result(
  outcome: UntilDoneResult['outcome'],
  occurredAt: string,
  reason?: string,
  target?: UntilDoneTarget,
): UntilDoneResult {
  const targetReference =
    'https://github.com/example-org/example-service/pull/42'
  return {
    outcome,
    taskId: 'example-task',
    targets: [
      target ?? {
        id: targetReference,
        kind: 'github_pull_request',
        reference: targetReference,
        title: 'Example pull request',
        url: targetReference,
        state: outcome === 'resumed' ? 'resolved' : 'failed',
      },
    ],
    occurredAt,
    ...(reason === undefined ? {} : { reason }),
  }
}

async function render(
  loaded: boolean,
  sessions: readonly Session[],
  onOpenSession = ignoreOpenSession,
) {
  if (root === null) throw new Error('The test root is not initialized.')
  await act(async () => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <FeedbackHarness
          loaded={loaded}
          sessions={sessions}
          onOpenSession={onOpenSession}
        />
      </AsyncActionFeedbackProvider>,
    )
    await Promise.resolve()
  })
}

beforeEach(() => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
})

it('toasts once when a session receives a new resumed result', async () => {
  const onOpenSession = vi.fn()
  await render(true, [session()], onOpenSession)
  const resumed = session(
    result('resumed', new Date(Date.now() + 1_000).toISOString()),
  )
  await render(true, [resumed], onOpenSession)

  const toast = container.querySelector('.async-action-toast-stack')
  const actual = `${String(toast?.querySelectorAll('.async-action-item').length)}\n${toast?.querySelector('strong')?.textContent ?? ''}\n${toast?.querySelector('button')?.textContent ?? ''}`
  expect(actual).toBe('1\nResumed · PR #42 was merged\nOpen')
  await act(async () => {
    toast?.querySelector('button')?.click()
    await Promise.resolve()
  })
  expect(JSON.stringify(onOpenSession.mock.calls)).toBe('[["example-session"]]')
})

it('shows the failure reason in the toast', async () => {
  await render(true, [session()])
  await render(true, [
    session(
      result(
        'failed',
        new Date(Date.now() + 1_000).toISOString(),
        'The example request was closed without merging.',
      ),
    ),
  ])

  const toast = container.querySelector('.async-action-toast-stack')
  const actual = `${toast?.querySelector('strong')?.textContent ?? ''}\n${toast?.querySelector('.async-action-error')?.textContent ?? ''}\n${Array.from(toast?.querySelectorAll('.async-action-controls button') ?? [], (button) => button.textContent).join('\n')}`
  expect(actual).toBe(
    'Wait failed · PR #42\nThe example request was closed without merging.\nOpen\nDetails',
  )
})

const completedPullRequest: UntilDoneTarget = {
  id: 'https://github.com/example-org/example-service/pull/41',
  kind: 'github_pull_request',
  reference: 'https://github.com/example-org/example-service/pull/41',
  title: 'Example completed pull request',
  url: 'https://github.com/example-org/example-service/pull/41',
  state: 'resolved',
}

const failedPullRequest: UntilDoneTarget = {
  id: 'https://github.com/example-org/example-service/pull/42',
  kind: 'github_pull_request',
  reference: 'https://github.com/example-org/example-service/pull/42',
  title: 'Example failed pull request',
  url: 'https://github.com/example-org/example-service/pull/42',
  state: 'failed',
}

it.each([
  {
    name: 'only targets marked failed',
    targets: [completedPullRequest, failedPullRequest],
    expectedHeading: 'Wait failed · PR #42',
  },
  {
    name: 'all targets when none are marked failed',
    targets: [
      completedPullRequest,
      {
        ...completedPullRequest,
        id: 'https://github.com/example-org/example-service/pull/43',
        reference: 'https://github.com/example-org/example-service/pull/43',
        url: 'https://github.com/example-org/example-service/pull/43',
      },
    ],
    expectedHeading: 'Wait failed · PR #41 and PR #43',
  },
])('$name in the failed wait heading', async ({ targets, expectedHeading }) => {
  await render(true, [session()])
  await render(true, [
    session({
      ...result(
        'failed',
        new Date(Date.now() + 1_000).toISOString(),
        'The example request was closed without merging.',
      ),
      targets,
    }),
  ])

  const toast = container.querySelector('.async-action-toast-stack')
  const snapshot = () => ({
    heading: toast?.querySelector('strong')?.textContent ?? '',
    reason: toast?.querySelector('.async-action-error')?.textContent ?? '',
    actions: Array.from(
      toast?.querySelectorAll('.async-action-controls button') ?? [],
      (button) => button.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    heading: expectedHeading,
    reason: 'The example request was closed without merging.',
    actions: ['Open', 'Details'],
  })
})

it.each([
  {
    name: 'GitHub issue target',
    target: {
      id: 'https://github.com/example-org/example-service/issues/43',
      kind: 'github_issue',
      reference: 'https://github.com/example-org/example-service/issues/43',
      title: 'Example issue',
      url: 'https://github.com/example-org/example-service/issues/43',
      state: 'resolved',
    } satisfies UntilDoneTarget,
    expected: 'Resumed · issue #43 was closed',
  },
  {
    name: 'TQ task target',
    target: {
      id: 'task-uuid-2',
      kind: 'tq_task',
      reference: '#42',
      title: 'Example task',
      url: null,
      state: 'resolved',
    } satisfies UntilDoneTarget,
    expected: 'Resumed · tq-42 was completed',
  },
])(
  '$name uses the awaited target in the toast heading',
  async ({ target, expected }) => {
    await render(true, [session()])
    await render(true, [
      session(
        result(
          'resumed',
          new Date(Date.now() + 1_000).toISOString(),
          undefined,
          target,
        ),
      ),
    ])

    expect(
      container.querySelector('.async-action-toast-stack strong')?.textContent,
    ).toBe(expected)
  },
)

function headingAndIcon(list: string) {
  const item = container.querySelector(`${list} .async-action-item`)
  return {
    heading: item?.querySelector('strong')?.textContent,
    icon: item?.querySelector(':scope > svg')?.getAttribute('class'),
  }
}

it.each([
  { name: 'a new result', ageMs: -1_000, list: '.async-action-toast-stack' },
  {
    name: 'a result present at load',
    ageMs: 60_000,
    list: '.async-action-activity-list',
  },
])(
  'names only the changes-requested pull request with a ± for $name',
  async ({ ageMs, list }) => {
    const changesRequested: UntilDoneResult = {
      ...result('resumed', new Date(Date.now() - ageMs).toISOString()),
      targets: [
        { ...completedPullRequest, state: 'waiting' },
        {
          ...failedPullRequest,
          state: 'resolved',
          condition: 'changes_requested',
        },
      ],
    }
    if (ageMs < 0) await render(true, [session()])
    await render(true, [session(changesRequested)])
    await act(async () => {
      container.querySelector('button')?.click()
      await Promise.resolve()
    })

    expect(headingAndIcon(list)).toEqual({
      heading: 'Resumed · PR #42 was not approved',
      icon: 'lucide lucide-diff async-action-changes-requested',
    })
  },
)

it('records a result present at load in Activity without toasting it', async () => {
  await render(true, [
    session(result('resumed', new Date(Date.now() - 60_000).toISOString())),
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const row = container.querySelector('.async-action-activity-list')
  const item = row?.querySelector('.async-action-item')
  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${item?.querySelector('strong')?.textContent ?? ''}\n${item?.querySelector('.async-action-session-link')?.textContent ?? ''}\n${item?.querySelector('.async-action-controls button')?.textContent ?? ''}`
  expect(actual).toBe(
    '0\nResumed · PR #42 was merged\nReview the example rollout\nOpen',
  )
})

it('keeps an older result in Activity when its session first arrives later', async () => {
  await render(false, [])
  await render(true, [
    session(result('resumed', new Date(Date.now() - 60_000).toISOString())),
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const item = container.querySelector(
    '.async-action-activity-list .async-action-item',
  )
  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${item?.querySelector('strong')?.textContent ?? ''}`
  expect(actual).toBe('0\nResumed · PR #42 was merged')
})

it('does not record an old failed result after its session is handled', async () => {
  await render(true, [
    {
      ...session(
        result(
          'failed',
          new Date(Date.now() - 60_000).toISOString(),
          'The example request was closed without merging.',
        ),
      ),
      category: 'done',
      untilDoneNeedsAction: false,
    },
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${String(container.querySelectorAll('.async-action-activity-list .async-action-item').length)}`
  expect(actual).toBe('0\n0')
})

it('does not record an expired resumed result at load', async () => {
  await render(true, [
    session(
      result('resumed', new Date(Date.now() - 10 * 60_000).toISOString()),
    ),
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${String(container.querySelectorAll('.async-action-activity-list .async-action-item').length)}`
  expect(actual).toBe('0\n0')
})

it('records an old failed result when the session still needs action', async () => {
  await render(true, [
    {
      ...session(
        result(
          'failed',
          new Date(Date.now() - 60_000).toISOString(),
          'The example request was closed without merging.',
        ),
      ),
      category: 'needs_action',
      untilDoneNeedsAction: true,
    },
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${String(container.querySelectorAll('.async-action-activity-list .async-action-item').length)}`
  expect(actual).toBe('0\n1')
})

it('opens the failed result in Activity from its Details action', async () => {
  await render(true, [session()])
  await render(true, [
    session(
      result(
        'failed',
        new Date(Date.now() + 1_000).toISOString(),
        'The example request was closed without merging.',
      ),
    ),
  ])
  const detailsButton = container.querySelector<HTMLButtonElement>(
    '.async-action-toast-stack button[aria-label="Details in Activity"]',
  )
  await act(async () => {
    detailsButton?.click()
    await Promise.resolve()
  })

  const activity = container.querySelector('.async-action-activity')
  const selectedItem = container.querySelector(
    '.async-action-activity-list .is-selected .async-action-item',
  )
  const actual = `${activity?.getAttribute('aria-label') ?? ''}\n${selectedItem?.querySelector('strong')?.textContent ?? ''}`
  expect(actual).toBe('Activity\nWait failed · PR #42')
})

it('opens the session from its Activity title link', async () => {
  const onOpenSession = vi.fn()
  await render(true, [session()], onOpenSession)
  await render(
    true,
    [session(result('resumed', new Date(Date.now() + 1_000).toISOString()))],
    onOpenSession,
  )
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })
  const sessionLink = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-list .async-action-session-link',
  )
  await act(async () => {
    sessionLink?.click()
    await Promise.resolve()
  })

  expect(onOpenSession.mock.calls).toEqual([['example-session']])
})

it('does not duplicate an Activity item for a repeated feed result', async () => {
  await render(true, [session()])
  const resumed = session(
    result('resumed', new Date(Date.now() + 1_000).toISOString()),
  )
  await render(true, [resumed])
  await render(true, [{ ...resumed }])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const toastCount = container.querySelectorAll(
    '.async-action-toast-stack .async-action-item',
  ).length
  const activityCount = container.querySelectorAll(
    '.async-action-activity-list .async-action-item',
  ).length
  expect(`${String(toastCount)}\n${String(activityCount)}`).toBe('1\n1')
})

it('records multiple new results from one feed update as one toast batch', async () => {
  await render(true, [session()])
  await render(true, [
    session(
      result('resumed', new Date(Date.now() + 1_000).toISOString()),
      'example-session-a',
    ),
    session(
      result(
        'failed',
        new Date(Date.now() + 2_000).toISOString(),
        'The example request failed.',
      ),
      'example-session-b',
    ),
  ])

  const toastCount = container.querySelectorAll(
    '.async-action-toast-stack .async-action-item',
  ).length
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })
  const activityCount = container.querySelectorAll(
    '.async-action-activity-list .async-action-item',
  ).length

  expect(`${String(toastCount)}\n${String(activityCount)}`).toBe('2\n2')
})

it('accepts a later valid timestamp after an invalid result timestamp', async () => {
  await render(true, [session()])
  await render(true, [session(result('resumed', 'not-a-date'))])
  await render(true, [
    session(result('resumed', new Date(Date.now() + 1_000).toISOString())),
  ])

  const toast = container.querySelector('.async-action-toast-stack')
  const actual = `${String(toast?.querySelectorAll('.async-action-item').length)}\n${toast?.querySelector('strong')?.textContent ?? ''}`
  expect(actual).toBe('1\nResumed · PR #42 was merged')
})
