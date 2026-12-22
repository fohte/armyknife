import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { useReviewDocumentSummaries } from '#components/use-review-document-summaries'
import type { Session } from '#types'

const session: Session = {
  id: 'fixture-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Review the sample service',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample-org/sample-repo',
  project: 'sample service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  reviewDocumentIds: ['fixture-review-document'],
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  if (input instanceof URL) return input.href
  return input.url
}

function summaryListResponse(...ids: string[]) {
  return new Response(
    JSON.stringify(
      ids.map((id) => ({
        id,
        kind: 'issue_comment',
        target: { issueNumber: 1234 },
        canSave: true,
        canFinish: true,
      })),
    ),
    { status: 200, headers: { 'Content-Type': 'application/json' } },
  )
}

let container: HTMLDivElement
let root: Root | null = null

function SummariesView({ session }: { session: Session }) {
  const { summaries, retrySummaries } = useReviewDocumentSummaries(session)
  if (summaries === null) return <output>loading</output>
  return summaries.status === 'unavailable' ? (
    <button type="button" onClick={retrySummaries}>
      Retry draft list
    </button>
  ) : (
    <output>{summaries.summaries.map((summary) => summary.id).join()}</output>
  )
}

async function waitForText(text: string) {
  await act(async () => {
    for (let attempt = 0; attempt < 20; attempt += 1) {
      if (container.textContent === text) return
      await new Promise((resolve) => window.setTimeout(resolve, 0))
    }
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
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('loads the open draft summaries from the session endpoint', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValue(summaryListResponse('fixture-review-document'))
  vi.stubGlobal('fetch', fetcher)

  act(() => root?.render(<SummariesView session={session} />))
  await waitForText('fixture-review-document')

  const snapshot = () => ({
    request: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    list: container.textContent,
  })
  expect(snapshot()).toEqual({
    request: ['/api/sessions/fixture-session/review-documents'],
    list: 'fixture-review-document',
  })
})

it('reloads the list when a draft is replaced and the count stays the same', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(summaryListResponse('fixture-review-a'))
    .mockResolvedValueOnce(summaryListResponse('fixture-review-b'))
  vi.stubGlobal('fetch', fetcher)
  const render = (id: string) => {
    act(() =>
      root?.render(
        <SummariesView session={{ ...session, reviewDocumentIds: [id] }} />,
      ),
    )
  }

  render('fixture-review-a')
  await waitForText('fixture-review-a')
  // Every feed update sends a new array, which alone must not reload the list.
  render('fixture-review-a')
  render('fixture-review-b')
  await waitForText('fixture-review-b')

  const snapshot = () => ({
    requests: fetcher.mock.calls.length,
    list: container.textContent,
  })
  expect(snapshot()).toEqual({ requests: 2, list: 'fixture-review-b' })
})

it.each([
  {
    name: 'a draft is added',
    before: ['fixture-review-a'],
    after: ['fixture-review-a', 'fixture-review-b'],
    shown: 'fixture-review-a',
  },
  {
    name: 'a draft is closed',
    before: ['fixture-review-a', 'fixture-review-b'],
    after: ['fixture-review-b'],
    shown: 'fixture-review-b',
  },
  {
    name: 'the only draft is replaced',
    before: ['fixture-review-a'],
    after: ['fixture-review-b'],
    shown: 'loading',
  },
])(
  'shows the loaded drafts that are still open while $name',
  async ({ before, after, shown }) => {
    const fetcher = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(summaryListResponse(...before))
      .mockReturnValueOnce(new Promise<Response>(() => undefined))
    vi.stubGlobal('fetch', fetcher)
    const render = (ids: string[]) => {
      act(() =>
        root?.render(
          <SummariesView session={{ ...session, reviewDocumentIds: ids }} />,
        ),
      )
    }

    render(before)
    await waitForText(before.join())
    render(after)

    const snapshot = () => ({
      requests: fetcher.mock.calls.length,
      list: container.textContent,
    })
    expect(snapshot()).toEqual({ requests: 2, list: shown })
  },
)

it('does not return the previous session list before the next one arrives', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(summaryListResponse('fixture-review-document'))
    .mockReturnValueOnce(new Promise<Response>(() => undefined))
  vi.stubGlobal('fetch', fetcher)
  const render = (id: string) => {
    act(() => root?.render(<SummariesView session={{ ...session, id }} />))
  }

  render('fixture-session-a')
  await waitForText('fixture-review-document')
  render('fixture-session-b')

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    list: container.textContent,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/fixture-session-a/review-documents',
      '/api/sessions/fixture-session-b/review-documents',
    ],
    list: 'loading',
  })
})

it('discards a list that arrives after a newer one', async () => {
  let resolveFirst: (response: Response) => void = () => undefined
  const fetcher = vi
    .fn<typeof fetch>()
    .mockReturnValueOnce(
      new Promise<Response>((resolve) => {
        resolveFirst = resolve
      }),
    )
    .mockResolvedValueOnce(summaryListResponse('fixture-review-b'))
  vi.stubGlobal('fetch', fetcher)
  const render = (id: string) => {
    act(() =>
      root?.render(
        <SummariesView session={{ ...session, reviewDocumentIds: [id] }} />,
      ),
    )
  }

  render('fixture-review-a')
  render('fixture-review-b')
  await waitForText('fixture-review-b')
  await act(async () => {
    resolveFirst(summaryListResponse('fixture-review-a'))
    await new Promise((resolve) => window.setTimeout(resolve, 20))
  })

  const snapshot = () => ({ list: container.textContent })
  expect(snapshot()).toEqual({ list: 'fixture-review-b' })
})

it('retries an unavailable draft list', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      new Response('temporary server failure', { status: 500 }),
    )
    .mockResolvedValueOnce(summaryListResponse('fixture-review-document'))
  vi.stubGlobal('fetch', fetcher)

  act(() => root?.render(<SummariesView session={session} />))
  await waitForText('Retry draft list')
  await act(async () => {
    await page.getByRole('button', { name: 'Retry draft list' }).click()
  })
  await waitForText('fixture-review-document')

  const snapshot = () => ({
    request: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    list: container.textContent,
  })
  expect(snapshot()).toEqual({
    request: [
      '/api/sessions/fixture-session/review-documents',
      '/api/sessions/fixture-session/review-documents',
    ],
    list: 'fixture-review-document',
  })
})
