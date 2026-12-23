import { afterEach, expect, it, vi } from 'vitest'

import {
  createReferencedItemStores,
  type ReferencedCard,
  type ReferencedGithubItem,
  type ReferencedTask,
} from '#referenced-items'

const task: ReferencedTask = {
  number: 12,
  title: 'Rotate the delivery log bucket',
  state: 'not_planned',
  priority: 2,
  labels: ['notify'],
}

const pullRequest: ReferencedGithubItem = {
  reference: 'example-org/sample#5',
  title: 'Retry failed notifications',
  kind: 'pull_request',
  state: 'draft',
}

function stubReferences(...bodies: unknown[]) {
  const fetcher = vi.fn<typeof fetch>()
  for (const body of bodies) {
    fetcher.mockResolvedValueOnce(new Response(JSON.stringify(body)))
  }
  vi.stubGlobal('fetch', fetcher)
  return () =>
    fetcher.mock.calls.map(([url, init]) => ({ url, body: init?.body }))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

it('asks for each kind in a request of its own and reads the answers', async () => {
  const requests = stubReferences(
    { tasks: { found: [task], failed: [13] } },
    { github: { found: [pullRequest], failed: [] } },
  )
  const { tasks, github } = createReferencedItemStores()

  tasks.request(['12', '13', '14'])
  github.request(['Example-Org/sample#5'])

  const getActual = () => ({
    requests: requests(),
    tasks: ['12', '13', '14'].map((key) => tasks.get(key)),
    github: github.get('Example-Org/sample#5'),
  })
  await vi.waitFor(() => {
    expect(getActual()).toEqual({
      requests: [
        {
          url: '/api/references',
          body: JSON.stringify({ tasks: [12, 13, 14], wait: true }),
        },
        {
          url: '/api/references',
          body: JSON.stringify({
            github: ['example-org/sample#5'],
            wait: true,
          }),
        },
      ],
      tasks: [
        { status: 'found', value: task },
        { status: 'failed' },
        { status: 'missing' },
      ],
      github: { status: 'found', value: pullRequest },
    })
  })
})

it('looks up cards by their keys', async () => {
  const card: ReferencedCard = {
    reference: 'session-1/proposal-4',
    title: 'Pick a retry limit',
    state: 'answered',
    resolvedAt: '2026-01-02T03:04:05Z',
    options: [
      { label: 'Three tries', chosen: true },
      { label: 'No limit', chosen: false },
    ],
  }
  const requests = stubReferences({ cards: { found: [card], failed: [] } })
  const { cards } = createReferencedItemStores()

  cards.request(['session-1/proposal-4', 'session-1/todo-9'])

  const getActual = () => ({
    requests: requests(),
    cards: ['session-1/proposal-4', 'session-1/todo-9'].map((key) =>
      cards.get(key),
    ),
  })
  await vi.waitFor(() => {
    expect(getActual()).toEqual({
      requests: [
        {
          url: '/api/references',
          body: JSON.stringify({
            cards: ['session-1/proposal-4', 'session-1/todo-9'],
            wait: true,
          }),
        },
      ],
      cards: [{ status: 'found', value: card }, { status: 'missing' }],
    })
  })
})

it('fails the keys of an answer that does not hold what was asked for', async () => {
  stubReferences({
    github: {
      found: [{ ...pullRequest, kind: 'issue' }],
      failed: [],
    },
  })
  const { github } = createReferencedItemStores()

  github.request([pullRequest.reference])

  await vi.waitFor(() => {
    expect(github.get(pullRequest.reference)).toEqual({ status: 'failed' })
  })
})
