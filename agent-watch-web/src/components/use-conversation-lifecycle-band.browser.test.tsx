import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useConversationLifecycleBand } from '#components/use-conversation-lifecycle-band'

let container: HTMLDivElement
let root: Root | null = null

function LifecycleHarness() {
  const { lifecycleBand, onLifecycleAction } = useConversationLifecycleBand({
    sessionId: 'sample-session',
    sessionRefreshKey: 0,
    startup: 'stuck',
    startupAt: undefined,
    isEnded: false,
    isResuming: false,
    endedAt: undefined,
    canResume: true,
    resumeDisabledReason: undefined,
    canOpenInTerminal: false,
    isMobile: false,
    retryPending: false,
    onAction: () => Promise.resolve(true),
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
