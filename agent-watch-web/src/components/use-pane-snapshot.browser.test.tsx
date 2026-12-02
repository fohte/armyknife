import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { usePaneSnapshot } from '#components/use-pane-snapshot'

let container: HTMLDivElement
let root: Root | null = null

function requireButton(button: HTMLButtonElement | null) {
  if (button === null) throw new Error('Expected a pane action button')
  return button
}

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
      {pane.error === null ? null : <p role="alert">{pane.error}</p>}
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

it('shows a pane load error and clears it after a successful refresh', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      Response.json({ error: 'Pane capture failed' }, { status: 503 }),
    )
    .mockResolvedValueOnce(
      Response.json({
        content: 'Recovered pane capture',
        capturedAt: '2026-01-01T05:33:00.000Z',
      }),
    )
  vi.stubGlobal('fetch', fetchMock)

  act(() => {
    root?.render(<SnapshotHarness sessionId="fixture-session" />)
  })
  const showPaneButton = requireButton(
    container.querySelector<HTMLButtonElement>('button:first-child'),
  )
  await userEvent.click(showPaneButton)
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  const errorAfterLoad =
    container.querySelector('[role="alert"]')?.textContent ?? null
  const statusAfterLoad = container.querySelector('span')?.textContent
  const refreshButton = requireButton(
    container.querySelector<HTMLButtonElement>('button:nth-of-type(2)'),
  )
  await userEvent.click(refreshButton)
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  const paneOutput = () => ({
    requestedUrls: fetchMock.mock.calls.map(([url]) => url),
    errorAfterLoad,
    statusAfterLoad,
    error: container.querySelector('[role="alert"]')?.textContent ?? null,
    snapshot: container.querySelector('pre')?.textContent,
    loading: container.querySelector('span')?.textContent,
  })
  expect(paneOutput()).toEqual({
    requestedUrls: [
      '/api/sessions/fixture-session/pane',
      '/api/sessions/fixture-session/pane',
    ],
    errorAfterLoad: 'Pane capture failed',
    statusAfterLoad: 'Ready',
    error: null,
    snapshot: 'Recovered pane capture',
    loading: 'Ready',
  })
})
