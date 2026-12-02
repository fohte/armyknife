import { act, useCallback } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { Session, UntilDoneResult } from '#types'
import { useUntilDoneFeedback } from '#use-until-done-feedback'

let container: HTMLDivElement
let root: Root | null = null

function FeedbackHarness({
  loaded,
  sessions,
}: {
  loaded: boolean
  sessions: readonly Session[]
}) {
  const startAsyncAction = useAsyncActionStarter(() => undefined)
  const feedback = useOptionalAsyncActionFeedback()
  const openSession = useCallback(() => undefined, [])
  useUntilDoneFeedback({ loaded, sessions, startAsyncAction, openSession })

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

function session(untilDoneResult?: UntilDoneResult): Session {
  return {
    id: 'example-session',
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
): UntilDoneResult {
  return {
    outcome,
    taskId: 'example-task',
    targets: [],
    occurredAt,
    ...(reason === undefined ? {} : { reason }),
  }
}

async function render(loaded: boolean, sessions: readonly Session[]) {
  if (root === null) throw new Error('The test root is not initialized.')
  await act(async () => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <FeedbackHarness loaded={loaded} sessions={sessions} />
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
  await render(true, [session()])
  const resumed = session(
    result('resumed', new Date(Date.now() + 1_000).toISOString()),
  )
  await render(true, [resumed])

  const toast = container.querySelector('.async-action-toast-stack')
  const actual = `${String(toast?.querySelectorAll('.async-action-item').length)}\n${toast?.querySelector('strong')?.textContent ?? ''}\n${toast?.querySelector('button')?.textContent ?? ''}`
  expect(actual).toBe('1\nResumed · Review the example rollout\nOpen')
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
  const actual = `${toast?.querySelector('strong')?.textContent ?? ''}\n${toast?.querySelector('.async-action-error')?.textContent ?? ''}\n${toast?.querySelector('button')?.textContent ?? ''}`
  expect(actual).toBe(
    'Wait failed · Review the example rollout\nThe example request was closed without merging.\nOpen',
  )
})

it('records a result present at load in Activity without toasting it', async () => {
  await render(true, [
    session(result('resumed', new Date(Date.now() - 60_000).toISOString())),
  ])
  await act(async () => {
    container.querySelector('button')?.click()
    await Promise.resolve()
  })

  const row = container.querySelector('.async-action-activity-list')
  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${row?.querySelector('strong')?.textContent ?? ''}\n${row?.querySelector('button')?.textContent ?? ''}`
  expect(actual).toBe('0\nResumed · Review the example rollout\nOpen')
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
