import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useConversationLifecycleBand } from '#components/use-conversation-lifecycle-band'

let container: HTMLDivElement
let root: Root | null = null

function LifecycleHarness({
  onAction = () => Promise.resolve(true),
  restartWhenIdle = false,
}: {
  onAction?: (action: string) => Promise<boolean>
  restartWhenIdle?: boolean
}) {
  const { lifecycleBand, onLifecycleAction } = useConversationLifecycleBand({
    sessionId: 'sample-session',
    sessionRefreshKey: 0,
    startup: 'stuck',
    startupAt: undefined,
    isEnded: false,
    restartWhenIdle,
    isResuming: false,
    endedAt: undefined,
    canResume: true,
    resumeDisabledReason: undefined,
    canOpenInTerminal: false,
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

it('explains which work delays a pending restart', () => {
  act(() => {
    root?.render(<LifecycleHarness restartWhenIdle />)
  })

  const title =
    container.querySelector('.conversation-ended-title')?.textContent ?? ''
  const hint =
    container.querySelector('.conversation-ended-hint')?.textContent ?? ''
  const copy = `${title}\n${hint}`
  expect(copy).toBe(
    'Restarts when idle\nAfter this turn, background tasks, and subagents finish. Pending permission requests must also be resolved.',
  )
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
