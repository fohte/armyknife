import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useStartupDeadlineRefresh } from '#components/use-startup-deadline-refresh'

let container: HTMLDivElement
let root: Root | null = null

function DeadlineHarness({ refresh }: { refresh: () => Promise<void> }) {
  useStartupDeadlineRefresh({
    startup: 'pending',
    startupAt: '2026-01-01T00:00:10.000Z',
    refreshActions: refresh,
  })
  return null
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
  const refresh = vi.fn<() => Promise<void>>().mockResolvedValue(undefined)
  await act(async () => {
    root?.render(<DeadlineHarness refresh={refresh} />)
    await Promise.resolve()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(8_999)
  })
  const beforeDeadline = refresh.mock.calls.length
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1)
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(30_000)
  })

  const deadlineResult = () => ({
    beforeDeadline,
    calls: refresh.mock.calls.length,
  })
  expect(deadlineResult()).toEqual({ beforeDeadline: 0, calls: 1 })
})
