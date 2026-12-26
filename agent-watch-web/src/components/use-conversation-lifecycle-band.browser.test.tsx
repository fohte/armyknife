import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import {
  sessionLifecycleOptions,
  useConversationLifecycleBand,
} from '#components/use-conversation-lifecycle-band'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const session: Session = {
  id: 'sample-session',
  category: 'in_progress',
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

function LifecycleHarness({
  onAction = () => Promise.resolve(true),
  restartWhenIdle = false,
}: {
  onAction?: (action: string) => Promise<boolean>
  restartWhenIdle?: boolean
}) {
  const { lifecycleBand, onLifecycleAction } = useConversationLifecycleBand({
    ...sessionLifecycleOptions(
      { ...session, restartWhenIdle },
      {
        message: true,
        answerQuestion: false,
        startup: 'stuck',
        interrupt: false,
        openInTerminal: false,
        rewind: false,
      },
    ),
    sessionRefreshKey: 0,
    isResuming: false,
    isMobile: false,
    retryPending: false,
    onAction,
    onRetryStuckResume: () => Promise.resolve(true),
  })

  return (
    <>
      <button
        type="button"
        onClick={() => {
          void onLifecycleAction('messages')
        }}
      >
        Send a message
      </button>
      {lifecycleBand}
    </>
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

it('shows only the pending restart and its cancel action', () => {
  act(() => {
    root?.render(<LifecycleHarness restartWhenIdle />)
  })

  expect(
    container.querySelector('.conversation-restart-pending')?.textContent,
  ).toBe('Restarts when idleCancel restart')
})

it('cancels a pending restart from the lifecycle band', async () => {
  const onAction = vi.fn<(action: string) => Promise<boolean>>(() =>
    Promise.resolve(true),
  )
  act(() => {
    root?.render(<LifecycleHarness onAction={onAction} restartWhenIdle />)
  })
  const cancelButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>('button'),
  ).find((button) => button.textContent === 'Cancel restart')
  if (cancelButton === undefined)
    throw new Error('Expected Cancel restart button')
  await userEvent.click(cancelButton)
  expect(onAction.mock.calls).toEqual([['restart/cancel']])
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the tmux location and the session repository in the pane header', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>().mockResolvedValue(
      Response.json({
        content: 'Waiting for input…',
        capturedAt: '2026-01-01T05:32:00.000Z',
        location: 'sample:2.1',
      }),
    ),
  )
  act(() => {
    root?.render(<LifecycleHarness />)
  })
  const showPaneButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>('button'),
  ).find((button) => button.textContent === 'Show pane')
  if (showPaneButton === undefined) throw new Error('Expected Show pane button')
  await userEvent.click(showPaneButton)
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  expect(
    container.querySelector('.stuck-pane-snapshot-target')?.textContent,
  ).toBe('sample:2.1 · example/service')
})

it('labels a retry as a resumed startup after a message-started attempt', async () => {
  act(() => {
    root?.render(<LifecycleHarness />)
  })
  const sendButton = container.querySelector<HTMLButtonElement>('button')
  if (sendButton === null) throw new Error('Expected send button')
  await userEvent.click(sendButton)
  const retryButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.stuck-session-band-actions button',
    ),
  ).find((button) => button.textContent === 'Retry')
  if (retryButton === undefined) throw new Error('Expected Retry button')
  await userEvent.click(retryButton)
  await act(async () => {
    await Promise.resolve()
  })

  const retryOutput = () => ({
    detail: container.querySelector('.stuck-session-band-detail')?.textContent,
  })
  expect(retryOutput()).toEqual({
    detail: 'Resumed at — · no reply after 20 s',
  })
})
