import { errAsync, okAsync, type ResultAsync } from 'neverthrow'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import {
  AsyncActionFeedbackProvider,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import type { SessionOperationError } from '#session-operations'
import type { Session } from '#types'
import { useLaterSessionActions } from '#use-later-session-actions'

const session: Session = {
  id: 'session-imaginary',
  workType: null,
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Prepare an imaginary announcement',
  preview: null,
  elapsedSeconds: 8,
  unread: false,
  task: null,
  repo: 'sample-org/paper-boat',
  project: 'paper-boat',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}
const sessions = [session]

const openSession = vi.fn<(sessionId: string) => void>()
const noop = () => undefined

let container: HTMLDivElement
let root: Root

function Probe({
  run,
}: {
  run: () => ResultAsync<unknown, SessionOperationError>
}) {
  const feedback = useOptionalAsyncActionFeedback()
  const actions = useLaterSessionActions({
    isMobile: false,
    sessions,
    navigableSessions: sessions,
    pendingOperations: [],
    navigate: noop,
    openSession,
    runSessionOperation: async () => await run(),
    setError: noop,
    setLaterExpanded: noop,
  })
  return (
    <>
      <button
        data-action="open"
        type="button"
        onClick={() => {
          actions.openWaitPalette(session.id)
        }}
      >
        open
      </button>
      <button
        data-action="wait"
        type="button"
        onClick={() => {
          actions.submitWaitForTargets(['task-imaginary-other'], {
            conditions: 'PR #12 is merged',
            sessions: 'tq-58 · 2 sessions',
          })
        }}
      >
        wait
      </button>
      <button
        data-action="activity"
        type="button"
        onClick={() => {
          feedback?.openActivity()
        }}
      >
        activity
      </button>
      <output>
        {actions.waitPaletteSubmissionError ??
          (actions.waitPaletteOpen ? 'open' : 'closed')}
      </output>
    </>
  )
}

async function click(selector: string) {
  const element = container.ownerDocument.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`${selector} was not rendered`)
  await userEvent.click(element)
}

function items(selector: string) {
  return Array.from(
    document.querySelectorAll(`${selector} .async-action-item`),
    (item) => ({
      className: item.className,
      texts: Array.from(
        item.querySelectorAll('.async-action-item-content *'),
        (element) =>
          element.children.length === 0 ? element.textContent : null,
      ).filter((text) => text !== null),
    }),
  )
}

async function openPalette(
  run: () => ResultAsync<unknown, SessionOperationError>,
) {
  root.render(
    <AsyncActionFeedbackProvider>
      <Probe run={run} />
    </AsyncActionFeedbackProvider>,
  )
  await vi.waitFor(() => click('[data-action="open"]'))
}

async function setWait(run: () => ResultAsync<unknown, SessionOperationError>) {
  await openPalette(run)
  await click('[data-action="wait"]')
}

beforeEach(() => {
  openSession.mockClear()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  root.unmount()
  container.remove()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('adds one toast and Activity row for a saved wait', async () => {
  await setWait(() => okAsync(undefined))
  await vi.waitFor(() => {
    expect(items('.async-action-toast-stack')).toHaveLength(1)
  })
  const toasts = items('.async-action-toast-stack')
  await click('[data-action="activity"]')
  const rows = items('.async-action-activity-list')
  await click('.async-action-activity-list .async-action-session-link')

  const texts = ['Later until PR #12 is merged', 'tq-58 · 2 sessions']
  const snapshot = () => ({ toasts, rows, opened: openSession.mock.calls })
  expect(snapshot()).toEqual({
    toasts: [
      {
        className:
          'async-action-item async-action-item--toast async-action-item--queued',
        texts,
      },
    ],
    rows: [
      {
        className:
          'async-action-item async-action-item--row async-action-item--queued',
        texts,
      },
    ],
    opened: [['session-imaginary']],
  })
})

it('dismisses the toast of a saved wait after five seconds and keeps its Activity row', async () => {
  await openPalette(() => okAsync(undefined))
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.useFakeTimers()
  const counts = () => ({
    toasts: items('.async-action-toast-stack').length,
    rows: items('.async-action-activity-list').length,
  })
  const press = (action: string, elapsedMs: number) =>
    act(async () => {
      container
        .querySelector<HTMLButtonElement>(`[data-action="${action}"]`)
        ?.click()
      await vi.advanceTimersByTimeAsync(elapsedMs)
    })

  await press('wait', 4_999)
  const beforeDeadline = counts()
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1)
  })
  await press('activity', 0)

  const snapshot = () => ({ beforeDeadline, afterDeadline: counts() })
  expect(snapshot()).toEqual({
    beforeDeadline: { toasts: 1, rows: 0 },
    afterDeadline: { toasts: 0, rows: 1 },
  })
})

it('adds neither when the wait is not saved', async () => {
  await setWait(() => errAsync(new Error('refused')))
  await vi.waitFor(() => {
    expect(container.querySelector('output')?.textContent).toBe(
      'Could not save the wait conditions.',
    )
  })
  const toasts = items('.async-action-toast-stack')
  await click('[data-action="activity"]')

  const snapshot = () => ({
    toasts,
    rows: items('.async-action-activity-list'),
  })
  expect(snapshot()).toEqual({
    toasts: [],
    rows: [],
  })
})
