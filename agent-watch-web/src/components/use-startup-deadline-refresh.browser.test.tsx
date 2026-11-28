import { act, useCallback, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationLifecycleBand } from '#components/conversation-lifecycle-band'
import { useStartupDeadlineRefresh } from '#components/use-startup-deadline-refresh'

let container: HTMLDivElement
let root: Root | null = null

function DeadlineHarness({ refresh }: { refresh: () => Promise<boolean> }) {
  const [startup, setStartup] = useState<'pending' | 'stuck'>('pending')
  const refreshActions = useCallback(async () => {
    const refreshed = await refresh()
    if (refreshed) setStartup('stuck')
    return refreshed
  }, [refresh])
  useStartupDeadlineRefresh({
    startup,
    startupAt: '2026-01-01T00:00:10.000Z',
    refreshActions,
  })
  return (
    <ConversationLifecycleBand
      endedAt={undefined}
      startup={startup}
      startupAt="2026-01-01T00:00:10.000Z"
      startKind="resumed"
      isEnded={false}
      isResuming={false}
      canResume
      isMobile={false}
      canOpenInTerminal={false}
      paneVisible={false}
      pane={null}
      onResume={() => undefined}
      onTogglePane={() => undefined}
      onOpenInTerminal={() => undefined}
      onRetry={() => undefined}
      onClose={() => undefined}
    />
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-01-01T00:00:22.000Z'))
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('refreshes session actions once just after the startup deadline', async () => {
  const refresh = vi.fn<() => Promise<boolean>>().mockResolvedValue(true)
  await act(async () => {
    root?.render(<DeadlineHarness refresh={refresh} />)
    await Promise.resolve()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(8_999)
  })
  const beforeDeadline = refresh.mock.calls.length
  const textBeforeDeadline = container.textContent
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1)
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(30_000)
  })

  const deadlineResult = () => ({
    beforeDeadline,
    calls: refresh.mock.calls.length,
    textBeforeDeadline,
    stuckHeading: container.querySelector('strong')?.textContent,
    retryButton: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.stuck-session-band-actions button',
      ),
    ).find((button) => button.textContent === 'Retry')?.textContent,
  })
  expect(deadlineResult()).toEqual({
    beforeDeadline: 0,
    calls: 1,
    textBeforeDeadline: 'Resuming…',
    stuckHeading: "Session hasn't started",
    retryButton: 'Retry',
  })
})

it('retries a failed deadline refresh with bounded delays', async () => {
  const refresh = vi
    .fn<() => Promise<boolean>>()
    .mockResolvedValueOnce(false)
    .mockResolvedValueOnce(false)
    .mockResolvedValueOnce(false)
  await act(async () => {
    root?.render(<DeadlineHarness refresh={refresh} />)
    await Promise.resolve()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(9_000)
  })
  const afterDeadline = refresh.mock.calls.length
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2_000)
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(30_000)
  })

  const retryResult = () => ({
    afterDeadline,
    totalCalls: refresh.mock.calls.length,
  })
  expect(retryResult()).toEqual({ afterDeadline: 1, totalCalls: 3 })
})
