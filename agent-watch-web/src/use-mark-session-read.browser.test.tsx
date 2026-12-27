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
const futureMergeSession: Session = {
  ...session,
  waitingItems: [],
  pullRequests: [
    {
      number: 42,
      state: 'Open',
      owner: 'sample-org',
      repo: 'service',
      readyToMergeSince: '2035-01-01T00:00:00.000Z',
    },
  ],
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

it.each([
  {
    name: 'an inbox item',
    initialSession: { ...session, updatedAt: '2030-01-01T09:00:00.000Z' },
    updatedSession: { ...session, updatedAt: '2030-01-01T10:03:00.000Z' },
  },
  {
    name: 'a future merge item',
    initialSession: {
      ...futureMergeSession,
      updatedAt: '2034-12-31T23:00:00.000Z',
    },
    updatedSession: {
      ...futureMergeSession,
      updatedAt: '2034-12-31T23:05:00.000Z',
    },
  },
])(
  'does not resend for $name when only updatedAt changes',
  async ({ initialSession, updatedSession }) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
    vi.stubGlobal('fetch', fetchMock)

    render(initialSession)
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(1)
    })
    render(updatedSession)

    expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
      '/api/sessions/sample-session/read',
    ])
  },
)

it('marks a later unread turn read when its update time changes', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)
  const unreadTurn = {
    ...session,
    category: 'waiting' as const,
    unread: true,
    waitingItems: [],
  }

  render({ ...unreadTurn, updatedAt: '2030-01-01T10:00:00.000Z' })
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render({ ...unreadTurn, updatedAt: '2030-01-01T10:05:00.000Z' })
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })

  expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
    '/api/sessions/sample-session/read',
    '/api/sessions/sample-session/read',
  ])
})

it.each(['waiting', 'later'] as const)(
  'marks an unread %s conversation read without Inbox items',
  async (category) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
    vi.stubGlobal('fetch', fetchMock)

    render({ ...session, category, unread: true, waitingItems: [] })
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(1)
    })

    expect(
      fetchMock.mock.calls.map(([url, init]) => [url, init?.method ?? 'GET']),
    ).toEqual([['/api/sessions/sample-session/read', 'POST']])
  },
)

it('sends again for an unchanged Merge item after switching sessions', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)
  const sessionA = { ...futureMergeSession, id: 'session-a' }
  const sessionB = { ...futureMergeSession, id: 'session-b' }

  render(sessionA)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render(sessionB)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })
  render(sessionA)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(3)
  })

  expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
    '/api/sessions/session-a/read',
    '/api/sessions/session-b/read',
    '/api/sessions/session-a/read',
  ])
})

it.each([
  { reset: 'the session is absent' },
  { reset: 'the page is hidden' },
] as const)(
  'sends again when $reset clears its attempt record',
  async ({ reset }) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
    vi.stubGlobal('fetch', fetchMock)
    const shownSession = { ...futureMergeSession, id: 'session-a' }

    render(shownSession)
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(1)
    })

    if (reset === 'the session is absent') {
      render(undefined)
      render(shownSession)
    } else {
      const visibility = vi.spyOn(document, 'visibilityState', 'get')
      visibility.mockReturnValue('hidden')
      act(() => {
        document.dispatchEvent(new Event('visibilitychange'))
      })
      visibility.mockReturnValue('visible')
      act(() => {
        document.dispatchEvent(new Event('visibilitychange'))
      })
    }

    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(2)
    })

    expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
      '/api/sessions/session-a/read',
      '/api/sessions/session-a/read',
    ])
  },
)

it('can mark the same Inbox item again after readAt is cleared', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)

  render(session)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render({ ...session, readAt: '2030-01-01T10:01:00.000Z' })
  render(session)
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(2)
  })

  expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
    '/api/sessions/sample-session/read',
    '/api/sessions/sample-session/read',
  ])
})

it('does not resend for a future inbox item when unread clears', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  vi.stubGlobal('fetch', fetchMock)
  render({
    ...futureMergeSession,
    unread: true,
    updatedAt: '2034-12-31T23:00:00.000Z',
  })
  await vi.waitFor(() => {
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
  render({
    ...futureMergeSession,
    unread: false,
    readAt: '2034-12-31T23:30:00.000Z',
    updatedAt: '2034-12-31T23:00:00.000Z',
  })

  expect(fetchMock.mock.calls.map(([url]) => url)).toEqual([
    '/api/sessions/sample-session/read',
  ])
})

it('retries a failed mark-read when the conversation is shown again', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValue(new Response(JSON.stringify({ ok: true })))
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined)
  vi.stubGlobal('fetch', fetchMock)

  render(session)
  await vi.waitFor(() => {
    expect(warn).toHaveBeenCalledTimes(1)
  })
  render(undefined)
  render(session)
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
