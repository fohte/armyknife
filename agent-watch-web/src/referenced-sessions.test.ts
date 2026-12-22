import { afterEach, expect, it, vi } from 'vitest'

import { createReferencedSessionStore } from '#referenced-sessions'
import type { Session } from '#types'

const closedId = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'
const unknownId = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'

const closedSession: Session = {
  id: closedId,
  category: 'done',
  isEnded: true,
  isClosed: true,
  isPaused: false,
  kind: null,
  title: 'Rotate the delivery log bucket',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample-org/example-service',
  project: 'example-service',
  parent: null,
  hasSessionTree: true,
  ancestorSessionIds: [],
  pullRequest: null,
}

const storedSession = { ...closedSession, hasSessionTree: false }

const found = () =>
  Promise.resolve(new Response(JSON.stringify({ sessions: [closedSession] })))

const unavailable = () =>
  Promise.resolve(new Response('unavailable', { status: 500 }))

function stubReferences(...responses: (() => Promise<Response>)[]) {
  const fetcher = vi.fn<typeof fetch>()
  for (const response of responses) fetcher.mockImplementationOnce(response)
  vi.stubGlobal('fetch', fetcher)
  return () =>
    fetcher.mock.calls.map(([url, init]) => ({ url, body: init?.body }))
}

const lookUpRequest = (...sessions: string[]) => ({
  url: '/api/references',
  body: JSON.stringify({ sessions }),
})

afterEach(() => {
  vi.unstubAllGlobals()
})

it('looks up the IDs asked for in one task with a single request', async () => {
  const requests = stubReferences(found)
  const store = createReferencedSessionStore()

  store.request([closedId.toUpperCase()])
  store.request([unknownId, closedId])
  const loaded = await store.load(closedId)

  const getActual = () => ({
    requests: requests(),
    loaded,
    closed: store.get(closedId),
    unknown: store.get(unknownId),
    linkable: [...store.linkableIds()],
  })
  expect(getActual()).toEqual({
    requests: [lookUpRequest(closedId, unknownId)],
    loaded: storedSession,
    closed: { status: 'found', session: storedSession },
    unknown: { status: 'missing' },
    linkable: [closedId],
  })
})

it('looks up a failed ID again only when retried', async () => {
  const requests = stubReferences(unavailable, found)
  const store = createReferencedSessionStore()

  const first = await store.load(closedId)
  store.request([closedId])
  const failed = store.get(closedId)
  store.retry(closedId)
  const second = await store.load(closedId)

  const getActual = () => ({ first, failed, second, requests: requests() })
  expect(getActual()).toEqual({
    first: null,
    failed: { status: 'failed' },
    second: storedSession,
    requests: [lookUpRequest(closedId), lookUpRequest(closedId)],
  })
})

it('drops the answer for a session that the list showed during its lookup', async () => {
  stubReferences(found)
  const store = createReferencedSessionStore()

  store.request([closedId, unknownId])
  store.forget([closedId])
  await store.load(unknownId)

  const getActual = () => ({
    closed: store.get(closedId),
    linkable: [...store.linkableIds()],
  })
  expect(getActual()).toEqual({ closed: undefined, linkable: [] })
})

it('looks up again a session that the list has shown since', async () => {
  const requests = stubReferences(found, found)
  const store = createReferencedSessionStore()

  await store.load(closedId)
  store.forget([closedId])
  const forgotten = store.get(closedId)
  await store.load(closedId)

  const getActual = () => ({ forgotten, requests: requests() })
  expect(getActual()).toEqual({
    forgotten: undefined,
    requests: [lookUpRequest(closedId), lookUpRequest(closedId)],
  })
})
