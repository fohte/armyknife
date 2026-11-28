import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { usePaneSnapshot } from '#components/use-pane-snapshot'

let container: HTMLDivElement
let root: Root | null = null

function SnapshotHarness({ sessionId }: { sessionId: string }) {
  const [visible, setVisible] = useState(false)
  const pane = usePaneSnapshot({ sessionId, enabled: visible, refreshKey: 0 })
  return (
    <div>
      <button
        type="button"
        onClick={() => {
          setVisible(true)
        }}
      >
        Show pane
      </button>
      <button
        type="button"
        onClick={() => {
          void pane.refresh()
        }}
      >
        Refresh
      </button>
      <pre>{pane.snapshot?.content ?? ''}</pre>
      <span>{pane.loading ? 'Loading' : 'Ready'}</span>
    </div>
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

it('fetches when opened and refreshes the pane on request', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      Response.json({
        content: 'First pane capture',
        capturedAt: '2026-01-01T05:32:00.000Z',
      }),
    )
    .mockResolvedValueOnce(
      Response.json({
        content: 'Updated pane capture',
        capturedAt: '2026-01-01T05:33:00.000Z',
      }),
    )
  vi.stubGlobal('fetch', fetchMock)

  act(() => {
    root?.render(<SnapshotHarness sessionId="fixture-session" />)
  })
  const showPaneButton =
    container.querySelector<HTMLButtonElement>('button:first-child')
  if (showPaneButton !== null) await userEvent.click(showPaneButton)
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  const refreshButton = container.querySelector<HTMLButtonElement>(
    'button:nth-of-type(2)',
  )
  if (refreshButton !== null) await userEvent.click(refreshButton)
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const snapshotOutput = () => ({
    requestedUrls: fetchMock.mock.calls.map(([url]) => url),
    snapshot: container.querySelector('pre')?.textContent,
    status: container.querySelector('span')?.textContent,
  })
  expect(snapshotOutput()).toEqual({
    requestedUrls: [
      '/api/sessions/fixture-session/pane',
      '/api/sessions/fixture-session/pane',
    ],
    snapshot: 'Updated pane capture',
    status: 'Ready',
  })
})
