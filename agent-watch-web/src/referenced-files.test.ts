import { afterEach, expect, it, vi } from 'vitest'

import { createReferencedFiles, fileKey } from '#referenced-files'

const file = { session_id: 'session-a', path: 'src/retry.ts' }
const key = fileKey(file.session_id, file.path)

const answer = (body: unknown) => () =>
  Promise.resolve(new Response(JSON.stringify(body)))
const offline = () => Promise.reject(new TypeError('offline'))
// A rejected request has been handled by the next task.
const nextTask = () => new Promise((resolve) => setTimeout(resolve, 0))

function stubFetch(...responses: (() => Promise<Response>)[]) {
  const fetcher = vi.fn<typeof fetch>()
  for (const response of responses) fetcher.mockImplementationOnce(response)
  vi.stubGlobal('fetch', fetcher)
  return () =>
    fetcher.mock.calls.map(([url, init]) => ({ url, body: init?.body }))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

it('asks again about a path only until it is found', async () => {
  const requests = stubFetch(answer({ files: [] }), answer({ files: [file] }))
  const files = createReferencedFiles()

  files.request(key)
  await vi.waitFor(() => {
    expect(files.lookup.get(key)).toEqual({ status: 'missing' })
  })
  files.request(key)
  await vi.waitFor(() => {
    expect(files.lookup.get(key)).toEqual({
      status: 'found',
      value: 'src/retry.ts',
    })
  })
  files.request(key)
  await nextTask()

  const request = {
    url: '/api/references',
    body: JSON.stringify({ files: [file] }),
  }
  expect(requests()).toEqual([request, request])
})

it('shows loading and failure only while there is no content to show', async () => {
  const requests = stubFetch(
    offline,
    answer({ content: 'export const RETRIES = 3\n' }),
    offline,
    answer({ content: null }),
  )
  const { contents } = createReferencedFiles()
  const published: unknown[] = []
  contents.subscribe(() => published.push(contents.get(key)))

  contents.load(key)
  await nextTask()
  contents.load(key)
  await vi.waitFor(() => {
    expect(contents.get(key)?.status).toEqual('found')
  })
  contents.load(key)
  await nextTask()
  contents.load(key)
  await vi.waitFor(() => {
    expect(contents.get(key)).toEqual({ status: 'missing' })
  })

  const request = {
    url: '/api/references/file?session_id=session-a&path=src%2Fretry.ts',
    body: undefined,
  }
  expect(published).toEqual([
    { status: 'loading' },
    { status: 'failed' },
    { status: 'loading' },
    { status: 'found', value: 'export const RETRIES = 3\n' },
    { status: 'missing' },
  ])
  expect(requests()).toEqual([request, request, request, request])
})
