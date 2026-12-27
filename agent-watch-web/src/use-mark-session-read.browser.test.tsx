import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { Session } from '#types'
import { useMarkSessionRead } from '#use-mark-session-read'

let container: HTMLDivElement
let root: Root | null = null

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Sample conversation',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample/repository',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  waitingItems: [{ kind: 'Question', since: '2030-01-01T10:00:00.000Z' }],
}

function MarkReadProbe({ shown }: { shown: Session | undefined }) {
  useMarkSessionRead(shown)
  return null
}

function render(shown: Session | undefined) {
  act(() => {
    root?.render(<MarkReadProbe shown={shown} />)
  })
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
  vi.restoreAllMocks()
})

it('marks a shown reply read once even when its timestamp remains in the future', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)

  render(undefined)
  render(session)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render({ ...session, readAt: '2029-12-31T23:59:59.000Z' })

  expect(
    fetchMock.mock.calls.map(([url, init]) => [url, init?.method ?? 'GET']),
  ).toEqual([['/api/sessions/sample-session/read', 'POST']])
})

it('sends another mark-read when a new reply appears while the conversation stays open', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)

  render(session)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render({
    ...session,
    waitingItems: [
      ...(session.waitingItems ?? []),
      {
        kind: 'Approve',
        requestId: 'new-request',
        since: '2030-01-01T10:02:00.000Z',
      },
    ],
  })
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })

  expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
    '/api/sessions/sample-session/read',
    '/api/sessions/sample-session/read',
  ])
})

it('waits to mark a shown reply read until the page is visible', async () => {
  const visibility = vi.spyOn(document, 'visibilityState', 'get')
  visibility.mockReturnValue('hidden')
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)

  render(session)
  expect(fetchMock.mock.calls).toEqual([])

  visibility.mockReturnValue('visible')
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
})
